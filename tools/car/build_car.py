"""Vymodeluje závodní GT3 kupé a uloží ho do crates/app/assets/car.bin.

Auto je vlastní model podle celkových proporcí vozů GT3 s motorem vpředu. Není to převzatý model ze hry
ani od výrobce a nenese žádná loga.

Tvar je popsaný vzdálenostními poli: každý díl je funkce, která je uvnitř záporná. Z nich se udělá síť,
rozřízne se podle materiálů a zjednoduší.

    pip install numpy scipy scikit-image meshoptimizer
    python tools/car/build_car.py [--draft]

Osy modelu: x dopředu, y doleva, z nahoru, v metrech. Počátek je na zemi pod zadní nápravou.
"""

import argparse
import ctypes
import struct
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import meshoptimizer as mo
import numpy as np
from meshoptimizer import simplifier
from scipy.interpolate import PchipInterpolator, RegularGridInterpolator
from scipy.ndimage import gaussian_filter
from skimage.measure import marching_cubes

# Balíček u téhle funkce neuvádí typy parametrů a bez nich spadne.
_p, _n = ctypes.c_void_p, ctypes.c_size_t
simplifier.lib.meshopt_simplifyWithAttributes.argtypes = [
    _p, _p, _n, _p, _n, _n, _p, _n, _p, _n, _p, _n, ctypes.c_float, ctypes.c_uint, _p,
]
simplifier.lib.meshopt_simplifyWithAttributes.restype = _n

OUTPUT = Path(__file__).parents[2] / "crates/app/assets/car.bin"

WHEELBASE = 2.65
FRONT = (WHEELBASE, 0.345)  # x, poloměr
REAR = (0.0, 0.355)
TRACK_FRONT, TRACK_REAR = 0.845, 0.835  # střed kola od osy auta
TYRE_WIDTH = 0.30

# Materiály, stejná čísla má shader scene.wgsl.
PAINT, CARBON, GLASS, BLACK, LAMP, TAILLIGHT, RUBBER, RIM, DISC, METAL = range(10)
FRIT, INTERIOR, HELMET, SUIT, CALIPER, MESH = range(10, 16)


# ---------- pomocníci ----------


def curve(points):
    xs, ys = zip(*points)
    f = PchipInterpolator(xs, ys)
    return lambda x: f(np.clip(x, xs[0], xs[-1]))


def smax(a, b, r):
    """Průnik se zaoblenou hranou."""
    h = np.maximum(r - np.abs(a - b), 0) / r
    return np.maximum(a, b) + h * h * r * 0.25


def smin(a, b, r):
    return -smax(-a, -b, r)


def unit(field, axis_steps):
    """Převede libovolnou funkci na přibližnou vzdálenost."""
    grads = np.gradient(field, *axis_steps)
    return field / np.sqrt(sum(g * g for g in grads) + 1e-9)


def step(x, a, b):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def bump(x, center, width):
    return np.exp(-(((x - center) / width) ** 2))


class Grid:
    def __init__(self, low, high, h):
        self.h = h
        axes = [np.arange(a, b + h, h, dtype=np.float32) for a, b in zip(low, high)]
        self.axes = axes
        self.x = axes[0][:, None, None]
        self.y = axes[1][None, :, None]
        self.z = axes[2][None, None, :]
        self.shape = tuple(len(a) for a in axes)

    def box(self, center, half, r=0.0):
        d = [np.abs(v - c) - (s - r) for v, c, s in zip((self.x, self.y, self.z), center, half)]
        outside = np.sqrt(sum(np.maximum(v, 0) ** 2 for v in d))
        return outside + np.minimum(np.maximum(np.maximum(d[0], d[1]), d[2]), 0) - r

    def mesh(self, field, smooth=None):
        """`smooth` je pole bez výřezů. Kde povrch leží na něm, vezmou se normály z něj, ať se lak u hran nevlní."""
        field = np.broadcast_to(field, self.shape).astype(np.float32)
        verts, faces, _, _ = marching_cubes(field, 0.0)
        normals, _ = self.normals(field, verts)
        if smooth is not None:
            clean, distance = self.normals(smooth, verts)
            on_surface = np.abs(distance) < 0.15 * self.h
            normals[on_surface] = clean[on_surface]
        position = verts * self.h + np.array([a[0] for a in self.axes])
        # Pořadí vrcholů proti směru hodin při pohledu zvenku.
        a, b, c = (position[faces[:, i]] for i in range(3))
        flip = np.einsum("ij,ij->i", np.cross(b - a, c - a), normals[faces].sum(1)) < 0
        faces[flip] = faces[flip][:, ::-1]
        return position.astype(np.float32), normals.astype(np.float32), faces.astype(np.int64)


    def normals(self, field, verts):
        """Normály z pole jsou hladší než normály z trojúhelníků. Vrátí je i s hodnotou pole."""
        base = np.clip(np.floor(verts).astype(int), 1, np.array(self.shape) - 3)
        part = verts - base
        normals = np.zeros_like(verts)
        value = np.zeros(len(verts), np.float32)
        for corner in np.ndindex(2, 2, 2):
            c = np.array(corner)
            weight = np.prod(np.where(c == 1, part, 1 - part), axis=1)
            i, j, k = (base + c).T
            value += weight * field[i, j, k]
            normals[:, 0] += weight * (field[i + 1, j, k] - field[i - 1, j, k])
            normals[:, 1] += weight * (field[i, j + 1, k] - field[i, j - 1, k])
            normals[:, 2] += weight * (field[i, j, k + 1] - field[i, j, k - 1])
        return normals / (np.linalg.norm(normals, axis=1, keepdims=True) + 1e-12), value


def split(mesh, region):
    """Rozřízne síť přesně podél hranice `region(x, y, z) = 0`. Vrátí (uvnitř, venku)."""
    p, n, f = mesh
    d = region(p[:, 0], p[:, 1], p[:, 2]).astype(np.float64)
    d[np.abs(d) < 1e-5] = 1e-5
    inside = d < 0
    count = inside[f].sum(1)
    keep_in, keep_out = f[count == 3], f[count == 0]
    points, normals = [p], [n]
    next_index = len(p)
    parts = {True: [keep_in], False: [keep_out]}
    for lonely in (1, 2):
        t = f[count == lonely]
        if len(t) == 0:
            continue
        side = lonely == 1  # osamocený vrchol je uvnitř?
        alone = np.argmax(inside[t] == side, axis=1)
        rows = np.arange(len(t))
        a, b, c = t[rows, alone], t[rows, (alone + 1) % 3], t[rows, (alone + 2) % 3]
        cuts = []
        for q in (b, c):
            # Každá hrana se počítá vždy ve stejném směru, ať sousední trojúhelníky dají stejný bod.
            lo, hi = np.minimum(a, q), np.maximum(a, q)
            s = (d[lo] / (d[lo] - d[hi]))[:, None]
            points.append((p[lo] + (p[hi] - p[lo]) * s).astype(np.float32))
            m = n[lo] + (n[hi] - n[lo]) * s
            normals.append((m / np.linalg.norm(m, axis=1, keepdims=True)).astype(np.float32))
            cuts.append(np.arange(next_index, next_index + len(t)))
            next_index += len(t)
        ab, ac = cuts
        parts[side].append(np.stack([a, ab, ac], 1))
        parts[not side] += [np.stack([ab, b, c], 1), np.stack([ab, c, ac], 1)]
    p, n = np.concatenate(points), np.concatenate(normals)
    return tuple(weld(p, n, np.concatenate(parts[k])) for k in (True, False))


def weld(p, n, f):
    """Vyhodí nepoužité vrcholy a spojí stejné."""
    used, f = np.unique(f, return_inverse=True)
    f = f.reshape(-1, 3)
    p, n = p[used], n[used]
    if len(p) == 0:
        return p, n, f
    _, first, same = np.unique(np.round(p / 2e-5).astype(np.int64), axis=0, return_index=True, return_inverse=True)
    f = same.reshape(-1)[f]
    f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 0] != f[:, 2])]
    return p[first], n[first], f


def simplify(mesh, error, shade):
    """Zjednoduší rovné plochy. Okraje materiálů zůstanou, takže mezi díly nevzniknou škvíry."""
    p, n, f = mesh
    if len(f) == 0:
        return p, n, f, shade
    indices = f.astype(np.uint32).reshape(-1)
    out = np.zeros_like(indices)
    count = mo.simplify_with_attributes(
        out,
        indices,
        p.astype(np.float32),
        np.column_stack([n, shade]).astype(np.float32),
        np.array([0.02, 0.02, 0.02, 0.012], np.float32),
        target_index_count=3,
        target_error=error,
        options=mo.SIMPLIFY_LOCK_BORDER | mo.SIMPLIFY_ERROR_ABSOLUTE,
    )
    used, faces = np.unique(out[:count], return_inverse=True)
    return p[used], n[used], faces.reshape(-1, 3), shade[used]


def join(meshes):
    ps, ns, fs, total = [], [], [], 0
    for p, n, f in meshes:
        ps.append(p), ns.append(n), fs.append(f + total)
        total += len(p)
    return np.concatenate(ps), np.concatenate(ns), np.concatenate(fs)


def mirrored(mesh):
    p, n, f = mesh
    s = np.array([1, -1, 1], np.float32)
    return p * s, n * s, f[:, ::-1]


# ---------- karoserie ----------

# Výška kapoty a zádě v ose auta.
DECK = curve(
    [(-1.06, 0.955), (-0.96, 0.945), (-0.80, 0.905), (-0.5, 0.895), (0.0, 0.905), (0.9, 0.915), (1.5, 0.925),
     (1.9, 0.905), (2.4, 0.862), (2.9, 0.790), (3.25, 0.705), (3.46, 0.61), (3.6, 0.48)]
)
# O kolik jsou blatníky výš než střed.
FENDER = curve(
    [(-1.0, -0.03), (-0.6, 0.02), (-0.1, 0.055), (0.4, 0.03), (0.9, 0.0), (1.7, 0.0), (2.2, 0.040), (2.65, 0.072),
     (3.0, 0.050), (3.4, 0.0)]
)
# Půlka šířky auta shora.
WIDTH = curve(
    [(-1.02, 0.90), (-0.8, 0.945), (-0.45, 1.0), (0.0, 1.015), (0.42, 0.995), (0.75, 0.94), (1.3, 0.915),
     (1.9, 0.935), (2.2, 0.985), (2.65, 1.01), (3.0, 0.995), (3.3, 0.95), (3.6, 0.88)]
)
FLOOR = curve([(-1.05, 0.36), (-0.55, 0.17), (-0.3, 0.095), (0.0, 0.085), (3.6, 0.085)])

# Kabina: výška střechy a půlka její šířky dole a nahoře.
ROOF = curve(
    [(-0.98, 0.80), (-0.8, 0.90), (-0.5, 1.005), (-0.1, 1.12), (0.3, 1.195), (0.6, 1.222), (0.85, 1.215),
     (1.05, 1.175), (1.3, 1.085), (1.6, 0.955), (1.85, 0.83), (2.0, 0.75)]
)
CABIN_LOW = curve([(-0.95, 0.40), (-0.6, 0.56), (-0.1, 0.72), (0.5, 0.785), (1.2, 0.775), (1.6, 0.71), (1.95, 0.60)])
CABIN_LEAN = curve([(-0.9, 0.75), (0.0, 0.72), (0.6, 0.66), (1.2, 0.62), (1.8, 0.6)])


def body_field(g):
    x, y, z = g.x, g.y, g.z
    ay = np.abs(y)
    h = g.h
    steps3 = (h, h, h)

    xy = x[:, :, 0], ay[:, :, 0]
    # Kapota: mírně vypouklá, dva podélné prolisy, blatníky vystupují.
    crown = -0.035 * (xy[1] / 0.9) ** 2
    # Vypouklý střed kapoty má zřetelnou hranu, která se směrem k masce sbíhá.
    edge = 0.47 - 0.13 * step(xy[0], 1.7, 3.35)
    ridges = 0.022 * step(edge - xy[1], -0.030, 0.030) * step(xy[0], 1.55, 1.95) * step(-xy[0], -3.42, -3.0)
    fender = FENDER(xy[0]) * bump(xy[1], 0.80, 0.21)
    top = DECK(xy[0]) + crown + ridges + fender
    slope = np.gradient(top, h, h)
    deck = (z - top[:, :, None]) / np.sqrt(1 + slope[0] ** 2 + slope[1] ** 2)[:, :, None]

    # Boky: nejširší v polovině výšky, u prahu a nahoře se stahují.
    xz = x[:, 0, :], z[0, 0, :][None, :]
    width = WIDTH(xz[0]) - 0.10 * np.maximum(xz[1] - 0.58, 0) ** 1.4 * 2.2 - 0.09 * np.maximum(0.42 - xz[1], 0) ** 1.3
    for (wx, r) in (FRONT, REAR):
        d = np.hypot(xz[0] - wx, xz[1] - r)
        # Rozšířený blatník: rovný límec kolem kola s ostrou hranou.
        width = width + 0.040 * step(-d, -0.530, -0.487)
    # Prolis ve dveřích, ať bok není jen hladká plocha.
    door = step(xz[0], 0.5, 0.75) * step(-xz[0], -2.2, -1.95)
    width = width - 0.045 * door * bump(xz[1], 0.40, 0.13)
    # Ostrá linka přes celý bok, dozadu stoupá.
    line = 0.735 - 0.022 * (xz[0] - 1.2)
    width = width + 0.016 * step(xz[1] - line, -0.055, 0.0) * step(line + 0.016 - xz[1], 0.0, 0.016) * step(xz[0], -0.75, -0.3) * step(-xz[0], -2.5, -2.0)
    slope = np.gradient(width, h, h)
    side = (ay - width[:, None, :]) / np.sqrt(1 + slope[0] ** 2 + slope[1] ** 2)[:, None, :]

    # Čumák a záď, při pohledu shora zaoblené.
    yz = ay[0, :, 0][:, None], z[0, 0, :][None, :]
    nose = 3.56 - 0.40 * (yz[0] / 0.98) ** 2.6 - 0.05 * bump(yz[1], 0.2, 0.14) - 0.55 * np.maximum(yz[1] - 0.56, 0) ** 1.5
    slope = np.gradient(nose, h, h)
    front = (x - nose[None]) / np.sqrt(1 + slope[0] ** 2 + slope[1] ** 2)[None]
    # Nahoře odtrhová hrana, pod ní se záď lomí dovnitř.
    tail = -0.95 + 0.15 * (yz[0] / 0.95) ** 3 - 0.13 * step(yz[1], 0.80, 0.93) + 0.05 * bump(yz[1], 0.52, 0.16)
    slope = np.gradient(tail, h, h)
    back = (tail[None] - x) / np.sqrt(1 + slope[0] ** 2 + slope[1] ** 2)[None]
    floor = FLOOR(x) - z

    body = smax(deck, side, 0.10)
    body = smax(body, front, 0.09)
    body = smax(body, back, 0.035)
    body = smax(body, floor, 0.03)

    # Kabina.
    roof = ROOF(xy[0]) - 0.07 * (xy[1] / 0.6) ** 2.0
    slope = np.gradient(roof, h, h)
    roof = (z - roof[:, :, None]) / np.sqrt(1 + slope[0] ** 2 + slope[1] ** 2)[:, :, None]
    cabin_side = CABIN_LOW(xz[0]) - CABIN_LEAN(xz[0]) * np.maximum(xz[1] - 0.86, -0.1) - 0.35 * np.maximum(xz[1] - 0.95, 0) ** 2
    slope = np.gradient(cabin_side, h, h)
    cabin_side = (ay - cabin_side[:, None, :]) / np.sqrt(1 + slope[0] ** 2 + slope[1] ** 2)[:, None, :]
    cabin = smax(roof, cabin_side, 0.10)
    cabin = np.maximum(cabin, np.maximum(0.7 - z, np.maximum(x - 1.98, -0.92 - x)))
    body = smin(body, cabin, 0.040)

    smooth = body
    # Dutina kabiny, aby bylo skly vidět dovnitř. Její stěny se dělají zvlášť.
    room = np.maximum(smooth + 0.016, np.maximum(np.maximum(x - 1.72, -0.72 - x), 0.40 - z))
    room = np.maximum(room, np.where(x > 1.0, 0.72 - z, -1.0))
    for wx, r in (FRONT, REAR):
        room = np.maximum(room, -np.maximum(np.hypot(x - wx, z - r) - 0.435, 0.56 - ay))
    # Podběhy.
    for (wx, r), inner in ((FRONT, 0.60), (REAR, 0.60)):
        arch = np.maximum(np.hypot(x - wx, z - (r + 0.012)) - 0.405, inner - ay)
        body = smax(body, -arch, 0.012)

    # Vybrání masky, bočních sání, výdechů a zadní části.
    body = np.maximum(body, -np.maximum(grille_region(x, y, z), 3.36 - 0.2 * ay - x))
    body = np.maximum(body, -np.maximum(intake_region(x, y, z), 3.30 - 0.32 * np.maximum(ay - 0.5, 0) - x))
    body = np.maximum(body, -np.maximum(bonnet_vent_region(x, y, z), top[:, :, None] - 0.05 - z))
    body = np.maximum(body, -np.maximum(side_vent_region(x, y, z), 0.86 - ay))
    body = np.maximum(body, -np.maximum(rear_panel_region(x, y, z), x + 0.80))
    body = np.maximum(body, -np.maximum(corner_vent_region(x, y, z), x + 0.76))
    body = np.maximum(body, -np.maximum(fender_vent_region(x, y, z), top[:, :, None] - 0.06 - z))
    body = np.maximum(body, -np.maximum(headlight_region(x, y, z), -0.050 - smooth))
    body = np.maximum(body, -np.maximum(taillight_region(x, y, z), -0.012 - smooth))
    return body.astype(np.float32), smooth.astype(np.float32), room.astype(np.float32)


# ---------- oblasti: záporné uvnitř ----------


def polygon(u, v, points):
    """Konvexní mnohoúhelník proti směru hodin, jen přibližná vzdálenost."""
    d = -np.inf
    for (u0, v0), (u1, v1) in zip(points, points[1:] + points[:1]):
        length = np.hypot(u1 - u0, v1 - v0)
        d = np.maximum(d, ((v1 - v0) * (u - u0) - (u1 - u0) * (v - v0)) / length)
    return d


def soft_polygon(u, v, points, r):
    d = None
    for (u0, v0), (u1, v1) in zip(points, points[1:] + points[:1]):
        length = np.hypot(u1 - u0, v1 - v0)
        e = ((v1 - v0) * (u - u0) - (u1 - u0) * (v - v0)) / length
        d = e if d is None else smax(d, e, r)
    return d


def grille_region(x, y, z):
    """Velká maska, dole širší."""
    d = soft_polygon(np.abs(y), z, [(-0.5, 0.235), (0.50, 0.235), (0.40, 0.575), (-0.5, 0.595)], 0.07)
    return np.maximum(d, 3.0 - x)


def intake_region(x, y, z):
    d = soft_polygon(np.abs(y), z, [(0.585, 0.20), (0.86, 0.22), (0.83, 0.43), (0.545, 0.36)], 0.05)
    return np.maximum(d, 3.0 - x)


def bonnet_vent_region(x, y, z):
    d = soft_polygon(x, np.abs(y), [(2.02, 0.17), (2.62, 0.15), (2.56, 0.40), (2.08, 0.46)], 0.05)
    return np.maximum(d, 0.7 - z)


def side_vent_region(x, y, z):
    d = soft_polygon(x, z, [(1.93, 0.30), (2.16, 0.30), (2.10, 0.70), (1.80, 0.70)], 0.05)
    return np.maximum(d, 0.8 - np.abs(y))


def rear_panel_region(x, y, z):
    d = soft_polygon(np.abs(y), z, [(-0.9, 0.36), (0.55, 0.36), (0.63, 0.575), (-0.9, 0.595)], 0.05)
    return np.maximum(d, x + 0.7)


def corner_vent_region(x, y, z):
    """Svislý výdech za zadním kolem."""
    d = soft_polygon(np.abs(y), z, [(0.71, 0.34), (0.87, 0.36), (0.88, 0.62), (0.76, 0.62)], 0.04)
    return np.maximum(d, x + 0.7)


def fender_vent_region(x, y, z):
    """Žebra nad předním kolem."""
    d = soft_polygon(x, np.abs(y), [(2.40, 0.70), (2.86, 0.68), (2.84, 0.86), (2.42, 0.89)], 0.04)
    return np.maximum(d, 0.7 - z)


def windscreen_region(x, y, z):
    ay = np.abs(y)
    low = 1.60 - 0.32 * ay**2  # spodní okraj skla
    high = 0.94 - 0.30 * ay**2
    d = smax(x - low, high - x, 0.05)
    pillar = ay - (0.665 - 0.42 * (z - 0.95))
    return np.maximum(smax(d, pillar, 0.05), 0.90 - z)


def side_window_region(x, y, z):
    d = soft_polygon(
        x, z, [(0.33, 0.955), (1.50, 0.945), (1.36, 1.015), (1.08, 1.110), (0.72, 1.152), (0.20, 1.120), (-0.10, 1.035)][::1],
        0.05,
    )
    return np.maximum(d, (0.545 - 0.05 * step(-x, -0.3, 0.2)) - np.abs(y) - 0.30 * (z - 1.0))


def rear_window_region(x, y, z):
    ay = np.abs(y)
    d = smax(x + 0.02 + 0.10 * ay**2, -0.70 - x + 0.1 * ay**2, 0.06)
    d = smax(d, ay - 0.47 - 0.18 * (x + 0.35), 0.08)
    return np.maximum(d, 0.92 - z)


def headlight_region(x, y, z):
    ay = np.abs(y)
    d = soft_polygon(ay, z, [(0.56, 0.575), (0.80, 0.590), (0.965, 0.665), (0.93, 0.735), (0.78, 0.715), (0.60, 0.635)], 0.04)
    return np.maximum(d, 2.88 - x)


def taillight_region(x, y, z):
    d = soft_polygon(np.abs(y), z, [(0.40, 0.742), (0.99, 0.700), (0.99, 0.790), (0.40, 0.790)], 0.03)
    return np.maximum(d, x + 0.74)


def lower_carbon_region(x, y, z):
    """Spodní lem auta je z karbonu."""
    line = 0.20 + 0.05 * step(-x, 0.3, 0.9) - 0.02 * step(x, 2.8, 3.4)
    return z - line


def well_region(x, y, z):
    """Vnitřek podběhů."""
    d = np.inf
    for wx, r in (FRONT, REAR):
        d = np.minimum(d, np.maximum(np.hypot(x - wx, z - (r + 0.012)) - 0.4115, 0.55 - np.abs(y)))
    return d


# ---------- doplňky ----------


def splitter(g):
    ay = np.abs(g.y)
    plan = np.maximum(g.x - (3.70 - 0.42 * (ay / 1.0) ** 3), 2.95 - g.x)
    d = np.maximum(smax(plan, ay - 1.0, 0.08), np.abs(g.z - 0.092) - 0.010)
    # Svislé konce lišty.
    fence = g.box((0, 0, 0), (0, 0, 0)) * 0 + np.maximum(np.abs(ay - 0.985) - 0.007, soft_polygon(g.x, g.z, [(2.98, 0.09), (3.36, 0.09), (3.30, 0.17), (3.0, 0.20)], 0.02))
    # Dvě křidélka na rozích.
    for low, back in ((0.36, 3.02), (0.50, 3.05)):
        tilt = g.z - low - 0.30 * (3.32 - g.x)
        blade = np.maximum(np.abs(tilt) - 0.007, np.maximum(back - g.x, g.x - 3.34 + 0.6 * np.maximum(ay - 0.90, 0)))
        blade = np.maximum(blade, np.maximum(ay - 1.015, 0.80 - ay))
        d = np.minimum(d, blade)
    return np.minimum(d, fence)


def skirts(g):
    ay = np.abs(g.y)
    edge = 1.0 - 0.03 * step(g.x, 1.7, 2.1)
    d = np.maximum(np.maximum(g.x - 2.16, 0.46 - g.x), np.maximum(ay - edge, 0.80 - ay))
    d = np.maximum(d, np.abs(g.z - 0.100) - 0.011)
    fin = np.maximum(np.abs(ay - 0.985) - 0.007, soft_polygon(g.x, g.z, [(0.48, 0.10), (0.95, 0.10), (0.75, 0.15), (0.50, 0.22)], 0.03))
    return np.minimum(d, fin)


def diffuser(g):
    ay = np.abs(g.y)
    slope = 0.10 + 0.25 * np.clip((-0.36 - g.x) / 0.62, 0, 2) ** 1.15
    d = np.maximum(np.abs(g.z - slope) - 0.010, np.maximum(np.maximum(-1.0 - g.x, g.x + 0.34), ay - 0.86))
    for at in (0.0, 0.26, 0.52, 0.80):
        fin = np.maximum(np.abs(ay - at) - 0.006, np.maximum(g.z - slope, 0.105 + 0.55 * np.maximum(-0.72 - g.x, 0) - g.z))
        d = np.minimum(d, np.maximum(fin, np.maximum(-1.02 - g.x, g.x + 0.38)))
    return d


def wing(g):
    """Zadní křídlo na labutích krcích."""
    ay = np.abs(g.y)
    def blade(cx, cz, chord, thick, angle, camber):
        c, s = np.cos(angle), np.sin(angle)
        u = ((g.x - cx) * c + (g.z - cz) * s) / chord  # 0 zadní hrana, 1 náběžná
        w = -(g.x - cx) * s + (g.z - cz) * c
        t = np.clip(1 - u, 0.0, 1)
        half = 5 * thick * chord * (0.2969 * np.sqrt(t) - 0.126 * t - 0.3516 * t**2 + 0.2843 * t**3 - 0.09 * t**4)
        mid = -camber * chord * 4 * t * (1 - t)
        return np.maximum(np.abs(w - mid) - half - 0.002, np.maximum(-u, u - 1) * chord)
    d = blade(-1.23, 1.205, 0.33, 0.12, -0.10, 0.07)
    d = np.maximum(d, ay - 0.93)
    gurney = np.maximum(np.maximum(np.abs(g.x + 1.232) - 0.005, np.abs(g.z - 1.215) - 0.018), ay - 0.93)
    d = np.minimum(d, gurney)
    plate = np.maximum(np.abs(ay - 0.935) - 0.006, soft_polygon(g.x, g.z, [(-1.27, 1.03), (-0.98, 1.05), (-0.85, 1.12), (-0.86, 1.225), (-1.27, 1.255)], 0.05))
    d = np.minimum(d, plate)
    # Držák jde ze zádě nahoru a shora chytá křídlo.
    path = [(-0.70, 0.88), (-0.735, 1.08), (-0.81, 1.21), (-0.93, 1.262), (-1.06, 1.245), (-1.09, 1.18)]
    neck = np.inf
    for (x0, z0), (x1, z1) in zip(path, path[1:]):
        dx, dz = x1 - x0, z1 - z0
        t = np.clip(((g.x - x0) * dx + (g.z - z0) * dz) / (dx * dx + dz * dz), 0, 1)
        neck = np.minimum(neck, np.hypot(g.x - x0 - t * dx, g.z - z0 - t * dz) - 0.030)
    return np.minimum(d, np.maximum(neck, np.abs(ay - 0.33) - 0.008))


def mirror_pods(g):
    ay = np.abs(g.y)
    # Kapka uříznutá vzadu, kde je sklo.
    t = np.clip((g.x - 1.40) / 0.17, 0, 1)
    size = np.sqrt(np.maximum(1 - t**2.2, 1e-4))
    pod = smax(np.abs(ay - 0.955 + 0.05 * t) - 0.108 * size, np.abs(g.z - 1.030) - 0.058 * size, 0.045)
    return smax(pod, np.maximum(1.40 - g.x, g.x - 1.57), 0.012)


def mirror_arms(g):
    ay = np.abs(g.y)
    d = np.inf
    for x, z in ((1.45, 0.945), (1.51, 0.925)):
        d = np.minimum(d, segment(g, (x, 0.70, z), (x - 0.01, 0.90, 1.005), 0.011, mirror=True))
    glass = np.maximum(np.abs(g.x - 1.399) - 0.004, smax(np.abs(ay - 0.955) - 0.092, np.abs(g.z - 1.030) - 0.044, 0.03))
    return np.minimum(d, glass)


def grille_bars(g):
    ay = np.abs(g.y)
    bars = np.inf
    for i in range(8):
        bars = np.minimum(bars, np.abs(ay - i * 0.062) - 0.006)
    d = np.maximum(np.maximum(bars, grille_region(g.x, g.y, g.z) - 0.004), np.abs(g.x - 3.475 + 0.16 * ay**2 + 0.12 * (g.z - 0.4)) - 0.014)
    ring = np.maximum(np.abs(grille_region(g.x, g.y, g.z)) - 0.010, np.abs(g.x - 3.485 + 0.24 * ay**2.4 + 0.10 * (g.z - 0.4)) - 0.022)
    return np.minimum(d, ring)


def louvres(g):
    """Lamely ve výdechu kapoty a boku."""
    ay = np.abs(g.y)
    top = DECK(g.x) - 0.035 * (ay / 0.9) ** 2
    d = np.inf
    for i in range(5):
        at = 2.12 + i * 0.105
        d = np.minimum(d, np.abs((g.x - at) + 1.1 * (g.z - top + 0.02)) * 0.67 - 0.006)
    hood = np.maximum(np.maximum(d, bonnet_vent_region(g.x, g.y, g.z)), np.maximum(g.z - top - 0.002, top - 0.05 - g.z))
    d = np.inf
    for i in range(4):
        d = np.minimum(d, np.abs(g.z - 0.37 - i * 0.085 - 0.25 * (2.0 - g.x)) - 0.007)
    side = np.maximum(np.maximum(d, side_vent_region(g.x, g.y, g.z)), np.maximum(ay - 0.915, 0.82 - ay))
    # Žebra nad koly jdou napříč.
    d = np.inf
    for i in range(5):
        d = np.minimum(d, np.abs((g.x - 2.455 - i * 0.085) + 0.9 * (g.z - top - 0.03)) * 0.74 - 0.006)
    over = DECK(g.x) - 0.035 * (ay / 0.9) ** 2 + FENDER(g.x) * bump(ay, 0.80, 0.21)
    fender = np.maximum(np.maximum(d, fender_vent_region(g.x, g.y, g.z)), np.maximum(g.z - over - 0.003, over - 0.055 - g.z))
    return np.minimum(np.minimum(hood, side), fender)


def segment(g, a, b, r, mirror=False):
    y = np.abs(g.y) if mirror else g.y
    a, b = np.array(a, float), np.array(b, float)
    d = b - a
    t = np.clip(((g.x - a[0]) * d[0] + (y - a[1]) * d[1] + (g.z - a[2]) * d[2]) / (d @ d), 0, 1)
    return np.sqrt((g.x - a[0] - t * d[0]) ** 2 + (y - a[1] - t * d[1]) ** 2 + (g.z - a[2] - t * d[2]) ** 2) - r


def cage(g):
    """Ochranná klec."""
    d = np.inf
    pipes = [
        ((-0.05, 0.60, 0.42), (-0.05, 0.56, 0.92)), ((-0.05, 0.56, 0.92), (-0.05, 0.42, 1.055)),
        ((-0.05, 0.42, 1.055), (-0.05, 0.0, 1.075)), ((-0.05, 0.42, 1.055), (0.75, 0.44, 1.125)),
        ((0.75, 0.44, 1.125), (1.42, 0.60, 0.885)), ((0.75, 0.44, 1.125), (0.75, 0.0, 1.15)),
        ((-0.05, 0.42, 1.03), (-0.62, 0.36, 0.72)), ((0.0, 0.62, 0.50), (1.40, 0.66, 0.78)),
        ((0.0, 0.62, 0.78), (1.40, 0.66, 0.50)),
    ]
    for a, b in pipes:
        d = np.minimum(d, segment(g, a, b, 0.021, mirror=True))
    d = np.minimum(d, segment(g, (-0.05, 0.42, 1.04), (-0.05, -0.56, 0.50), 0.019))
    return np.minimum(d, segment(g, (-0.05, -0.42, 1.04), (-0.05, 0.56, 0.50), 0.019))


DRIVER = 0.35  # jezdec sedí vlevo


def cockpit(g):
    """Sedačka, přístrojová deska a volant."""
    y = g.y - DRIVER
    back = smax(np.abs(g.x - 0.12 + 0.28 * (g.z - 0.7)) - 0.055, smax(np.abs(y) - 0.235, np.maximum(0.42 - g.z, g.z - 1.03), 0.08), 0.03)
    # Boční opěrky u hlavy a ramen.
    wings = smax(np.abs(np.abs(y) - 0.225) - 0.022, soft_polygon(g.x, g.z, [(0.05, 0.45), (0.45, 0.45), (0.34, 0.80), (0.30, 1.00), (0.02, 1.02)], 0.06), 0.015)
    top = 0.875 - 0.05 * (g.y / 0.6) ** 2
    dash = smax(smax(np.abs(g.x - 1.36) - 0.33, np.abs(g.y) - 0.70, 0.05), np.maximum(g.z - top, 0.62 - g.z), 0.06)
    hood = smax(np.hypot((g.x - 1.03) * 0.55, 0) - 0.05, smax(np.abs(y) - 0.13, np.abs(g.z - 0.86) - 0.05, 0.03), 0.03)
    console = smax(np.abs(g.x - 0.86) - 0.26, smax(np.abs(g.y) - 0.09, np.abs(g.z - 0.55) - 0.13, 0.03), 0.03)
    # Volant je nakloněný k jezdci.
    u = (g.x - 0.80) * 0.94 + (g.z - 0.80) * 0.34
    v = -(g.x - 0.80) * 0.34 + (g.z - 0.80) * 0.94
    ring = smax(np.hypot(y, v), np.abs(v) + 0.035, 0.03)
    wheel = np.hypot(ring - 0.145, u) - 0.017
    spoke = smax(np.abs(u) - 0.014, smax(np.abs(y) - 0.135, np.abs(v) - 0.045, 0.02), 0.01)
    parts = [back, wings, dash, hood, console, wheel, spoke]
    return np.minimum.reduce(np.broadcast_arrays(*parts))


def suit(g):
    y = g.y - DRIVER
    body = np.sqrt(((g.x - 0.27 + 0.22 * (g.z - 0.7)) / 0.62) ** 2 + (y / 0.95) ** 2 + (np.maximum(np.abs(g.z - 0.66) - 0.14, 0)) ** 2) - 0.185
    for side in (1, -1):
        shoulder, elbow, hand = (0.26, DRIVER + side * 0.18, 0.82), (0.50, DRIVER + side * 0.235, 0.68), (0.77, DRIVER + side * 0.135, 0.80)
        body = smin(body, segment(g, shoulder, elbow, 0.058), 0.04)
        body = smin(body, segment(g, elbow, hand, 0.045), 0.03)
    return body


def helmet(g):
    y = g.y - DRIVER
    d = (np.sqrt(((g.x - 0.30) / 0.140) ** 2 + (y / 0.118) ** 2 + ((g.z - 0.985) / 0.128) ** 2) - 1) * 0.12
    chin = (np.sqrt(((g.x - 0.355) / 0.105) ** 2 + (y / 0.090) ** 2 + ((g.z - 0.915) / 0.062) ** 2) - 1) * 0.07
    return smin(d, chin, 0.04)


LAMPS = ((0.695, 0.648, 0.036), (0.800, 0.672, 0.036))


def lamp_housings(g, front):
    """Prstence kolem čoček ve světlometu."""
    ay = np.abs(g.y)
    d = np.inf
    for y, z, r in LAMPS:
        at = front(y, z) - 0.034
        d = np.minimum(d, np.maximum(np.abs(np.hypot(ay - y, g.z - z) - r) - 0.005, np.abs(g.x - at) - 0.018))
    return d


def lamps(g, front):
    """Svítící čočky a proužek denního svícení."""
    ay = np.abs(g.y)
    d = np.inf
    for y, z, r in LAMPS:
        lens = np.sqrt((ay - y) ** 2 + (g.z - z) ** 2 + (1.6 * (g.x - front(y, z) + 0.046)) ** 2) - r + 0.006
        d = np.minimum(d, lens)
    line = 0.603 + 0.20 * (ay - 0.60) + 0.45 * np.maximum(ay - 0.80, 0) ** 1.3
    strip = np.maximum(np.maximum(np.abs(g.z - line) - 0.0055, np.abs(g.x - front(ay, line) + 0.020) - 0.010), np.maximum(0.60 - ay, ay - 0.925))
    return np.minimum(d, strip)


def calipers(g):
    """Brzdové třmeny drží na autě a s kolem se netočí."""
    ay = np.abs(g.y)
    d = np.inf
    for (wx, r), track, front in ((FRONT, TRACK_FRONT, -1), (REAR, TRACK_REAR, 1)):
        u, w = (g.x - wx) * front, g.z - r
        ring = np.hypot(u, w)
        angle = np.abs(np.arctan2(w, u) - 0.35)
        d = np.minimum(d, smax(np.abs(ring - 0.166) - 0.036, smax((angle - 0.62) * 0.16, np.abs(ay - track + 0.012) - 0.040, 0.012), 0.012))
    return d


def rear_mesh(g):
    """Lem kolem zadního otvoru a koncovky výfuku."""
    ay = np.abs(g.y)
    pipe = np.hypot(ay - 0.17, g.z - 0.475)
    pipe = np.maximum(np.maximum(pipe - 0.052, 0.044 - pipe), np.maximum(-0.985 - g.x, g.x + 0.80))
    return pipe


def details(g):
    """Střešní sání, anténa a stěrač."""
    ay = np.abs(g.y)
    scoop = soft_polygon(g.x, g.z, [(0.36, 1.18), (0.80, 1.20), (0.78, 1.275), (0.62, 1.278)], 0.03)
    scoop = smax(scoop, ay - 0.105 - 0.05 * (g.x - 0.36), 0.03)
    hole = np.maximum(np.maximum(ay - 0.105, np.abs(g.z - 1.243) - 0.016), 0.68 - g.x)
    scoop = np.maximum(scoop, -hole)
    antenna = np.maximum(np.hypot(g.x - 0.18 + 0.3 * (g.z - 1.15), g.y - 0.18) - 0.005, np.maximum(1.10 - g.z, g.z - 1.34))
    # Stěrač.
    wiper = np.minimum(segment(g, (1.60, 0.10, 0.955), (1.30, 0.06, 1.108), 0.007), segment(g, (1.45, 0.02, 1.035), (1.16, 0.13, 1.168), 0.006))
    return np.minimum(np.minimum(scoop, antenna), wiper)


# ---------- kolo, osa y, střed v počátku ----------


def wheel_parts(radius, h):
    g = Grid((-radius - 0.03, -0.20, -radius - 0.03), (radius + 0.03, 0.20, radius + 0.03), h)
    r = np.hypot(g.x, g.z)
    angle = np.arctan2(g.z, g.x)
    half = TYRE_WIDTH / 2
    rim_radius = 0.235
    # Pneumatika s mírně vypouklým bokem.
    tyre = smax(r - radius + 0.10 * np.maximum(np.abs(g.y) - 0.09, 0) ** 1.6, np.abs(g.y) - half + 0.018 * ((r - 0.29) / 0.06) ** 2, 0.045)
    tyre = np.maximum(tyre, rim_radius + 0.004 - r)
    # Ráfek: lem, 10 paprsků do Y, náboj s centrální maticí. Ven je +y.
    barrel = np.maximum(np.maximum(r - rim_radius - 0.006, rim_radius - 0.012 - r), np.abs(g.y) - half + 0.012)
    lip = np.maximum(np.maximum(r - rim_radius - 0.010, rim_radius - 0.026 - r), np.abs(g.y - half + 0.018) - 0.010)
    spokes = np.inf
    for i in range(7):
        a = np.angle(np.exp(1j * (angle - i * 2 * np.pi / 7)))
        across, along = r * np.sin(a), r * np.cos(a)
        fork = np.clip((along - 0.085) / 0.15, 0, 1) * 0.046
        spoke = np.maximum(np.abs(np.abs(across) - fork) - 0.0125 + 0.012 * (along - 0.1), 0.03 - along)
        spokes = np.minimum(spokes, spoke)
    face = 0.125 - 0.055 * np.clip(1 - r / 0.23, 0, 1) ** 1.2
    spokes = np.maximum(np.maximum(spokes, r - rim_radius + 0.004), np.abs(g.y - face + 0.014) - 0.016)
    hub = np.maximum(r - 0.062, np.abs(g.y - 0.045) - 0.035)
    rim = smin(np.minimum(barrel, lip), smin(spokes, hub, 0.012), 0.012)
    hexagon = np.max([r * np.cos(np.angle(np.exp(1j * (angle - k * np.pi / 3)))) for k in range(6)], axis=0)
    nut = np.maximum(hexagon - 0.036, np.abs(g.y - 0.088) - 0.018)
    # Děrovaný kotouč.
    disc = np.maximum(np.maximum(r - 0.196, 0.095 - r), np.abs(g.y + 0.01) - 0.016)
    for ring, count, turn in ((0.125, 12, 0.0), (0.150, 16, 0.1), (0.176, 20, 0.05)):
        a = np.angle(np.exp(1j * count * (angle - turn))) / count
        disc = np.maximum(disc, 0.0065 - np.hypot(r - ring, ring * a))
    return [(g.mesh(tyre), RUBBER), (g.mesh(rim), RIM), (g.mesh(nut), METAL), (g.mesh(disc), DISC)]


# ---------- zastínění ----------


def directions(count):
    i = np.arange(count) + 0.5
    z = 1 - 2 * i / count
    a = np.pi * (1 + 5**0.5) * i
    r = np.sqrt(1 - z * z)
    return np.stack([r * np.cos(a), r * np.sin(a), z], 1).astype(np.float32)


class Shade:
    """Kolik oblohy je z povrchu vidět. Bez toho by spáry, výdechy a podběhy vypadaly ploše."""

    def __init__(self, low, high, h, fields):
        g = Grid(low, high, h)
        solid = np.zeros(g.shape, bool)
        for field in fields:
            solid |= np.broadcast_to(field(g), g.shape) < 0.25 * h
        self.solid, self.low, self.h = solid, np.array(low, np.float32), h

    def __call__(self, mesh):
        p, n, _ = mesh
        with ThreadPoolExecutor() as pool:
            parts = pool.map(lambda k: self.part(p[k : k + 20000], n[k : k + 20000]), range(0, len(p), 20000))
            return np.concatenate([np.zeros(0, np.float32), *parts])

    def part(self, p, n):
        light, total = np.zeros(len(p), np.float32), np.zeros(len(p), np.float32)
        top = np.array(self.solid.shape) - 1
        steps = self.h * np.array([0.9, 1.9, 3.1, 4.7, 6.8, 9.5, 13, 18, 25, 34], np.float32)
        for d in directions(72):
            weight = n @ d
            use = np.nonzero(weight > 0.02)[0]
            start = p[use] + n[use] * 1.3 * self.h - self.low
            seen = np.ones(len(use), np.float32)
            for s in steps:
                at = np.round((start + d * s) / self.h).astype(np.int32)
                inside = np.all((at >= 0) & (at <= top), axis=1)
                i, j, k = np.clip(at, 0, top).T
                # Vzdálenější překážka stíní míň, odráží se od ní světlo.
                seen = np.minimum(seen, np.where(inside & self.solid[i, j, k], 0.75 * s / steps[-1], 1.0))
            light[use] += weight[use] * seen
            total[use] += weight[use]
        return light / np.maximum(total, 1e-6)


# ---------- sestavení ----------


def flipped(mesh):
    p, n, f = mesh
    return p, -n, f[:, ::-1]


def build(draft):
    h = 0.018 if draft else 0.009
    fine = 0.012 if draft else 0.0045
    g = Grid((-1.14, -1.12, 0.04), (3.68, 1.12, 1.30), h)
    parts, glass = [], []
    body, smooth, room = body_field(g)
    rest = g.mesh(body, smooth)
    recess = lambda region, grow=0.010: (lambda x, y, z: region(x, y, z) - grow)

    # Kryty světel jsou kus původního hladkého povrchu.
    for region in (headlight_region,):
        cover, _ = split(g.mesh(smooth), region)
        glass.append((cover, GLASS))
    for region, material in (
        (well_region, BLACK),
        (recess(grille_region), BLACK),
        (recess(intake_region), BLACK),
        (recess(bonnet_vent_region), BLACK),
        (recess(fender_vent_region), BLACK),
        (recess(side_vent_region), BLACK),
        (recess(rear_panel_region), MESH),
        (recess(corner_vent_region), BLACK),
        (recess(headlight_region, 0.012), BLACK),
        (taillight_region, TAILLIGHT),
        (lower_carbon_region, CARBON),
    ):
        inside, rest = split(rest, region)
        parts.append((inside, material))
    windows = (windscreen_region, side_window_region, rear_window_region)
    lining = flipped(g.mesh(room))
    for region in windows:
        pane, rest = split(rest, region)
        # Okraj skla je černý a zakrývá spáru mezi karoserií a vnitřkem.
        clear, border = split(pane, recess(region, -0.022))
        glass.append((clear, GLASS))
        parts.append((border, FRIT))
        _, lining = split(lining, recess(region, -0.008))
    parts.append((rest, PAINT))
    parts.append((lining, INTERIOR))

    # Kde má čumák povrch, ať světla sedí těsně za krytem.
    depth = g.axes[0][len(g.axes[0]) - 1 - np.argmax(smooth[::-1] < 0, axis=0)]
    surface = RegularGridInterpolator((g.axes[1], g.axes[2]), gaussian_filter(depth, 0.02 / h), bounds_error=False, fill_value=0.0)
    front = lambda y, z: surface(np.stack(np.broadcast_arrays(y, z), -1)).astype(np.float32)

    fields = [lambda c: resample(np.maximum(body, -room), g, c)]

    def extra(low, high, step_size, field, material, hides=True):
        box = Grid(low, high, step_size)
        parts.append((box.mesh(field(box)), material))
        if hides:
            fields.append(field)

    extra((2.92, -1.05, 0.06), (3.74, 1.05, 0.68), fine * 1.2, splitter, CARBON)
    extra((0.42, -1.05, 0.06), (2.20, 1.05, 0.26), fine * 1.2, skirts, CARBON)
    extra((-1.13, -0.90, 0.07), (-0.34, 0.90, 0.42), fine * 1.2, diffuser, CARBON)
    extra((-1.30, -0.97, 0.85), (-0.66, 0.97, 1.32), fine, wing, CARBON)
    extra((1.36, -1.12, 0.92), (1.60, 1.12, 1.12), fine, mirror_pods, PAINT)
    extra((1.36, -1.12, 0.88), (1.60, 1.12, 1.12), fine, mirror_arms, CARBON)
    extra((3.28, -0.56, 0.20), (3.56, 0.56, 0.63), fine, grille_bars, RIM)
    extra((1.76, -1.0, 0.26), (2.92, 1.0, 1.0), fine * 1.2, louvres, BLACK)
    extra((0.10, -0.40, 0.90), (1.66, 0.40, 1.36), fine, details, CARBON)
    extra((-1.02, -0.30, 0.38), (-0.76, 0.30, 0.58), fine, rear_mesh, METAL)
    extra((3.10, -1.0, 0.56), (3.56, 1.0, 0.76), fine, lambda c: lamp_housings(c, front), METAL, False)
    extra((3.10, -1.0, 0.56), (3.56, 1.0, 0.76), fine, lambda c: lamps(c, front), LAMP, False)
    extra((-0.30, -1.0, 0.10), (2.95, 1.0, 0.60), fine * 1.4, calipers, CALIPER)
    extra((-0.68, -0.74, 0.38), (1.50, 0.74, 1.20), fine * 1.7, cage, SUIT)
    extra((0.0, -0.74, 0.38), (1.74, 0.74, 1.08), fine * 1.7, cockpit, INTERIOR)
    extra((0.0, 0.0, 0.38), (0.90, 0.70, 1.0), fine * 1.7, suit, SUIT)
    extra((0.10, 0.15, 0.80), (0.52, 0.55, 1.16), fine * 1.3, helmet, HELMET)

    def wheels_field(c):
        d = np.inf
        for (wx, r), track in ((FRONT, TRACK_FRONT), (REAR, TRACK_REAR)):
            d = np.minimum(d, np.maximum(np.hypot(c.x - wx, c.z - r) - r + 0.01, np.abs(np.abs(c.y) - track) - 0.14))
        return d

    shade = Shade((-1.32, -1.14, 0.0), (3.76, 1.14, 1.36), 0.036 if draft else 0.02, fields + [wheels_field, lambda c: c.z - 0.001])
    error = 0.0014 if not draft else 0.002
    static = [(simplify(m, error, shade(m)), material) for m, material in parts]
    clear = [(simplify(m, error, np.ones(len(m[0]), np.float32)), material) for m, material in glass]
    wheels = []
    for _, r in (FRONT, REAR):
        meshes = wheel_parts(r, 0.008 if draft else 0.0045)
        solid = [lambda c, r=r: np.maximum(np.maximum(np.hypot(c.x, c.z) - r + 0.01, 0.235 - np.hypot(c.x, c.z)), np.abs(c.y) - 0.14)]
        solid.append(lambda c: np.maximum(np.hypot(c.x, c.z) - 0.19, np.abs(c.y + 0.01) - 0.02))
        solid.append(lambda c: np.where(np.hypot(c.x, c.z) < 0.24, c.y + 0.03, 1.0))
        dim = Shade((-0.4, -0.22, -0.4), (0.4, 0.26, 0.4), 0.012, solid)
        wheels.append([(simplify(m, 0.0008, dim(m)), material) for m, material in meshes])
    return static, wheels, clear


def resample(field, g, c):
    """Hodnoty pole z jemné mřížky v hrubší. Mimo ni je prázdno."""
    index = [np.round((a - b[0]) / g.h).astype(int) for a, b in zip(c.axes, g.axes)]
    out = np.full(c.shape, 1.0, np.float32)
    valid = [(i >= 0) & (i < n) for i, n in zip(index, g.shape)]
    out[np.ix_(*valid)] = field[np.ix_(*(i[v] for i, v in zip(index, valid)))]
    return out


def pack(groups):
    """Vrchol po 16 bajtech: poloha i16 v osminách mm, zastínění i16, normála i16, materiál u16."""
    mesh = join([m[:3] for m, _ in groups])
    shade = np.concatenate([m[3] for m, _ in groups])
    material = np.concatenate([np.full(len(m[0]), k, np.uint16) for m, k in groups])
    p, n, f = mesh
    indices = f.astype(np.uint32).reshape(-1)
    order = np.zeros_like(indices)
    mo.optimize_vertex_cache(order, indices, vertex_count=len(p))
    first = np.zeros(len(p), np.int64) - 1
    unique, at = np.unique(order, return_index=True)
    sorted_vertices = unique[np.argsort(at)]
    first[sorted_vertices] = np.arange(len(sorted_vertices))
    data = np.zeros(len(sorted_vertices), np.dtype([("p", "<i2", 3), ("s", "<i2"), ("n", "<i2", 3), ("m", "<u2")]))
    data["p"] = np.round(p[sorted_vertices] * 8000)
    data["s"] = np.round(np.clip(shade[sorted_vertices], 0, 1) * 32767)
    data["n"] = np.round(np.clip(n[sorted_vertices], -1, 1) * 32767)
    data["m"] = material[sorted_vertices]
    return data.tobytes(), first[order].astype("<u4").tobytes()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--draft", action="store_true", help="hrubší a rychlejší")
    args = parser.parse_args()
    static, wheels, clear = build(args.draft)
    pieces = [static, *wheels, clear]
    names = ["karoserie", "přední kolo", "zadní kolo", "skla"]
    out = [b"CAR2", struct.pack("<I", len(pieces))]
    for name, piece in zip(names, pieces):
        vertices, indices = pack(piece)
        out += [struct.pack("<II", len(vertices) // 16, len(indices) // 4), vertices, indices]
        print(f"{name}: {len(indices) // 12} trojúhelníků, {len(vertices) // 16} vrcholů")
    OUTPUT.write_bytes(b"".join(out))
    print(f"{OUTPUT}: {OUTPUT.stat().st_size // 1024} kB")


if __name__ == "__main__":
    main()
