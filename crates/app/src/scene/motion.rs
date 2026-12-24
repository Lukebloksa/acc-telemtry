//! Pohyb auta po trati spočítaný z nahraného kola.

use acc_telemetrie_core::compare::{SEGMENTS, Trace, value_at};
use glam::{Mat4, Quat, Vec3, vec3};

use super::{
    models::{REAR_TO_MIDDLE, WHEELBASE},
    world::{World, smooth, to_scene},
};

const GRAVITY: f32 = 9.81;

/// Kudy jedno kolo vedlo a jak se přitom auto naklánělo.
pub struct CarPath {
    points: Vec<Vec3>,
    pitch: Vec<f32>,
    roll: Vec<f32>,
    steer: Vec<f32>,
}

/// Poloha auta v jednom okamžiku.
#[derive(Clone, Copy)]
pub struct Pose {
    /// Bod na zemi uprostřed auta.
    pub position: Vec3,
    pub forward: Vec3,
    /// Z os modelu do scény.
    pub body: Mat4,
    /// Stejné, ale bez náklonu karoserie. Kola zůstávají na zemi.
    pub chassis: Mat4,
    pub steer: f32,
}

impl CarPath {
    pub fn new(trace: &Trace, world: &World) -> Self {
        let n = SEGMENTS;
        // Poloha ze hry přichází po vzorcích, bez vyhlazení by auto na detailu cukalo.
        let x = smooth(&trace.x[..n], 1.3);
        let z = smooth(&trace.z[..n], 1.3);
        let points: Vec<Vec3> = (0..n)
            .map(|i| {
                let place = to_scene(x[i], 0.0, z[i]);
                vec3(place.x, world.stations[i].centre.y, place.z)
            })
            .collect();
        let step = trace.length_m / n as f32;
        let speed: Vec<f32> = trace.speed[..n].iter().map(|v| v / 3.6).collect();
        let ahead: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b) = (speed[(i + n - 1) % n], speed[(i + 1) % n]);
                (b * b - a * a) / (4.0 * step) / GRAVITY
            })
            .collect();
        let bend: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b, c) = (points[(i + n - 2) % n], points[i], points[(i + 2) % n]);
                let (u, v) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
                u.cross(v).y / (2.0 * step)
            })
            .collect();
        let bend = smooth(&bend, 2.5);
        let side: Vec<f32> = (0..n).map(|i| (speed[i] * speed[i] * bend[i] / GRAVITY).clamp(-3.0, 3.0)).collect();
        Self {
            points,
            pitch: smooth(&ahead, 2.0).iter().map(|g| g.clamp(-2.5, 1.5) * 0.011).collect(),
            roll: smooth(&side, 2.0).iter().map(|g| g * 0.014).collect(),
            steer: bend.iter().map(|b| (WHEELBASE * b * 1.5).atan().clamp(-0.5, 0.5)).collect(),
        }
    }

    pub fn point(&self, at: f32) -> Vec3 {
        let n = self.points.len();
        let at = at.rem_euclid(n as f32);
        let (i, t) = (at as usize % n, at.fract());
        let [a, b, c, d] = [n - 1, 0, 1, 2].map(|k| self.points[(i + k) % n]);
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }

    /// Směr jízdy zprůměrovaný od `back` bodů za místem po `ahead` bodů před ním.
    pub fn direction(&self, at: f32, back: f32, ahead: f32) -> Vec3 {
        (self.point(at + ahead) - self.point(at - back)).normalize_or(Vec3::X)
    }

    pub fn pose(&self, at: f32) -> Pose {
        let wrapped = at.rem_euclid(self.points.len() as f32);
        let value = |values: &[f32]| value_at(values, wrapped);
        let position = self.point(at);
        let forward = self.direction(at, 0.4, 0.4);
        let left = vec3(forward.z, 0.0, -forward.x).normalize_or(Vec3::X);
        let up = forward.cross(left);
        // Model má x dopředu, y doleva, z nahoru.
        let axes = Mat4::from_cols(forward.extend(0.0), left.extend(0.0), up.extend(0.0), position.extend(1.0));
        let to_rear = Mat4::from_translation(vec3(-REAR_TO_MIDDLE, 0.0, 0.0));
        let to_middle = Mat4::from_translation(vec3(REAR_TO_MIDDLE, 0.0, 0.35));
        // V levé zatáčce se karoserie kloní doprava, při brzdění dopředu.
        let lean = Quat::from_rotation_x(value(&self.roll)) * Quat::from_rotation_y(-value(&self.pitch));
        Pose {
            position,
            forward,
            body: axes * to_rear * to_middle * Mat4::from_quat(lean) * to_middle.inverse(),
            chassis: axes * to_rear,
            steer: value(&self.steer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::demo_traces;

    #[test]
    fn car_moves_smoothly_and_faces_forward() {
        let traces = demo_traces();
        let world = World::new(&traces[0], "Spa").unwrap();
        let path = CarPath::new(&traces[1], &world);
        let trace = &traces[1];
        let mut last = path.pose(0.0);
        for frame in 1..(trace.lap_time() * 60.0) as i32 {
            let at = trace.index_at(frame as f32 / 60.0);
            let pose = path.pose(at);
            let moved = pose.position - last.position;
            let expected = value_at(&trace.speed, at) / 3.6 / 60.0;
            // Rychlost patří ke středu trati, stopa auta je v zatáčkách kratší nebo delší.
            assert!((moved.length() / expected - 1.0).abs() < 0.45, "skok {} místo {expected}", moved.length());
            assert!(moved.normalize().dot(pose.forward) > 0.99);
            assert!(pose.body.determinant() > 0.99);
            last = pose;
        }
    }

    #[test]
    fn body_leans_out_of_the_corner() {
        let traces = demo_traces();
        let world = World::new(&traces[0], "Spa").unwrap();
        let path = CarPath::new(&traces[0], &world);
        // La Source je pravá, takže se karoserie kloní doleva a levý bok jde dolů.
        let apex =
            (330..450).min_by(|a, b| path.steer[a / 4 + 20].total_cmp(&path.steer[b / 4 + 20])).unwrap() / 4 + 20;
        assert!(path.steer[apex] < -0.05);
        let pose = path.pose(apex as f32);
        let left_side = pose.body.transform_vector3(Vec3::Y);
        assert!(left_side.y < pose.chassis.transform_vector3(Vec3::Y).y);
    }
}
