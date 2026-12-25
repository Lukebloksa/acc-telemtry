"""Nakreslí větev jehličnanu a trs listí a uloží je do crates/app/assets/foliage.bin.

Každý obrázek má dva kanály: tvar (0,5 je okraj) a světlost. Za sebou jsou všechny zmenšeniny od 256 do 1 bodu,
vždy nejdřív pro větev a pak pro listí.

    pip install numpy scipy pillow
    python tools/trees/build_foliage.py [náhled.png]
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter

OUTPUT = Path(__file__).parents[2] / "crates/app/assets/foliage.bin"
SIZE = 256
BIG = 2048
random = np.random.default_rng(7)


def canvas():
    shape, light = Image.new("L", (BIG, BIG)), Image.new("L", (BIG, BIG), 128)
    return shape, light, ImageDraw.Draw(shape), ImageDraw.Draw(light)


def line(draws, a, b, width, tone):
    points = [tuple(a), tuple(b)]
    draws[0].line(points, fill=255, width=width)
    draws[1].line(points, fill=int(np.clip(tone, 0, 255)), width=width)


def needles(draws, a, b, length, tone):
    """Větvička z bodu a do b obrostlá jehličím."""
    a, b = np.array(a, float), np.array(b, float)
    way = b - a
    count = int(np.hypot(*way) / 13)
    forward = way / np.hypot(*way)
    left = np.array([-forward[1], forward[0]])
    line(draws, a, b, 12, tone * 0.55)
    for i in range(count):
        t = i / count
        at = a + way * t
        for side in (-1, 1):
            size = length * (1 - 0.55 * t) * random.uniform(0.75, 1.15)
            tip = at + (forward * random.uniform(0.65, 0.95) + left * side) * size * 0.75
            line(draws, at, tip, 13, tone * random.uniform(0.7, 1.2) * (0.85 + 0.3 * t))


def fir():
    """Větev roste zleva doprava, kmen je vlevo uprostřed."""
    shape, light, *draws = canvas()
    middle = BIG / 2
    needles(draws, (0, middle), (BIG * 0.97, middle), 95, 150)
    for i in range(13):
        t = 0.03 + i / 13 * 0.88
        for side in (-1, 1):
            at = BIG * (t + random.uniform(-0.015, 0.015))
            reach = BIG * 0.52 * (1 - t) ** 0.75 * min(1, 0.55 + t * 3) * random.uniform(0.82, 1.05)
            tip = (at + reach * 0.80, middle + side * reach * 0.86)
            needles(draws, (at, middle), tip, 85, 130 + 45 * random.random())
            for part in (0.45, 0.72):
                start = np.array([at, middle]) + (np.array(tip) - (at, middle)) * part
                needles(draws, start, start + np.array([reach * 0.33, side * reach * 0.05]), 65, 150)
    return shape, light


def leaves():
    shape, light, *draws = canvas()
    middle = np.array([BIG / 2, BIG / 2])
    count = 420
    for i in range(count):
        # Od kraje dovnitř a zespodu nahoru, ať světlejší listy leží navrchu.
        angle, radius = random.uniform(0, 2 * np.pi), BIG * 0.43 * np.sqrt(random.uniform(0.0, 1.0))
        radius *= 0.80 + 0.20 * np.sin(angle * 5 + 1) * np.sin(angle * 3)
        at = middle + np.array([np.cos(angle), np.sin(angle)]) * radius
        turn, size = random.uniform(0, 2 * np.pi), random.uniform(62, 105)
        u = np.linspace(-1, 1, 9)
        half = 0.48 * (1 - u**2) ** 0.8
        outline = np.concatenate([np.stack([u, half], 1), np.stack([u, -half], 1)[::-1]]) * size
        c, s = np.cos(turn), np.sin(turn)
        points = [tuple(p) for p in outline @ np.array([[c, s], [-s, c]]) + at]
        tone = 60 + 120 * i / count + random.uniform(-28, 28)
        draws[0].polygon(points, fill=255)
        draws[1].polygon(points, fill=int(np.clip(tone, 0, 255)))
    return shape, light


def levels(pictures):
    """Zmenšeniny. Průhledných míst nesmí s dálkou přibývat, jinak by stromy v dálce řídly."""
    shape, light = (np.asarray(p, np.float32) / 255 for p in pictures)
    covered = shape > 0.5
    usual, share = light[covered].mean(), covered.mean()
    light = np.where(covered, light, 0)
    result, size = [], SIZE
    while size >= 1:
        # Pro malé zmenšeniny stačí vycházet z menšího obrázku, rozmazání je pak rychlé.
        while len(shape) > size * 16:
            half = len(shape) // 2
            shape, light = (v.reshape(half, 2, half, 2).mean((1, 3)) for v in (shape, light))
        step = len(shape) // size
        wide = gaussian_filter(shape, step * 0.45)
        a = wide.reshape(size, step, size, step).mean((1, 3))
        weight = shape.reshape(size, step, size, step).mean((1, 3))
        tone = light.reshape(size, step, size, step).mean((1, 3)) / np.maximum(weight, 1e-3)
        tone = np.where(weight > 0.02, tone, usual)
        # Práh se posune tak, aby zakrytá plocha zůstala stejná.
        threshold = np.quantile(a, 1 - share) if size > 2 else 0.5
        a = np.clip(a * 0.5 / max(threshold, 1e-3), 0, 1)
        result.append(np.round(np.stack([a, tone], 2) * 255).astype(np.uint8))
        size //= 2
    return result


def main():
    chains = [levels(fir()), levels(leaves())]
    OUTPUT.write_bytes(b"".join(level.tobytes() for chain in chains for level in chain))
    print(f"{OUTPUT}: {OUTPUT.stat().st_size // 1024} kB")
    if len(sys.argv) > 1:
        rows = [np.where(c[0][..., :1] > 127, c[0][..., 1:], 255) for c in chains]
        Image.fromarray(np.concatenate(rows, 1)[..., 0]).resize((1024, 512)).save(sys.argv[1])


if __name__ == "__main__":
    main()
