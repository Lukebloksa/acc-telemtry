//! Model auta ze souboru a stromy spočítané v programu.

use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use glam::{Vec3, vec3};

/// Vytváří ho `tools/car/build_car.py`, osy jsou x dopředu, y doleva, z nahoru.
const CAR: &[u8] = include_bytes!("../../assets/car.bin");

pub const WHEELBASE: f32 = 2.65;
/// Od zadní nápravy, kde má model počátek, do středu auta.
pub const REAR_TO_MIDDLE: f32 = 1.3;
/// Poloha kola v modelu a jeho poloměr: levé přední, pravé přední, levé zadní, pravé zadní.
pub const WHEELS: [(Vec3, f32); 4] = [
    (vec3(WHEELBASE, 0.845, 0.345), 0.345),
    (vec3(WHEELBASE, -0.845, 0.345), 0.345),
    (vec3(0.0, 0.835, 0.355), 0.355),
    (vec3(0.0, -0.835, 0.355), 0.355),
];

/// Jeden díl: vrcholy po 16 bajtech (poloha po 1/8000 m, zastínění, normála, materiál) a indexy.
pub struct Part {
    pub vertices: &'static [u8],
    pub indices: Vec<u32>,
}

pub const CAR_VERTEX_BYTES: usize = 16;

/// Karoserie, přední kolo, zadní kolo a průhledná skla.
pub fn car() -> [Part; 4] {
    let mut rest = CAR.strip_prefix(b"CAR2").expect("model auta je součástí programu");
    assert_eq!(take_u32(&mut rest), 4);
    std::array::from_fn(|_| {
        let (vertices, indices);
        let counts = (take_u32(&mut rest), take_u32(&mut rest));
        (vertices, rest) = rest.split_at(counts.0 as usize * CAR_VERTEX_BYTES);
        (indices, rest) = rest.split_at(counts.1 as usize * 4);
        Part { vertices, indices: indices.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect() }
    })
}

fn take_u32(rest: &mut &'static [u8]) -> u32 {
    let (head, tail) = rest.split_at(4);
    *rest = tail;
    u32::from_le_bytes([head[0], head[1], head[2], head[3]])
}

/// Větev a trs listí i se zmenšeninami, vytváří je `tools/trees/build_foliage.py`.
pub const FOLIAGE: &[u8] = include_bytes!("../../assets/foliage.bin");
pub const FOLIAGE_SIZE: u32 = 256;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct TreeVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Zastínění uvnitř koruny, 1 je na světle.
    pub light: f32,
    /// Čísla z modulu [`part`], zná je i shader.
    pub part: f32,
    /// Místo v obrázku větve nebo listí.
    pub picture: [f32; 2],
}

mod part {
    pub const CROWN: f32 = 0.0;
    pub const TRUNK: f32 = 1.0;
    pub const BRANCH: f32 = 2.0;
    pub const LEAVES: f32 = 3.0;
}

#[derive(Default)]
pub struct TreeMesh {
    pub vertices: Vec<TreeVertex>,
    pub indices: Vec<u32>,
}

/// Strom vysoký jeden metr. Jehličnan a listnáč, nejdřív zblízka, pak ze střední dálky a nakonec z velké.
pub fn trees() -> [TreeMesh; 6] {
    [fir(20, 8), broadleaf(110, 0.125), fir(11, 6), broadleaf(38, 0.19), far_fir(), far_broadleaf()]
}

/// Opakovatelná náhoda od 0 do 1.
fn random(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    ((x ^ (x >> 16)) >> 8) as f32 / (1u32 << 24) as f32
}

impl TreeMesh {
    fn trunk(&mut self, radius: f32, top: f32) {
        self.pole(Vec3::ZERO, Vec3::Y * top, radius, radius * 0.45);
    }

    fn pole(&mut self, from: Vec3, to: Vec3, low: f32, high: f32) {
        const SIDES: u32 = 7;
        let first = self.vertices.len() as u32;
        let (u, v) = (to - from).normalize_or(Vec3::Y).any_orthonormal_pair();
        for i in 0..SIDES {
            let (sin, cos) = (i as f32 / SIDES as f32 * TAU).sin_cos();
            let out = u * cos + v * sin;
            for (at, radius) in [(from, low), (to, high)] {
                let position = (at + out * radius).into();
                self.vertices.push(TreeVertex {
                    position,
                    normal: out.into(),
                    light: 0.7,
                    part: part::TRUNK,
                    ..Default::default()
                });
            }
        }
        for i in 0..SIDES {
            let (a, b) = (first + i * 2, first + (i + 1) % SIDES * 2);
            self.indices.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
    }
}

impl TreeMesh {
    /// Kužel, který se tváří jako hloubka koruny.
    fn cone(&mut self, bottom: f32, top: f32, radius: f32, low_light: f32, high_light: f32) {
        const AROUND: u32 = 7;
        let first = self.vertices.len() as u32;
        let vertex = |position: Vec3, normal: Vec3, light| TreeVertex {
            position: position.into(),
            normal: normal.into(),
            light,
            part: part::CROWN,
            ..Default::default()
        };
        self.vertices.push(vertex(Vec3::Y * top, Vec3::Y, high_light));
        for i in 0..AROUND {
            let (sin, cos) = (i as f32 / AROUND as f32 * TAU).sin_cos();
            let out = vec3(cos, 0.0, sin);
            let reach = radius * (0.85 + 0.35 * random(i + (top * 100.0) as u32));
            let normal = (out + Vec3::Y * 0.7).normalize();
            self.vertices.push(vertex(out * reach + Vec3::Y * bottom, normal, low_light));
        }
        for i in 0..AROUND {
            self.indices.extend([first, first + 1 + (i + 1) % AROUND, first + 1 + i]);
        }
    }
}

/// Jehličnan z přeslenů svěšených větví. Každá větev je obrázek ohnutý podél středu do stříšky.
fn fir(tiers: u32, most: u32) -> TreeMesh {
    let mut mesh = TreeMesh::default();
    mesh.trunk(0.014, 0.90);
    mesh.cone(0.12, 0.93, 0.085, 0.16, 0.30);
    // Špička: dvě zkřížené větve rostoucí nahoru.
    for i in 0..2 {
        let first = mesh.vertices.len() as u32;
        let side = if i == 0 { Vec3::X } else { Vec3::Z };
        for (t, across) in [(0.0, -1.0), (0.0, 1.0), (1.0, 1.0), (1.0, -1.0)] {
            let position = Vec3::Y * (0.84 + 0.17 * t) + side * across * 0.042;
            mesh.vertices.push(TreeVertex {
                position: position.into(),
                normal: (side * across + Vec3::Y).normalize().into(),
                light: 0.95,
                part: part::BRANCH,
                picture: [t, 0.5 + across * 0.42],
            });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    for tier in 0..tiers {
        // Nahoře jsou přesleny blíž u sebe.
        let up = 1.0 - (1.0 - tier as f32 / (tiers - 1) as f32).powf(1.18);
        let count = most - (up * (most - 3) as f32).round() as u32;
        for i in 0..count {
            let seed = tier * 31 + i;
            let angle = (i as f32 + 0.5 * (tier % 2) as f32 + 0.45 * random(seed)) / count as f32 * TAU;
            let out = vec3(angle.cos(), 0.0, angle.sin());
            let side = vec3(-out.z, 0.0, out.x);
            let reach = (0.050 + 0.200 * (1.0 - up).powf(0.85))
                * if most < 8 { 1.12 } else { 1.0 }
                * (0.80 + 0.35 * random(seed + 500));
            let width = reach * (0.50 + 0.24 * (7.0 / most as f32 - 1.0)) + 0.012;
            // Dole větve visí, u špičky míří nahoru.
            let slope = -0.62 + 0.95 * up * up + 0.16 * (random(seed + 900) - 0.5);
            let root = Vec3::Y * (0.135 + 0.800 * up + 0.02 * random(seed + 1300));
            let first = mesh.vertices.len() as u32;
            for along in 0..3 {
                let t = along as f32 / 2.0;
                // Konec větve se zase zvedá.
                let spine = root + out * reach * t + Vec3::Y * reach * (slope * t + 0.22 * t * t);
                for across in [-1.0_f32, 0.0, 1.0] {
                    let position = spine + side * across * width - Vec3::Y * across.abs() * width * 0.50;
                    let normal = (out * (0.35 + 0.5 * t) + side * across * 0.45 + Vec3::Y * 0.75).normalize();
                    mesh.vertices.push(TreeVertex {
                        position: position.into(),
                        normal: normal.into(),
                        light: 0.30 + 0.70 * t.powf(0.8) + 0.12 * up,
                        part: part::BRANCH,
                        picture: [t, 0.5 + across * 0.42],
                    });
                }
            }
            for a in [0, 1, 3, 4].map(|k| first + k) {
                mesh.indices.extend([a, a + 3, a + 1, a + 1, a + 3, a + 4]);
            }
        }
    }
    mesh
}

/// Kulovité části koruny listnáče.
const CROWN: [(Vec3, f32); 6] = [
    (vec3(0.0, 0.73, 0.0), 0.235),
    (vec3(0.19, 0.57, 0.06), 0.185),
    (vec3(-0.15, 0.55, 0.15), 0.195),
    (vec3(-0.06, 0.53, -0.19), 0.190),
    (vec3(0.11, 0.84, -0.06), 0.140),
    (vec3(-0.12, 0.78, -0.03), 0.160),
];

/// Listnáč: kmen s větvemi, tmavý vnitřek koruny a kolem něj trsy listí.
fn broadleaf(clusters: u32, size: f32) -> TreeMesh {
    let mut mesh = TreeMesh::default();
    mesh.trunk(0.024, 0.62);
    for (center, _) in &CROWN[1..4] {
        mesh.pole(vec3(0.0, 0.30, 0.0), *center, 0.013, 0.006);
    }
    let (points, faces) = icosphere(1);
    for (center, radius) in CROWN {
        let first = mesh.vertices.len() as u32;
        mesh.vertices.extend(points.iter().map(|p| TreeVertex {
            position: (center + *p * radius * 0.72).into(),
            normal: (*p).into(),
            light: 0.30,
            part: part::CROWN,
            ..Default::default()
        }));
        mesh.indices.extend(faces.iter().flatten().map(|i| first + i));
    }
    for i in 0..clusters {
        let (center, radius) = CROWN[(i % CROWN.len() as u32) as usize];
        // Rovnoměrně po kouli.
        let k = i / CROWN.len() as u32;
        let of = clusters.div_ceil(CROWN.len() as u32) as f32;
        let height = 1.0 - 1.75 * (k as f32 + 0.5) / of;
        let angle = k as f32 * 2.399_963 + i as f32;
        let flat = (1.0 - height * height).max(0.0).sqrt();
        let out = vec3(flat * angle.cos(), height, flat * angle.sin());
        let place = center + out * radius * (0.88 + 0.22 * random(i));
        // Trs je natočený zhruba ven, ale ne přesně, ať koruna nevypadá jako koule.
        let tilt = vec3(random(i + 100) - 0.5, random(i + 200) - 0.5, random(i + 300) - 0.5) * 1.5;
        let (u, v) = (out + tilt).normalize_or(Vec3::Y).any_orthonormal_pair();
        let size = size * (0.8 + 0.45 * random(i + 400));
        let first = mesh.vertices.len() as u32;
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let position = place + (u * x + v * y) * size;
            // Normála míří od středu celé koruny, stínování je pak měkké.
            let normal = (out * 0.6 + (position - vec3(0.0, 0.50, 0.0)) * 2.4).normalize_or(Vec3::Y);
            mesh.vertices.push(TreeVertex {
                position: position.into(),
                normal: normal.into(),
                light: (0.52 + (position.y - 0.38) * 0.95).clamp(0.40, 1.05),
                part: part::LEAVES,
                picture: [0.5 + 0.5 * x, 0.5 + 0.5 * y],
            });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    mesh
}

/// Jehličnan z velké dálky, kde jednotlivé větve nejsou vidět.
fn far_fir() -> TreeMesh {
    let mut mesh = TreeMesh::default();
    mesh.cone(0.09, 0.62, 0.185, 0.50, 0.72);
    mesh.cone(0.40, 1.0, 0.115, 0.50, 0.72);
    mesh
}

fn far_broadleaf() -> TreeMesh {
    let mut mesh = TreeMesh::default();
    let (points, faces) = icosphere(1);
    mesh.vertices.extend(points.iter().enumerate().map(|(i, p)| {
        let position = vec3(0.0, 0.62, 0.0) + *p * vec3(0.35, 0.33, 0.35) * (0.86 + 0.26 * random(i as u32));
        TreeVertex {
            position: position.into(),
            normal: (*p).into(),
            light: 0.55 + 0.3 * (position.y - 0.4),
            part: part::CROWN,
            ..Default::default()
        }
    }));
    mesh.indices.extend(faces.iter().flatten());
    mesh
}

fn icosphere(detail: usize) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let t = (1.0 + 5.0_f32.sqrt()) / 2.0;
    let mut points: Vec<Vec3> = [
        [-1.0, t, 0.0],
        [1.0, t, 0.0],
        [-1.0, -t, 0.0],
        [1.0, -t, 0.0],
        [0.0, -1.0, t],
        [0.0, 1.0, t],
        [0.0, -1.0, -t],
        [0.0, 1.0, -t],
        [t, 0.0, -1.0],
        [t, 0.0, 1.0],
        [-t, 0.0, -1.0],
        [-t, 0.0, 1.0],
    ]
    .map(|p| Vec3::from(p).normalize())
    .to_vec();
    let mut faces: Vec<[u32; 3]> = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    for _ in 0..detail {
        let mut middles = std::collections::HashMap::new();
        let mut middle = |a: u32, b: u32| {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                points.push(((points[a as usize] + points[b as usize]) / 2.0).normalize());
                points.len() as u32 - 1
            })
        };
        faces = faces
            .iter()
            .flat_map(|&[a, b, c]| {
                let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
                [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]
            })
            .collect();
    }
    (points, faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn car_model_is_complete() {
        for part in car() {
            let count = (part.vertices.len() / CAR_VERTEX_BYTES) as u32;
            assert!(count > 1000);
            assert!(part.indices.iter().all(|i| *i < count));
        }
    }

    #[test]
    fn trees_have_valid_triangles() {
        for tree in trees() {
            let count = tree.vertices.len() as u32;
            assert!(tree.indices.iter().all(|i| *i < count));
        }
    }
}
