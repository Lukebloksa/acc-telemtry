//! Odkud se na souboj kouká. Pohled závisí jen na místě aut, takže při posouvání časem nikam neujíždí.

use std::f32::consts::PI;

use glam::{Mat4, Quat, Vec2, Vec3, vec3};

use super::{
    motion::CarPath,
    world::{HALF_ROAD, World},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Za autem, které je vzadu, takže jsou vidět obě.
    Chase,
    /// Shora za oběma auty.
    Heli,
    /// Pevné kamery u trati jako v přenosu.
    Tv,
    /// Celá trať obarvená podle ztráty.
    Track,
}

impl View {
    pub const ALL: [(Self, &'static str); 4] =
        [(Self::Chase, "Chase"), (Self::Heli, "Heli"), (Self::Tv, "Trackside"), (Self::Track, "Whole track")];
}

/// Jak si pohled pootočil člověk myší.
#[derive(Clone, Copy)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.0, zoom: 1.0 }
    }
}

#[derive(Clone, Copy)]
pub struct Camera {
    pub eye: Vec3,
    pub view_projection: Mat4,
    /// Kolem čeho mají být ostré stíny a jak daleko.
    pub focus: Vec3,
    pub shadow_reach: [f32; 2],
}

/// Odkud se kouká na celou trať, z jihu a hodně shora.
const TRACK_TILT: Vec3 = vec3(0.0, 0.8415, 0.5403);
const TRACK_FOV: f32 = 32.0;
const HELI_FOV: f32 = 45.0;
const RAISED: f32 = 0.13;
/// Vzdálenost mezi kamerami u trati v bodech trati, asi 230 metrů.
const TV_SPACING: f32 = 66.0;
/// Půlka největšího úhlu mezi auty, který kamera u trati ještě zabere, v radiánech.
const TV_WIDEST: f32 = 0.6;

impl Camera {
    /// `at` jsou místa obou aut na trati, `aspect` je šířka ku výšce.
    pub fn new(view: View, orbit: Orbit, world: &World, paths: [&CarPath; 2], at: [f32; 2], aspect: f32) -> Self {
        let points = [paths[0].point(at[0]), paths[1].point(at[1])];
        let gap = points[0].distance(points[1]);
        let last = usize::from(at[1] < at[0]);
        let middle = (points[0] + points[1]) / 2.0;
        let (eye, target, fov) = match view {
            View::Chase => {
                let direction = paths[last].direction(at[last], 3.0, 4.0);
                let back = 7.6 * orbit.zoom;
                (
                    points[last] - direction * back + Vec3::Y * (1.0 + 1.75 * orbit.zoom),
                    points[last] + direction * 7.0 + Vec3::Y * 0.7,
                    52.0,
                )
            }
            View::Heli => {
                let direction = paths[last].direction((at[0] + at[1]) / 2.0, 22.0, 22.0);
                let level = vec3(direction.x, 0.0, direction.z).normalize_or(Vec3::X);
                let spread = gap.min(400.0);
                let (back, up) = (13.0 + spread * 0.62, 10.0 + spread * 0.55);
                let arm = Vec3::Y * up - level * back;
                let target = middle + level * 2.0;
                // V zatáčce jsou auta na šířku, kamera proto couvá, dokud nejsou vidět obě.
                let in_picture = |distance: f32| {
                    let all = projection(HELI_FOV, aspect) * Mat4::look_at_rh(target + arm * distance, target, Vec3::Y);
                    points.iter().all(|point| {
                        let p = all.project_point3(*point);
                        p.x.abs() < 0.85 && (-0.45..0.80).contains(&p.y)
                    })
                };
                let distance = (0..16).map(|i| 1.12_f32.powi(i)).find(|d| in_picture(*d)).unwrap_or(6.0);
                (target + arm * distance * orbit.zoom, target, HELI_FOV)
            }
            View::Tv => {
                let place = (at[last] / TV_SPACING).round() * TV_SPACING;
                let post = world.along(place);
                let side = if world.along(place - 12.0).left.cross(world.along(place + 12.0).left).y > 0.0 {
                    -1.0
                } else {
                    1.0
                };
                let foot = post.centre + post.left * side * (HALF_ROAD + 13.0);
                let eye = vec3(foot.x, world.ground(foot.x, foot.z).max(post.centre.y - 1.0) + 6.0, foot.z);
                // Záběr míří mezi auta a je tak široký, aby se do něj vešla obě.
                let ways = points.map(|point| (point + Vec3::Y * 0.6 - eye).normalize_or(Vec3::X));
                let half = ways[0].angle_between(ways[1]) / 2.0;
                let (way, half, distance) = if half < TV_WIDEST {
                    let nearer = eye.distance(points[0]).min(eye.distance(points[1]));
                    ((ways[0] + ways[1]).normalize_or(ways[0]), half, nearer)
                } else {
                    // Soupeř je moc daleko, kamera zůstane na mém autě.
                    (ways[0], 0.0, eye.distance(points[0]))
                };
                let target = eye + way * distance.max(1.0);
                let sideways = (half + 0.05).tan() / aspect;
                let upwards = 4.4 * orbit.zoom / distance.max(1.0);
                (eye, target, (2.0 * sideways.max(upwards).atan()).to_degrees().clamp(7.0, 75.0))
            }
            View::Track => {
                let (target, distance) = fit_track(world, aspect);
                (target + TRACK_TILT * distance * orbit.zoom, target, TRACK_FOV)
            }
        };
        let (mut eye, target) = turned(view, orbit, eye, target, points[last]);
        eye.y = eye.y.max(world.ground(eye.x, eye.z) + 1.0);
        let projection = projection(fov, aspect);
        let looking = Mat4::look_at_rh(eye, target, Vec3::Y);
        let (focus, shadow_reach) = match view {
            View::Track => (target, [600.0, 2600.0]),
            View::Heli => (middle, [30.0 + gap.min(200.0) * 0.6, 320.0]),
            _ => (points[last] + (target - points[last]) * 0.8, [26.0, 260.0]),
        };
        Self { eye, view_projection: projection * looking, focus, shadow_reach }
    }

    /// Kam na obrazovce padne bod scény, od -1 do 1. `None`, když je za kamerou.
    pub fn project(&self, point: Vec3) -> Option<Vec2> {
        let p = self.view_projection * point.extend(1.0);
        (p.w > 0.1).then(|| Vec2::new(p.x / p.w, p.y / p.w))
    }
}

/// Dole v obrázku je lišta s údaji, střed záběru je proto o kus výš.
fn projection(fov: f32, aspect: f32) -> Mat4 {
    let raised = Mat4::from_translation(vec3(0.0, RAISED, 0.0));
    raised * Mat4::perspective_infinite_reverse_rh(fov.to_radians(), aspect.max(0.1), 0.25)
}

/// Kam mířit a jak daleko být, aby celá trať vyplnila obrázek. Dole nechá místo na údaje o autech.
fn fit_track(world: &World, aspect: f32) -> (Vec3, f32) {
    let mut target = (world.low + world.high) / 2.0;
    let mut distance = (world.high - world.low).max_element();
    for _ in 0..12 {
        let looking = Mat4::look_at_rh(target + TRACK_TILT * distance, target, Vec3::Y);
        let all = Mat4::perspective_infinite_reverse_rh(TRACK_FOV.to_radians(), aspect.max(0.1), 1.0) * looking;
        let seen = world.stations.iter().step_by(20).map(|s| {
            let p = all.project_point3(s.centre);
            Vec2::new(p.x, p.y)
        });
        let (low, high) = seen.fold((Vec2::MAX, Vec2::MIN), |(low, high), p| (low.min(p), high.max(p)));
        let (middle, half) = ((low + high) / 2.0, (high - low) / 2.0);
        let reach = distance * (TRACK_FOV.to_radians() / 2.0).tan();
        target += vec3(middle.x * reach * aspect, 0.0, -middle.y * reach / TRACK_TILT.y);
        distance *= (half.x / 0.80).max(half.y / 0.70).clamp(0.5, 2.0);
    }
    (target, distance)
}

/// Otočí kameru kolem auta, u celé trati kolem jejího středu.
fn turned(view: View, orbit: Orbit, eye: Vec3, target: Vec3, car: Vec3) -> (Vec3, Vec3) {
    if orbit.yaw == 0.0 && orbit.pitch == 0.0 {
        return (eye, target);
    }
    if view == View::Tv {
        // Kamera u trati stojí, otáčením by se jen přestala dívat na auta.
        return (eye, target);
    }
    let pivot = if view == View::Chase { car + Vec3::Y * 0.7 } else { target };
    let arm = eye - pivot;
    let flat = arm.x.hypot(arm.z);
    let height = arm.y.atan2(flat);
    let wanted = (height + orbit.pitch).clamp(0.03, PI / 2.0 - 0.05) - height;
    let side = vec3(-arm.z, 0.0, arm.x).normalize_or(Vec3::X);
    let turn = Quat::from_rotation_y(orbit.yaw) * Quat::from_axis_angle(side, wanted);
    // Při pohledu z boku se kamera dívá na auto, ne daleko před něj.
    let ahead = (1.0 - orbit.yaw.sin().abs() * 0.8) * orbit.yaw.cos().max(0.15);
    (pivot + turn * arm, pivot + (target - pivot) * ahead)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::demo_traces;

    #[test]
    fn both_cars_are_in_the_picture() {
        let traces = demo_traces();
        let world = World::new(&traces[0], "Spa").unwrap();
        let reference = &traces[0];
        // Blízký i nejpomalejší soupeř, který je na konci kola víc než 150 metrů pozadu.
        for (mine, views) in [(&traces[1], &View::ALL[..]), (&traces[4], &View::ALL[1..])] {
            let paths = [&CarPath::new(mine, &world), &CarPath::new(reference, &world)];
            for (view, name) in views {
                let mut hidden = 0;
                for second in 1..137 {
                    let at = [mine.index_at(second as f32), reference.index_at(second as f32)];
                    let camera = Camera::new(*view, Orbit::default(), &world, paths, at, 1.8);
                    assert!(camera.eye.is_finite());
                    // Kamera u trati se při velkém odstupu drží jen mého auta.
                    let cars = if *view == View::Tv && at[1] - at[0] > 15.0 { 1 } else { 2 };
                    for i in 0..cars {
                        // Pod -0,62 už je lišta s údaji.
                        let seen = camera
                            .project(paths[i].point(at[i]))
                            .is_some_and(|p| p.x.abs() < 1.0 && (-0.62..1.0).contains(&p.y));
                        hidden += usize::from(!seen);
                    }
                }
                assert!(hidden < 8, "{name}: auto není vidět {hidden}krát z 272");
            }
        }
    }
}
