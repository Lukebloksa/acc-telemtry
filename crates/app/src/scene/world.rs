//! 3D okolí trati postavené jen z jednoho zajetého kola.
//!
//! ACC tvar trati neposílá, známe jen kudy auto jelo. Střed silnice, obrubníky a únikové zóny jsou proto odhad:
//! ve vrcholu zatáčky jede auto u vnitřního okraje, takže silnice leží víc ven. Stromy a svodidla jsou kulisa.

use std::{collections::HashMap, f32::consts::TAU};

use acc_telemetrie_core::{
    compare::{SEGMENTS, Trace},
    corners::{corner_facts, find_corners},
};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, vec2, vec3};

/// Směr ke slunci, stejný má scene.wgsl.
pub const SUN: Vec3 = vec3(0.5145, 0.6002, 0.6124);
/// Půlka šířky asfaltu.
pub const HALF_ROAD: f32 = 6.5;
const KERB: f32 = 1.3;
/// Jak blízko okraje musí auto projet, aby tam byl obrubník.
const KERB_DISTANCE: f32 = 4.7;
const RUN_OFF: f32 = 15.0;
const FINE_CELL: f32 = 4.0;
const COARSE: i32 = 6;
const FINE_REACH: f32 = 44.0;
const MARGIN: f32 = 1100.0;
pub const MAX_TREES: usize = 16_000;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct WorldVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// U silnice: metry od středu doleva, metry od startu, stopa auta od středu, síla obrubníku.
    pub road: [f32; 4],
    /// Druh povrchu, čísla zná shader.
    pub surface: f32,
    /// Šířka únikové zóny vlevo a vpravo.
    pub beside: [f32; 2],
}

pub mod surface {
    pub const GRASS: f32 = 0.0;
    pub const ROAD: f32 = 1.0;
    pub const RUN_OFF: f32 = 2.0;
    pub const RAIL: f32 = 3.0;
    pub const POST: f32 = 4.0;
    pub const BOARD: f32 = 5.0;
    pub const GANTRY: f32 = 6.0;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Tree {
    pub position: [f32; 3],
    pub height: f32,
    pub turn: f32,
    pub tint: f32,
    /// 0 jehličnan, 1 listnáč.
    pub kind: f32,
}

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<WorldVertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    fn quad(&mut self, corners: [WorldVertex; 4]) {
        let first = self.vertices.len() as u32;
        self.vertices.extend(corners);
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }

    /// Kvádr z rohu `low` do `high` v osách `right`, nahoru, `forward`.
    fn cuboid(&mut self, origin: Vec3, right: Vec3, forward: Vec3, low: Vec3, high: Vec3, surface: f32) {
        let at = |x: f32, y: f32, z: f32| origin + right * x + Vec3::Y * y + forward * z;
        let mut face = |points: [Vec3; 4], uv: [[f32; 2]; 4]| {
            let normal = (points[1] - points[0]).cross(points[3] - points[0]).normalize_or_zero();
            let corners = std::array::from_fn(|i| WorldVertex {
                position: points[i].into(),
                normal: normal.into(),
                road: [uv[i][0], uv[i][1], 0.0, 0.0],
                surface,
                beside: [0.0; 2],
            });
            self.quad(corners);
        };
        let (l, h) = (low, high);
        let side = |u0: f32, u1: f32| [[u0, l.y], [u1, l.y], [u1, h.y], [u0, h.y]];
        // Přední stěna míří proti jízdě, na tu se kouká jezdec.
        face([at(l.x, l.y, l.z), at(h.x, l.y, l.z), at(h.x, h.y, l.z), at(l.x, h.y, l.z)], side(l.x, h.x));
        face([at(h.x, l.y, h.z), at(l.x, l.y, h.z), at(l.x, h.y, h.z), at(h.x, h.y, h.z)], side(h.x, l.x));
        face([at(h.x, l.y, l.z), at(h.x, l.y, h.z), at(h.x, h.y, h.z), at(h.x, h.y, l.z)], side(9.0, 9.0));
        face([at(l.x, l.y, h.z), at(l.x, l.y, l.z), at(l.x, h.y, l.z), at(l.x, h.y, h.z)], side(9.0, 9.0));
        face([at(l.x, h.y, l.z), at(h.x, h.y, l.z), at(h.x, h.y, h.z), at(l.x, h.y, h.z)], side(9.0, 9.0));
        face([at(l.x, l.y, h.z), at(h.x, l.y, h.z), at(h.x, l.y, l.z), at(l.x, l.y, l.z)], side(9.0, 9.0));
    }
}

/// Místo na trati v jednom z [`SEGMENTS`] bodů.
#[derive(Clone, Copy)]
pub struct Station {
    pub centre: Vec3,
    /// Vodorovný směr doleva od jízdy.
    pub left: Vec3,
    pub forward: Vec3,
    /// Šířka únikové zóny vlevo a vpravo.
    run_off: [f32; 2],
    kerb: [f32; 2],
    line: f32,
}

pub struct World {
    pub stations: Vec<Station>,
    pub length_m: f32,
    pub land: Mesh,
    pub objects: Mesh,
    pub trees: Vec<Tree>,
    pub low: Vec3,
    pub high: Vec3,
    lookup: Lookup,
    noise: Noise,
}

/// Poloha ze hry v osách scény: x doprava, y nahoru, z k jihu.
pub fn to_scene(x: f32, y: f32, z: f32) -> Vec3 {
    vec3(x, y, -z)
}

/// Vyhladí uzavřenou řadu Gaussovou křivkou, `sigma` je v bodech.
pub fn smooth(values: &[f32], sigma: f32) -> Vec<f32> {
    let n = values.len();
    let reach = ((sigma * 3.0).ceil() as usize).min(n / 2 - 1);
    let weights: Vec<f32> =
        (0..=2 * reach).map(|i| (-0.5 * ((i as f32 - reach as f32) / sigma).powi(2)).exp()).collect();
    let sum: f32 = weights.iter().sum();
    (0..n)
        .map(|i| weights.iter().enumerate().map(|(k, w)| w * values[(i + n + k - reach) % n]).sum::<f32>() / sum)
        .collect()
}

impl World {
    /// `None`, když v kole chybí poloha auta.
    pub fn new(trace: &Trace, track: &str) -> Option<Self> {
        let n = SEGMENTS;
        let per_metre = n as f32 / trace.length_m;
        let column = |values: &[f32], metres: f32| smooth(&values[..n], metres * per_metre);
        let (x, y, z) = (column(&trace.x, 6.0), column(&trace.y, 25.0), column(&trace.z, 6.0));
        let line: Vec<Vec3> = (0..n).map(|i| to_scene(x[i], y[i], z[i])).collect();
        let low = line.iter().copied().reduce(Vec3::min)?;
        let high = line.iter().copied().reduce(Vec3::max)?;
        if high.x - low.x < 50.0 || high.z - low.z < 50.0 {
            return None;
        }

        let left_of = |points: &[Vec3], i: usize| {
            let along = points[(i + 1) % n] - points[(i + n - 1) % n];
            vec3(along.z, 0.0, -along.x).normalize_or(Vec3::X)
        };
        // Zakřivení, doleva kladně.
        let left: Vec<Vec3> = (0..n).map(|i| left_of(&line, i)).collect();
        let curvature: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b) = (left[(i + n - 1) % n], left[(i + 1) % n]);
                a.cross(b).y.clamp(-0.5, 0.5) / (2.0 / per_metre)
            })
            .collect();
        let turn: Vec<f32> = column(&curvature, 14.0).iter().map(|c| (c / 0.004).tanh()).collect();
        let wide = column(&turn, 60.0);
        let offset: Vec<f32> = (0..n).map(|i| (4.2 * (turn[i] - 0.75 * wide[i])).clamp(-4.6, 4.6)).collect();
        let offset = column(&offset, 12.0);
        // Vlevo zatáčející auto je u levého okraje, střed silnice je tedy vpravo od něj.
        let centre: Vec<Vec3> = (0..n).map(|i| line[i] - left[i] * offset[i]).collect();
        let lookup = Lookup::new(&centre);

        let near_edge = |sign: f32| -> Vec<f32> {
            let near: Vec<f32> = (0..n)
                .map(|i| {
                    let busy = (0..12).any(|k| turn[(i + n + k * 2 - 12) % n].abs() > 0.35);
                    if busy && HALF_ROAD - sign * offset[i] < KERB_DISTANCE { 1.0 } else { 0.0 }
                })
                .collect();
            column(&near, 6.0)
        };
        let (kerb_left, kerb_right) = (near_edge(1.0), near_edge(-1.0));

        // Úniková zóna je na vnější straně a kousek za zatáčkou, kam by auto vyjelo.
        let shift = (25.0 * per_metre) as usize;
        let run_off = |sign: f32| -> Vec<f32> {
            let wanted: Vec<f32> = (0..n)
                .map(|i| {
                    let outward = (-sign * turn[(i + n - shift) % n]).max(-sign * turn[i]);
                    let width = RUN_OFF * ((outward - 0.35) / 0.4).clamp(0.0, 1.0);
                    let edge = centre[i] + left_of(&centre, i) * sign * (HALF_ROAD + KERB + width);
                    // Jinou část trati nesmí překrýt.
                    let other = lookup.nearest_other(edge, i, (90.0 * per_metre) as usize);
                    width.min((other - HALF_ROAD * 2.0 - 8.0).max(0.0))
                })
                .collect();
            column(&wanted, 14.0)
        };
        let (off_left, off_right) = (run_off(1.0), run_off(-1.0));

        let stations: Vec<Station> = (0..n)
            .map(|i| Station {
                centre: centre[i],
                left: left_of(&centre, i),
                forward: (centre[(i + 1) % n] - centre[(i + n - 1) % n]).normalize_or(Vec3::Z),
                run_off: [off_left[i], off_right[i]],
                kerb: [kerb_left[i], kerb_right[i]],
                line: offset[i],
            })
            .collect();

        let mut world = Self {
            stations,
            length_m: trace.length_m,
            land: Mesh::default(),
            objects: Mesh::default(),
            trees: Vec::new(),
            low,
            high,
            lookup,
            noise: Noise,
        };
        world.build_road();
        world.build_terrain();
        world.plant_trees();
        world.build_rails();
        world.build_gantry();
        world.build_boards(trace, track);
        Some(world)
    }

    /// Bod mezi dvěma stanicemi. `at` je číslo stanice i s částí za desetinnou čárkou.
    pub fn along(&self, at: f32) -> Station {
        let n = self.stations.len();
        let at = at.rem_euclid(n as f32);
        let (i, part) = (at as usize % n, at.fract());
        let (a, b) = (self.stations[i], self.stations[(i + 1) % n]);
        Station {
            centre: a.centre.lerp(b.centre, part),
            left: a.left.lerp(b.left, part).normalize_or(a.left),
            forward: a.forward.lerp(b.forward, part).normalize_or(a.forward),
            ..a
        }
    }

    /// Vzdálenost okraje zpevněné plochy od středu. `side` je 0 vlevo a 1 vpravo.
    fn edge(&self, i: usize, side: usize) -> f32 {
        HALF_ROAD + KERB + self.stations[i].run_off[side]
    }

    fn build_road(&mut self) {
        let n = self.stations.len();
        // Příčný řez: okraj svahu, úniková zóna, obrubník, okraj asfaltu a totéž zrcadlově.
        let columns = 13;
        for i in 0..=n {
            let s = self.stations[i % n];
            let metres = i as f32 / n as f32 * self.length_m;
            let [kl, kr] = s.kerb;
            let (el, er) = (self.edge(i % n, 0), self.edge(i % n, 1));
            // Vnější hrana obrubníku je zvednutá, ale jen tam, kde obrubník je.
            let lift = |k: f32| 0.07 * k;
            let profile: [(f32, f32, f32, f32); 13] = [
                (el + 1.6, -0.55, surface::GRASS, 0.0),
                (el + 0.02, -0.01, surface::GRASS, 0.0),
                (el, 0.0, surface::RUN_OFF, 0.0),
                (HALF_ROAD + KERB, 0.0, surface::RUN_OFF, kl),
                (HALF_ROAD + KERB - 0.05, lift(kl), surface::ROAD, kl),
                (HALF_ROAD, 0.0, surface::ROAD, kl),
                (0.0, 0.0, surface::ROAD, 0.0),
                (-HALF_ROAD, 0.0, surface::ROAD, kr),
                (-HALF_ROAD - KERB + 0.05, lift(kr), surface::ROAD, kr),
                (-HALF_ROAD - KERB, 0.0, surface::RUN_OFF, kr),
                (-er, 0.0, surface::RUN_OFF, 0.0),
                (-er - 0.02, -0.01, surface::GRASS, 0.0),
                (-er - 1.6, -0.55, surface::GRASS, 0.0),
            ];
            let normal = s.left.cross(s.forward).normalize_or(Vec3::Y);
            let normal = if normal.y < 0.0 { -normal } else { normal };
            for (across, up, surface, kerb) in profile {
                let run_off = if across > 0.0 { s.run_off[0] } else { s.run_off[1] };
                // Bez únikové zóny je tam tráva.
                let surface = if surface == surface::RUN_OFF && run_off < 1.0 { surface::GRASS } else { surface };
                self.land.vertices.push(WorldVertex {
                    position: (s.centre + s.left * across + Vec3::Y * up).into(),
                    normal: normal.into(),
                    road: [across, metres, s.line, kerb],
                    surface,
                    beside: s.run_off,
                });
            }
        }
        for i in 0..n as u32 {
            for c in 0..columns - 1 {
                let (a, b) = (i * columns + c, (i + 1) * columns + c);
                self.land.indices.extend([a, a + 1, b, a + 1, b + 1, b]);
            }
        }
    }

    /// Výška země mimo silnici.
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        let place = vec2(x, z);
        let far = self.lookup.rough_height(place);
        let Some(near) = self.lookup.near(place) else {
            return far + self.hills(place, 1.0);
        };
        let s = &self.stations[near.index];
        let across = (vec3(x, 0.0, z) - s.centre).dot(s.left);
        let edge = self.edge(near.index, usize::from(across < 0.0));
        // Pod silnicí je země níž, aby skrz ni neprosvítala.
        let past = near.distance - edge;
        let step = 0.45 * (1.0 - smoothstep(0.6, 5.0, past));
        let blend = smoothstep(18.0, 62.0, near.distance);
        near.height - step + (far - near.height) * blend + self.hills(place, blend)
    }

    fn hills(&self, place: Vec2, strength: f32) -> f32 {
        let outside = vec2(
            (self.low.x - place.x).max(place.x - self.high.x).max(0.0),
            (self.low.z - place.y).max(place.y - self.high.z).max(0.0),
        );
        let rise = smoothstep(60.0, MARGIN, outside.length()) * 46.0;
        strength * (self.noise.fractal(place / 240.0) * 16.0 - 5.0 + rise)
    }

    /// 0 uvnitř krajiny, 1 na jejím okraji.
    fn fade(&self, place: Vec2) -> f32 {
        let past =
            vec2((self.low.x - place.x).max(place.x - self.high.x), (self.low.z - place.y).max(place.y - self.high.z));
        smoothstep(MARGIN * 0.35, MARGIN * 0.95, past.max_element())
    }

    fn build_terrain(&mut self) {
        let start = vec2(self.low.x - MARGIN, self.low.z - MARGIN);
        let coarse = FINE_CELL * COARSE as f32;
        let cells_x = ((self.high.x - self.low.x + 2.0 * MARGIN) / coarse).ceil() as i32;
        let cells_z = ((self.high.z - self.low.z + 2.0 * MARGIN) / coarse).ceil() as i32;
        let mut known: HashMap<(i32, i32), u32> = HashMap::new();
        let mut mesh = std::mem::take(&mut self.land);
        let mut vertex = |mesh: &mut Mesh, i: i32, j: i32| {
            *known.entry((i, j)).or_insert_with(|| {
                let (x, z) = (start.x + i as f32 * FINE_CELL, start.y + j as f32 * FINE_CELL);
                let h = |dx: f32, dz: f32| self.ground(x + dx, z + dz);
                let e = 3.0;
                let normal = vec3(h(-e, 0.0) - h(e, 0.0), 2.0 * e, h(0.0, -e) - h(0.0, e)).normalize();
                mesh.vertices.push(WorldVertex {
                    position: [x, h(0.0, 0.0), z],
                    normal: normal.into(),
                    // Kraj krajiny se rozplyne do oparu. Silnice má na tomhle místě metry, ty záporné nejsou.
                    road: [0.0, -self.fade(vec2(x, z)), 0.0, 0.0],
                    surface: surface::GRASS,
                    beside: [0.0; 2],
                });
                mesh.vertices.len() as u32 - 1
            })
        };
        let fine: Vec<bool> = (0..cells_x * cells_z)
            .map(|k| {
                let middle = start + (vec2((k % cells_x) as f32, (k / cells_x) as f32) + 0.5) * coarse;
                self.lookup.near(middle).is_some_and(|near| near.distance < FINE_REACH)
            })
            .collect();
        let is_fine =
            |i: i32, j: i32| (0..cells_x).contains(&i) && (0..cells_z).contains(&j) && fine[(i + j * cells_x) as usize];
        for i in 0..cells_x {
            for j in 0..cells_z {
                let (a, b) = (i * COARSE, j * COARSE);
                if is_fine(i, j) {
                    for u in a..a + COARSE {
                        for v in b..b + COARSE {
                            let corner = [(u, v), (u, v + 1), (u + 1, v + 1), (u + 1, v)];
                            let q = corner.map(|(u, v)| vertex(&mut mesh, u, v));
                            mesh.indices.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
                        }
                    }
                    continue;
                }
                // Hrubé pole vedle jemného dostane na společné hraně stejné body, jinak by tam byly škvíry.
                let mut ring = Vec::new();
                let sides = [
                    ((a, b), (0, 1), is_fine(i - 1, j)),
                    ((a, b + COARSE), (1, 0), is_fine(i, j + 1)),
                    ((a + COARSE, b + COARSE), (0, -1), is_fine(i + 1, j)),
                    ((a + COARSE, b), (-1, 0), is_fine(i, j - 1)),
                ];
                for ((u, v), (du, dv), fine) in sides {
                    for k in (0..COARSE).step_by(if fine { 1 } else { COARSE as usize }) {
                        ring.push(vertex(&mut mesh, u + du * k, v + dv * k));
                    }
                }
                if ring.len() == 4 {
                    mesh.indices.extend([ring[0], ring[1], ring[2], ring[0], ring[2], ring[3]]);
                    continue;
                }
                let middle = vertex(&mut mesh, a + COARSE / 2, b + COARSE / 2);
                for k in 0..ring.len() {
                    mesh.indices.extend([middle, ring[k], ring[(k + 1) % ring.len()]]);
                }
            }
        }
        self.land = mesh;
    }

    fn plant_trees(&mut self) {
        let step = 10.5;
        let start = vec2(self.low.x - 560.0, self.low.z - 560.0);
        let columns = ((self.high.x - self.low.x + 1120.0) / step) as i32;
        let rows = ((self.high.z - self.low.z + 1120.0) / step) as i32;
        let mut trees = Vec::new();
        for i in 0..columns {
            for j in 0..rows {
                let random = |k: i32| self.noise.at(i * 7 + k * 131, j * 13 - k * 57);
                let place = start + vec2(i as f32 + random(1), j as f32 + random(2)) * step;
                let near = self.lookup.near(place);
                let distance = near.as_ref().map_or(200.0, |n| n.distance);
                let edge = near.map_or(0.0, |n| self.edge(n.index, 0).max(self.edge(n.index, 1)));
                if distance < edge + 15.0 + random(3) * 6.0 {
                    continue;
                }
                // Les má paseky, u trati je hustší, aby tvořil stěnu.
                let forest = self.noise.fractal(place / 130.0 + 40.0);
                let wall = 0.16 * (1.0 - smoothstep(40.0, 130.0, distance));
                // Dál od trati stačí řidší les, z auta ho není vidět.
                let thin = 0.10 * smoothstep(60.0, 180.0, distance);
                if forest + wall < 0.43 + thin + random(4) * 0.12 {
                    continue;
                }
                let kind = if self.noise.fractal(place / 90.0 - 17.0) + random(5) * 0.35 > 0.72 { 1.0 } else { 0.0 };
                let height = if kind == 0.0 { 13.0 + random(6) * 11.0 } else { 10.0 + random(6) * 6.0 };
                trees.push((
                    distance + random(9),
                    Tree {
                        position: [place.x, self.ground(place.x, place.y) - 0.3, place.y],
                        height,
                        turn: random(7) * TAU,
                        tint: random(8),
                        kind,
                    },
                ));
            }
        }
        // Když je les moc velký, zůstanou stromy blíž k trati.
        trees.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.trees = trees.into_iter().take(MAX_TREES).map(|(_, tree)| tree).collect();
    }

    /// Svodidla po obou stranách. V místech, kde by přešla přes jinou část trati, chybí.
    fn build_rails(&mut self) {
        let n = self.stations.len();
        let window = (90.0 / self.length_m * n as f32) as usize;
        for side in 0..2 {
            let sign = if side == 0 { 1.0 } else { -1.0 };
            let place = |i: usize| {
                let s = &self.stations[i % n];
                let across = self.edge(i % n, side) + 4.5;
                let point = s.centre + s.left * sign * across;
                let own = self.lookup.near(vec2(point.x, point.z)).map_or(0.0, |near| near.distance);
                let free = own > across - 1.5 && self.lookup.nearest_other(point, i % n, window) > HALF_ROAD + 6.0;
                free.then(|| vec3(point.x, self.ground(point.x, point.z), point.z))
            };
            let points: Vec<Option<Vec3>> = (0..n).map(place).collect();
            for i in 0..n {
                let (Some(a), Some(b)) = (points[i], points[(i + 1) % n]) else { continue };
                if a.distance(b) < 0.4 {
                    continue;
                }
                let inward = self.stations[i].left * -sign;
                let metres = i as f32 / n as f32 * self.length_m;
                let next = metres + a.distance(b);
                let vertex = |p: Vec3, up: f32, along: f32| WorldVertex {
                    position: (p + Vec3::Y * up).into(),
                    normal: inward.into(),
                    road: [up, along, 0.0, 0.0],
                    surface: surface::RAIL,
                    beside: [0.0; 2],
                };
                self.objects.quad([
                    vertex(a, 0.32, metres),
                    vertex(b, 0.32, next),
                    vertex(b, 1.02, next),
                    vertex(a, 1.02, metres),
                ]);
                if i.is_multiple_of(2) {
                    let along = (b - a).normalize_or(Vec3::Z);
                    let post = (vec3(-0.06, -0.4, -0.06), vec3(0.06, 1.0, 0.06));
                    self.objects.cuboid(a - inward * 0.1, inward, along, post.0, post.1, surface::POST);
                }
            }
        }
    }

    fn build_gantry(&mut self) {
        let s = self.stations[0];
        let right = -s.left;
        let forward = vec3(s.forward.x, 0.0, s.forward.z).normalize_or(Vec3::Z);
        let reach = HALF_ROAD + 3.6;
        for side in [-1.0, 1.0] {
            let foot = s.centre + right * side * reach;
            self.objects.cuboid(foot, right, forward, vec3(-0.25, -1.5, -0.25), vec3(0.25, 7.4, 0.25), surface::POST);
        }
        let (low, high) = (vec3(-reach - 0.25, 5.9, -0.3), vec3(reach + 0.25, 7.4, 0.3));
        self.objects.cuboid(s.centre, right, forward, low, high, surface::GANTRY);
    }

    /// Cedule se třemi, dvěma a jedním pruhem stojí 150, 100 a 50 metrů před brzděním nejrychlejšího kola.
    fn build_boards(&mut self, trace: &Trace, track: &str) {
        let n = self.stations.len();
        let per_metre = n as f32 / self.length_m;
        for corner in find_corners(trace, track) {
            let facts = corner_facts(trace, &corner);
            let Some(braking) = facts.braking else { continue };
            if trace.speed[braking.min(n)] - trace.speed[facts.slowest] < 60.0 {
                continue;
            }
            for bars in 1..=3 {
                let i = (braking as f32 - bars as f32 * 50.0 * per_metre).rem_euclid(n as f32) as usize % n;
                let s = self.stations[i];
                // Na vnější straně zatáčky.
                let a = self.stations[facts.slowest % n];
                let b = self.stations[(facts.slowest + 6) % n];
                let sign = if a.left.cross(b.left).y > 0.0 { -1.0 } else { 1.0 };
                let foot = s.centre + s.left * sign * (self.edge(i, usize::from(sign < 0.0)) + 2.0);
                let foot = vec3(foot.x, self.ground(foot.x, foot.z), foot.z);
                let forward = vec3(s.forward.x, 0.0, s.forward.z).normalize_or(Vec3::Z);
                for x in [-0.45, 0.45] {
                    let (low, high) = (vec3(x - 0.04, -0.5, 0.05), vec3(x + 0.04, 0.8, 0.12));
                    self.objects.cuboid(foot, -s.left, forward, low, high, surface::POST);
                }
                let first = self.objects.vertices.len();
                let (low, high) = (vec3(-0.6, 0.7, -0.04), vec3(0.6, 2.3, 0.04));
                self.objects.cuboid(foot, -s.left, forward, low, high, surface::BOARD);
                for v in &mut self.objects.vertices[first..] {
                    v.road[2] = bars as f32;
                }
            }
        }
    }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Near {
    index: usize,
    distance: f32,
    height: f32,
}

/// Rychlé hledání nejbližšího místa trati.
struct Lookup {
    cells: HashMap<(i32, i32), Vec<u32>>,
    points: Vec<Vec3>,
}

const LOOKUP_CELL: f32 = 40.0;
/// Dál než tohle už `near` nic nevrací.
const NEAR_REACH: f32 = 78.0;

impl Lookup {
    fn new(points: &[Vec3]) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, p) in points.iter().enumerate() {
            cells.entry(Self::cell(vec2(p.x, p.z))).or_default().push(i as u32);
        }
        Self { cells, points: points.to_vec() }
    }

    fn cell(place: Vec2) -> (i32, i32) {
        ((place.x / LOOKUP_CELL).floor() as i32, (place.y / LOOKUP_CELL).floor() as i32)
    }

    fn around(&self, place: Vec2) -> impl Iterator<Item = (usize, f32)> {
        let (cx, cz) = Self::cell(place);
        (cx - 2..=cx + 2)
            .flat_map(move |x| (cz - 2..=cz + 2).map(move |z| (x, z)))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .map(move |&i| (i as usize, place.distance(vec2(self.points[i as usize].x, self.points[i as usize].z))))
    }

    /// Nejbližší místo a výška trati kolem něj, průměrovaná tak, aby mezi dvěma částmi trati nevznikl schod.
    fn near(&self, place: Vec2) -> Option<Near> {
        let (index, distance) = self.around(place).min_by(|a, b| a.1.total_cmp(&b.1))?;
        if distance > NEAR_REACH {
            return None;
        }
        let (mut sum, mut total) = (0.0, 0.0);
        for (i, d) in self.around(place) {
            let weight = (-(d - distance) / 3.0).exp();
            sum += weight * self.points[i].y;
            total += weight;
        }
        Some(Near { index, distance, height: sum / total })
    }

    /// Vzdálenost k nejbližší jiné části trati, než je okolí bodu `index`.
    fn nearest_other(&self, place: Vec3, index: usize, window: usize) -> f32 {
        let n = self.points.len();
        self.around(vec2(place.x, place.z))
            .filter(|(i, _)| {
                let gap = i.abs_diff(index);
                gap.min(n - gap) > window
            })
            .map(|(_, d)| d)
            .fold(NEAR_REACH, f32::min)
    }

    /// Hladká výška krajiny z celé trati.
    fn rough_height(&self, place: Vec2) -> f32 {
        let (mut sum, mut total) = (0.0, 0.0);
        for p in self.points.iter().step_by(16) {
            let d2 = place.distance_squared(vec2(p.x, p.z)) + 900.0;
            let weight = 1.0 / (d2 * d2.sqrt());
            sum += weight * p.y;
            total += weight;
        }
        sum / total
    }
}

/// Náhoda, která pro stejné místo vyjde vždy stejně.
struct Noise;

impl Noise {
    /// Číslo od 0 do 1.
    fn at(&self, x: i32, y: i32) -> f32 {
        let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
        ((h ^ (h >> 15)) & 0xFF_FFFF) as f32 / 0xFF_FFFF as f32
    }

    fn value(&self, p: Vec2) -> f32 {
        let (cell, part) = (p.floor(), p - p.floor());
        let t = part * part * (3.0 - 2.0 * part);
        let (x, y) = (cell.x as i32, cell.y as i32);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let bottom = mix(self.at(x, y), self.at(x + 1, y), t.x);
        let top = mix(self.at(x, y + 1), self.at(x + 1, y + 1), t.x);
        mix(bottom, top, t.y)
    }

    fn fractal(&self, p: Vec2) -> f32 {
        self.value(p) * 0.55 + self.value(p * 2.1 + 9.0) * 0.28 + self.value(p * 4.3 - 5.0) * 0.17
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::demo_traces;

    #[test]
    fn cars_drive_on_the_road_and_the_ground_stays_under_it() {
        let traces = demo_traces();
        let world = World::new(&traces[0], "Spa").unwrap();
        for trace in &traces {
            for i in 0..SEGMENTS {
                let s = &world.stations[i];
                let car = to_scene(trace.x[i], s.centre.y, trace.z[i]);
                let across = (car - s.centre).dot(s.left);
                assert!(across.abs() < HALF_ROAD + 1.0, "auto {across} m od středu v bodě {i}");
                assert!((car - s.centre).length() < HALF_ROAD + 4.0);
            }
        }
        for s in &world.stations {
            for across in [-6.0, 0.0, 6.0] {
                let p = s.centre + s.left * across;
                assert!(world.ground(p.x, p.z) < p.y - 0.1);
            }
        }
        for tree in &world.trees {
            let near = world.lookup.near(vec2(tree.position[0], tree.position[2]));
            assert!(near.is_none_or(|n| n.distance > HALF_ROAD + 10.0));
        }
        let count = world.land.vertices.len() as u32;
        assert!(world.land.indices.iter().all(|i| *i < count));
        println!(
            "krajina {} trojúhelníků, předměty {}, stromů {}",
            world.land.indices.len() / 3,
            world.objects.indices.len() / 3,
            world.trees.len()
        );
    }

    #[test]
    fn lap_without_position_has_no_world() {
        let mut trace = demo_traces().remove(0);
        trace.x.fill(0.0);
        trace.z.fill(0.0);
        assert!(World::new(&trace, "Spa").is_none());
    }
}
