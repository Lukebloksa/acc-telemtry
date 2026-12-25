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
/// Od středu svodidla: zpevněná plocha a kus trávy.
const RAIL_GAP: f32 = 4.5;
const STAND_ROWS: usize = 11;
const STAND_ROW: f32 = 0.85;
const STAND_DEPTH: f32 = STAND_ROWS as f32 * STAND_ROW + 1.5;
/// Průřez jednoho pásu svodidla: výška a jak moc vystupuje k trati.
const RAIL: [(f32, f32); 7] =
    [(0.0, 0.0), (0.05, 0.075), (0.11, 0.085), (0.155, 0.015), (0.20, 0.085), (0.26, 0.075), (0.31, 0.0)];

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
    pub const TYRES: f32 = 7.0;
    pub const FENCE: f32 = 8.0;
    pub const CROWD: f32 = 9.0;
    pub const PLATE: f32 = 10.0;
    pub const BANNER: f32 = 11.0;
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

/// Tribuna podél trati. `reach` je vzdálenost přední hrany od středu silnice.
struct Stand {
    stations: Vec<usize>,
    sign: f32,
    reach: f32,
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
        let stands = world.place_stands(trace, track);
        world.plant_trees(&stands);
        world.build_rails();
        world.build_barriers();
        for stand in &stands {
            world.build_stand(stand);
        }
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

    fn plant_trees(&mut self, stands: &[Stand]) {
        let step = 10.5;
        let start = vec2(self.low.x - 560.0, self.low.z - 560.0);
        let columns = ((self.high.x - self.low.x + 1120.0) / step) as i32;
        let rows = ((self.high.z - self.low.z + 1120.0) / step) as i32;
        let mut trees = Vec::new();
        let built: Vec<Vec2> = stands
            .iter()
            .flat_map(|stand| stand.stations.iter().map(|&i| (i, stand.sign * (stand.reach + STAND_DEPTH / 2.0))))
            .map(|(i, across)| self.stations[i].centre + self.stations[i].left * across)
            .map(|p| vec2(p.x, p.z))
            .collect();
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
                if distance < 60.0 && built.iter().any(|p| p.distance(place) < 15.0) {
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

    /// Kde stojí svodidlo. V místech, kde by přešlo přes jinou část trati, chybí.
    fn rail_points(&self, side: usize) -> Vec<Option<Vec3>> {
        let n = self.stations.len();
        let window = (90.0 / self.length_m * n as f32) as usize;
        let sign = if side == 0 { 1.0 } else { -1.0 };
        let mut points: Vec<Option<Vec3>> = (0..n)
            .map(|i| {
                let s = &self.stations[i];
                let across = self.edge(i, side) + RAIL_GAP;
                let point = s.centre + s.left * sign * across;
                let own = self.lookup.near(vec2(point.x, point.z)).map_or(0.0, |near| near.distance);
                let free = own > across - 1.5 && self.lookup.nearest_other(point, i, window) > HALF_ROAD + 6.0;
                free.then(|| vec3(point.x, self.ground(point.x, point.z), point.z))
            })
            .collect();
        // Uvnitř těsné zatáčky by se svodidlo smrsklo do uzlu a kousek o pár metrech nic nechrání.
        let step = self.length_m / n as f32;
        let squeezed: Vec<bool> = (0..n)
            .map(|i| match (points[i], points[(i + 1) % n]) {
                (Some(a), Some(b)) => a.distance(b) < 0.5 * step,
                _ => true,
            })
            .collect();
        let least = (30.0 / step) as usize;
        for i in 0..n {
            let run = |forward: bool| {
                (0..least).take_while(|k| !squeezed[if forward { i + k } else { i + n - 1 - k } % n]).count()
            };
            if run(true) + run(false) < least {
                points[i] = None;
            }
        }
        points
    }

    /// Dva pásy vlnitého plechu na sloupcích, za nimi v rychlých místech a u zatáček plot.
    fn build_rails(&mut self) {
        let n = self.stations.len();
        for side in 0..2 {
            let sign = if side == 0 { 1.0 } else { -1.0 };
            let points = self.rail_points(side);
            for i in 0..n {
                let next_i = (i + 1) % n;
                let (Some(a), Some(b)) = (points[i], points[next_i]) else { continue };
                if a.distance(b) < 0.4 {
                    continue;
                }
                let inward = [self.stations[i].left * -sign, self.stations[next_i].left * -sign];
                let metres = i as f32 / n as f32 * self.length_m;
                let along = [metres, metres + a.distance(b)];
                for base in [0.34, 0.72] {
                    let first = self.objects.vertices.len() as u32;
                    for (k, &(up, out)) in RAIL.iter().enumerate() {
                        let (low, high) = (RAIL[k.saturating_sub(1)], RAIL[(k + 1).min(RAIL.len() - 1)]);
                        for (end, foot) in [a, b].into_iter().enumerate() {
                            let normal = inward[end] * (high.0 - low.0) - Vec3::Y * (high.1 - low.1);
                            self.objects.vertices.push(WorldVertex {
                                position: (foot + inward[end] * out + Vec3::Y * (base + up)).into(),
                                normal: normal.normalize_or(inward[end]).into(),
                                road: [up, along[end], 0.0, 0.0],
                                surface: surface::RAIL,
                                beside: [0.0; 2],
                            });
                        }
                    }
                    for k in 0..RAIL.len() as u32 - 1 {
                        let q = first + k * 2;
                        self.objects.indices.extend([q, q + 1, q + 3, q, q + 3, q + 2]);
                    }
                }
                let forward = (b - a).normalize_or(Vec3::Z);
                if i.is_multiple_of(2) {
                    let post = (vec3(-0.05, -0.4, -0.06), vec3(0.05, 1.06, 0.06));
                    self.objects.cuboid(a - inward[0] * 0.09, inward[0], forward, post.0, post.1, surface::POST);
                }
                let fenced = |i: usize| self.stations[i].run_off[side] > 3.0 || along[0] < 260.0;
                if !fenced(i) {
                    continue;
                }
                let foot = [a - inward[0] * 0.55, b - inward[1] * 0.55];
                let vertex = |end: usize, up: f32| WorldVertex {
                    position: (foot[end] + Vec3::Y * up).into(),
                    normal: inward[end].into(),
                    road: [up, along[end], 0.0, 0.0],
                    surface: surface::FENCE,
                    beside: [0.0; 2],
                };
                self.objects.quad([vertex(0, 0.1), vertex(1, 0.1), vertex(1, 3.5), vertex(0, 3.5)]);
                if i.is_multiple_of(2) {
                    let post = (vec3(-0.04, -0.4, -0.04), vec3(0.04, 3.6, 0.04));
                    self.objects.cuboid(foot[0] - inward[0] * 0.05, inward[0], forward, post.0, post.1, surface::POST);
                }
            }
        }
    }

    /// Hradba z pneumatik před svodidlem na konci únikových zón.
    fn build_barriers(&mut self) {
        const WIDE: f32 = 0.62;
        const SIDES: u32 = 7;
        let n = self.stations.len();
        for side in 0..2 {
            let sign = if side == 0 { 1.0 } else { -1.0 };
            let points = self.rail_points(side);
            let mut column = 0;
            for i in 0..n {
                let (Some(a), Some(b)) = (points[i], points[(i + 1) % n]) else { continue };
                if self.stations[i].run_off[side] < 9.0 || a.distance(b) < 0.4 {
                    continue;
                }
                let inward = self.stations[i].left * -sign;
                let count = (a.distance(b) / WIDE).round().max(1.0) as u32;
                for k in 0..count {
                    let foot = a.lerp(b, (k as f32 + 0.5) / count as f32) + inward * 0.62;
                    let first = self.objects.vertices.len() as u32;
                    for s in 0..=SIDES {
                        let (sin, cos) = (s as f32 / SIDES as f32 * TAU).sin_cos();
                        let out = vec3(cos, 0.0, sin);
                        for (up, radius) in [(-0.2, 0.33), (1.16, 0.33), (1.22, 0.24), (1.15, 0.0)] {
                            self.objects.vertices.push(WorldVertex {
                                position: (foot + out * radius + Vec3::Y * up).into(),
                                normal: if radius > 0.3 { out } else { (out + Vec3::Y * 2.0).normalize() }.into(),
                                road: [up, (column / 5) as f32, 0.0, 0.0],
                                surface: surface::TYRES,
                                beside: [0.0; 2],
                            });
                        }
                    }
                    for s in 0..SIDES {
                        for level in 0..3 {
                            let q = first + s * 4 + level;
                            self.objects.indices.extend([q, q + 1, q + 5, q, q + 5, q + 4]);
                        }
                    }
                    column += 1;
                }
            }
        }
    }

    /// Tribuny: u startu a u nejpomalejších zatáček, pokud je tam místo.
    fn place_stands(&self, trace: &Trace, track: &str) -> Vec<Stand> {
        let n = self.stations.len();
        let per_metre = n as f32 / self.length_m;
        let mut corners: Vec<(usize, f32)> = find_corners(trace, track)
            .iter()
            .map(|corner| corner_facts(trace, corner).slowest)
            .map(|slowest| (slowest, trace.speed[slowest.min(n)]))
            .collect();
        corners.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut wanted: Vec<(f32, f32)> = vec![(60.0, 110.0)];
        wanted.extend(corners.iter().take(4).map(|(slowest, _)| (*slowest as f32 / per_metre - 45.0, 64.0)));

        let mut stands: Vec<Stand> = Vec::new();
        for (middle, length) in wanted {
            let count = (length * per_metre) as i32;
            let stations: Vec<usize> = (-count / 2..=count / 2)
                .map(|k| ((middle * per_metre) as i32 + k).rem_euclid(n as i32) as usize)
                .collect();
            let best = [1.0, -1.0].into_iter().find_map(|sign| {
                let side = usize::from(sign < 0.0);
                let reach = stations.iter().map(|&i| self.edge(i, side)).fold(0.0, f32::max) + RAIL_GAP + 5.0;
                let window = (150.0 * per_metre) as usize;
                let free = stations.iter().all(|&i| {
                    let s = &self.stations[i];
                    [0.0, STAND_DEPTH].iter().all(|deep| {
                        let place = s.centre + s.left * sign * (reach + deep);
                        self.lookup.nearest_other(place, i, window) > 30.0
                            && self.lookup.near(vec2(place.x, place.z)).is_none_or(|near| near.distance > reach - 2.0)
                    })
                });
                free.then_some((sign, reach))
            });
            let taken = |i: usize| stands.iter().any(|s: &Stand| s.stations.contains(&i));
            if let Some((sign, reach)) = best
                && !stations.iter().any(|&i| taken(i))
            {
                stands.push(Stand { stations, sign, reach });
            }
        }
        stands
    }

    /// Stupně s diváky, zadní stěna a střecha na sloupech.
    fn build_stand(&mut self, stand: &Stand) {
        let front = |world: &Self, i: usize| {
            let s = &world.stations[i];
            s.centre + s.left * stand.sign * stand.reach
        };
        let height = STAND_ROWS as f32 * 0.42 + 1.4;
        for (k, pair) in stand.stations.windows(2).enumerate() {
            let (a, b) = (front(self, pair[0]), front(self, pair[1]));
            let away = self.stations[pair[0]].left * stand.sign;
            let base = a.y.max(b.y) - 0.3;
            let origin = vec3(a.x, base, a.z);
            let forward = vec3(b.x - a.x, 0.0, b.z - a.z);
            let length = forward.length();
            let forward = forward.normalize_or(Vec3::Z);
            // Stěna `cuboid`, na kterou se kouká z trati, má být ta první, proto je hloubka v ose „dopředu“.
            let along = k as f32 * length;
            for row in 0..STAND_ROWS {
                let deep = row as f32 * STAND_ROW;
                let top = 1.4 + row as f32 * 0.42;
                let low = vec3(0.0, if row == 0 { -4.0 } else { top - 0.5 }, deep);
                let high = vec3(length + 0.02, top, deep + STAND_ROW + 0.1);
                self.objects.cuboid(origin, forward, away, low, high, surface::PLATE);
                // Lidé sedí na stupni, jsou to obrázky na svislé ploše.
                let seat = |x: f32, up: f32| WorldVertex {
                    position: (origin + forward * x + away * (deep + 0.45) + Vec3::Y * (top + up)).into(),
                    normal: (Vec3::Y * 0.5 - away).normalize().into(),
                    road: [along + x, up, row as f32 + stand.reach, 0.0],
                    surface: surface::CROWD,
                    beside: [0.0; 2],
                };
                self.objects.quad([seat(0.0, 0.0), seat(length, 0.0), seat(length, 0.95), seat(0.0, 0.95)]);
            }
            let back = STAND_ROWS as f32 * STAND_ROW;
            let (low, high) = (vec3(0.0, -4.0, back), vec3(length + 0.02, height + 3.0, back + 0.25));
            self.objects.cuboid(origin, forward, away, low, high, surface::PLATE);
            let (low, high) = (vec3(0.0, height + 3.0, 0.6), vec3(length + 0.02, height + 3.22, back + 0.6));
            self.objects.cuboid(origin, forward, away, low, high, surface::POST);
            let first = self.objects.vertices.len();
            let (low, high) = (vec3(0.0, height + 2.75, 0.45), vec3(length + 0.02, height + 3.5, 0.6));
            self.objects.cuboid(origin, forward, away, low, high, surface::BANNER);
            for v in &mut self.objects.vertices[first..] {
                v.road[0] += along;
            }
            if k.is_multiple_of(4) {
                let post = (vec3(-0.09, 1.0, 3.2), vec3(0.09, height + 3.0, 3.38));
                self.objects.cuboid(origin, forward, away, post.0, post.1, surface::POST);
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
