//! Model auta ze souboru a stromy spočítané v programu.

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

/// Jeden díl: vrcholy po 12 bajtech (poloha po 1/8000 m, normála, materiál) a indexy.
pub struct Part {
    pub vertices: &'static [u8],
    pub indices: Vec<u32>,
}

pub const CAR_VERTEX_BYTES: usize = 12;

/// Karoserie, přední a zadní kolo.
pub fn car() -> [Part; 3] {
    let mut rest = CAR.strip_prefix(b"CAR1").expect("model auta je součástí programu");
    assert_eq!(take_u32(&mut rest), 3);
    std::array::from_fn(|_| {
        let (vertices, indices);
        let counts = (take_u32(&mut rest), take_u32(&mut rest));
        (vertices, rest) = rest.split_at(counts.0 as usize * CAR_VERTEX_BYTES);
        (indices, rest) = rest.split_at(counts.1 as usize * 4);
        Part {
            vertices,
            indices: indices.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect(),
        }
    })
}

fn take_u32(rest: &mut &'static [u8]) -> u32 {
    let (head, tail) = rest.split_at(4);
    *rest = tail;
    u32::from_le_bytes([head[0], head[1], head[2], head[3]])
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct TreeVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Zastínění uvnitř koruny, 1 je na světle.
    pub light: f32,
    pub trunk: f32,
}

#[derive(Default)]
pub struct TreeMesh {
    pub vertices: Vec<TreeVertex>,
    pub indices: Vec<u32>,
}

/// Strom vysoký jeden metr. Pořadí: jehličnan zblízka, listnáč zblízka, jehličnan zdálky, listnáč zdálky.
pub fn trees() -> [TreeMesh; 4] {
    [conifer(6, 9), broadleaf(1), conifer(2, 5), broadleaf(0)]
}

impl TreeMesh {
    fn trunk(&mut self, radius: f32, top: f32) {
        let first = self.vertices.len() as u32;
        for i in 0..5 {
            let angle = i as f32 / 5.0 * std::f32::consts::TAU;
            let out = vec3(angle.cos(), 0.0, angle.sin());
            for (y, r) in [(0.0, radius), (top, radius * 0.6)] {
                let position = (out * r + Vec3::Y * y).into();
                self.vertices.push(TreeVertex { position, normal: out.into(), light: 0.7, trunk: 1.0 });
            }
        }
        for i in 0..5 {
            let (a, b) = (first + i * 2, first + (i + 1) % 5 * 2);
            self.indices.extend([a, a + 1, b, b, a + 1, b + 1]);
        }
    }
}

fn conifer(tiers: usize, sides: usize) -> TreeMesh {
    let mut mesh = TreeMesh::default();
    mesh.trunk(0.018, 0.25);
    for tier in 0..tiers {
        let part = tier as f32 / tiers as f32;
        let bottom = 0.10 + part * 0.74;
        let top = (bottom + 0.90 / tiers as f32 + 0.10).min(1.0);
        let radius = 0.205 * (1.0 - part * 0.80);
        let first = mesh.vertices.len() as u32;
        let tip = Vec3::Y * top;
        mesh.vertices.push(TreeVertex { position: tip.into(), normal: [0.0, 1.0, 0.0], light: 0.75, trunk: 0.0 });
        let around = sides * 2;
        for i in 0..around {
            // Větve střídavě dlouhé a krátké, ať obrys není hladký kužel.
            let long = i % 2 == 0;
            let angle = (i as f32 + tier as f32 * 0.7) / around as f32 * std::f32::consts::TAU;
            let r = radius * if long { 1.0 + 0.12 * ((i * 5 + tier * 3) % 4) as f32 / 4.0 } else { 0.66 };
            let out = vec3(angle.cos(), 0.0, angle.sin());
            let position = out * r + Vec3::Y * (bottom - if long { 0.030 } else { 0.0 });
            let normal = (out + Vec3::Y * 0.55).normalize();
            let light = if long { 1.0 } else { 0.55 };
            mesh.vertices.push(TreeVertex { position: position.into(), normal: normal.into(), light, trunk: 0.0 });
        }
        for i in 0..around as u32 {
            let next = (i + 1) % around as u32;
            mesh.indices.extend([first, first + 1 + next, first + 1 + i]);
        }
    }
    mesh
}

fn broadleaf(detail: usize) -> TreeMesh {
    let mut mesh = TreeMesh::default();
    mesh.trunk(0.026, 0.5);
    let blobs: &[(Vec3, f32)] = if detail == 0 {
        &[(vec3(0.0, 0.62, 0.0), 0.36)]
    } else {
        &[
            (vec3(0.0, 0.70, 0.0), 0.27),
            (vec3(0.17, 0.55, 0.06), 0.21),
            (vec3(-0.13, 0.52, 0.14), 0.22),
            (vec3(-0.05, 0.50, -0.18), 0.21),
            (vec3(0.10, 0.82, -0.06), 0.16),
        ]
    };
    let (points, faces) = icosphere(detail);
    for (blob, (center, radius)) in blobs.iter().enumerate() {
        let first = mesh.vertices.len() as u32;
        for (i, p) in points.iter().enumerate() {
            let bumpy = 0.86 + 0.28 * ((i * 37 + blob * 11) % 17) as f32 / 17.0;
            let position = *center + *p * *radius * bumpy;
            // Normála míří i od středu celé koruny, stínování je pak měkké.
            let normal = (*p + (position - vec3(0.0, 0.5, 0.0)) * 2.0).normalize_or(Vec3::Y);
            let light = (0.45 + (position.y - 0.3) * 0.9).clamp(0.35, 1.0);
            mesh.vertices.push(TreeVertex { position: position.into(), normal: normal.into(), light, trunk: 0.0 });
        }
        mesh.indices.extend(faces.iter().flatten().map(|i| first + i));
    }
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
