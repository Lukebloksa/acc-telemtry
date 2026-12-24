//! 3D souboj dvou kol a jeho ovládání.

use std::{
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use acc_telemetrie_core::compare::{SEGMENTS, Trace, value_at};
use eframe::{
    egui::{
        self, Align, Align2, Color32, FontId, Key, Layout, Painter, PointerButton, Pos2, Rect, Role, Sense, Shape,
        Stroke, TextureId, Ui, WidgetInfo, pos2, vec2,
    },
    egui_wgpu::RenderState,
};
use glam::Vec3;

use super::controls;
use crate::{
    format::signed_seconds,
    scene::{
        camera::{self, Camera, Orbit},
        motion::CarPath,
        render::{CarFrame, SceneFrame, SceneRenderer},
        world::World,
    },
    session::{Comparison, Session},
    theme::{PAINTS, Palette, body, condensed, palette, semibold},
};

const SPEEDS: [(f32, &str); 4] = [(0.25, "¼×"), (0.5, "½×"), (1.0, "1×"), (2.0, "2×")];
/// Když jsou auta blíž než tohle, srovnávací zprůhlední, ať se do sebe nezamíchají.
const GHOST_NEAR_M: f32 = 4.2;
const GHOST_FAR_M: f32 = 7.0;
const GHOST_ALPHA: f32 = 0.35;
/// Delší skok mezi snímky znamená, že okno stálo, ne že auta ujela pět vteřin.
const LONGEST_FRAME_S: f32 = 0.1;

/// Pod 35 snímků za vteřinu už pohyb viditelně trhá.
const SLOW_FRAME_S: f32 = 1.0 / 35.0;
const LEAST_DETAIL: f32 = 0.5;

/// V užším okně se vynechá tlačítko, bez kterého se dá obejít.
const TOOLBAR_WIDTH: f32 = 880.0;

pub struct Duel {
    graphics: Option<RenderState>,
    renderer: Option<SceneRenderer>,
    /// Příprava grafiky trvá, proto začne na pozadí a až s prvním porovnáním. Při závodění tak nic nestojí.
    starting: Option<Receiver<SceneRenderer>>,
    world: WorldState,
    /// Pro která kola jsou připravené dráhy aut.
    paths_for: Option<(String, String, String)>,
    paths: Option<[CarPath; 2]>,
    camera: camera::View,
    orbit: Orbit,
    pub playing: bool,
    speed: f32,
    /// Zmenšení obrázku, když grafika nestíhá.
    detail: f32,
    /// Průměrná délka snímku při přehrávání.
    frame_s: f32,
    /// Poslední nakreslený snímek. Když se nic nepohnulo, grafika znovu nepočítá.
    drawn: Option<([f32; 9], TextureId)>,
}

/// Trať se staví na pozadí podle nejrychlejšího kola.
#[derive(Default)]
struct WorldState {
    lap: Option<String>,
    ready: Option<Arc<World>>,
    /// Kolo, ze kterého trať postavit nešla.
    failed: Option<String>,
    building: Option<(String, Receiver<Option<World>>)>,
}

impl Duel {
    pub fn new(state: Option<&RenderState>) -> Self {
        Self {
            graphics: state.cloned(),
            renderer: None,
            starting: None,
            world: WorldState::default(),
            paths_for: None,
            paths: None,
            camera: camera::View::Chase,
            orbit: Orbit::default(),
            playing: false,
            speed: 1.0,
            detail: 1.0,
            frame_s: 1.0 / 60.0,
            drawn: None,
        }
    }

    /// Posune přehrávání o uplynulý čas. Volá se, i když 3D zrovna není vidět, protože ukazatel je i v grafech.
    pub fn advance(&mut self, ctx: &egui::Context, session: &mut Session) {
        let Some(comparison) = &session.comparison else {
            self.playing = false;
            return;
        };
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing && ctx.input(|i| i.key_pressed(Key::Space)) {
            self.toggle(session);
            return;
        }
        if !self.playing {
            return;
        }
        let frame_s = ctx.input(|i| i.stable_dt).min(LONGEST_FRAME_S);
        self.keep_smooth(frame_s);
        let seconds = frame_s * self.speed;
        let mine = &comparison.mine_trace;
        let view = &mut session.view;
        view.position = mine.index_at(mine.time_at(view.position) + seconds);
        if view.position >= *view.range.end() as f32 {
            if view.corner.is_some() {
                // Zatáčka se opakuje dokola, dokud si ji člověk neprohlédne.
                view.position = view.level_at() as f32;
            } else if view.position >= SEGMENTS as f32 {
                self.playing = false;
            }
        }
        ctx.request_repaint();
    }

    /// Na slabší grafice radši ubere ostrost než plynulost.
    fn keep_smooth(&mut self, frame_s: f32) {
        self.frame_s += (frame_s - self.frame_s) * 0.05;
        if self.frame_s > SLOW_FRAME_S && self.detail > LEAST_DETAIL {
            self.detail = (self.detail * 0.8).max(LEAST_DETAIL);
            self.frame_s = 1.0 / 60.0;
        }
    }

    fn toggle(&mut self, session: &mut Session) {
        self.playing = !self.playing;
        if self.playing && session.view.position >= SEGMENTS as f32 - 1.0 {
            session.view.position = session.view.level_at() as f32;
        }
    }

    fn controls(&mut self, ui: &mut Ui, session: &mut Session) {
        let roomy = ui.available_width() > TOOLBAR_WIDTH;
        let p = palette(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(controls::HEIGHT * 1.5, controls::HEIGHT), Sense::click());
        let name = if self.playing { "Pause" } else { "Play" };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        let fill = if response.hovered() || response.has_focus() { p.ink.gamma_multiply(0.85) } else { p.ink };
        ui.painter().rect_filled(rect, 0.0, fill);
        play_icon(ui.painter(), rect.center(), self.playing, p.background);
        if response.on_hover_text(format!("{name} (space)")).clicked() {
            self.toggle(session);
        }
        controls::choices(ui, &mut self.speed, &SPEEDS);
        if roomy && controls::button(ui, "Restart").clicked() {
            session.view.position = session.view.level_at() as f32;
        }
    }

    fn camera_choice(&mut self, ui: &mut Ui) {
        let before = self.camera;
        controls::choices(ui, &mut self.camera, &camera::View::ALL);
        if self.camera != before {
            self.orbit = Orbit::default();
        }
    }

    pub fn show(&mut self, ui: &mut Ui, session: &mut Session) {
        let p = palette(ui);
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        self.prepare(ui.ctx(), session);
        let Some(comparison) = &session.comparison else { return };
        let message = |text: &str| {
            painter.rect_filled(rect, 0.0, p.panel);
            painter.text(rect.center(), Align2::CENTER_CENTER, text, body(15.0), p.muted);
        };
        if self.graphics.is_none() {
            return message("3D view needs a graphics card with DirectX 12 or Vulkan");
        }
        let (Some(renderer), Some(world), Some(paths)) = (&mut self.renderer, &self.world.ready, &self.paths) else {
            let text = if self.world.failed.is_some() {
                "These laps have no track position data"
            } else {
                "Building the track"
            };
            return message(text);
        };

        turn_camera(ui, &response, &mut self.orbit, self.camera);
        let at = comparison.positions(&session.view);
        let paths = [&paths[0], &paths[1]];
        let aspect = rect.width() / rect.height().max(1.0);
        let camera = Camera::new(self.camera, self.orbit, world, paths, at, aspect);
        let poses = [paths[0].pose(at[0]), paths[1].pose(at[1])];
        let apart = poses[0].position.distance(poses[1].position);
        let solid = ((apart - GHOST_NEAR_M) / (GHOST_FAR_M - GHOST_NEAR_M)).clamp(0.0, 1.0);

        let pixels = rect.size() * ui.ctx().pixels_per_point() * self.detail;
        let theme = if ui.visuals().dark_mode { 1.0 } else { 0.0 };
        let Orbit { yaw, pitch, zoom } = self.orbit;
        let view = self.camera as u8 as f32;
        let key = [pixels.x, pixels.y, at[0], at[1], view, yaw, pitch, zoom, theme];
        let texture = match self.drawn {
            Some((same, texture)) if same == key => Some(texture),
            _ => {
                let car = |i: usize, trace: &Trace, color, number, alpha| CarFrame {
                    pose: poses[i],
                    at: at[i],
                    color,
                    number,
                    brake: value_at(&trace.brake, at[i]),
                    metres: at[i] / SEGMENTS as f32 * trace.length_m,
                    alpha,
                };
                let (mine, reference) = (&comparison.mine_trace, &comparison.reference_trace);
                let frame = SceneFrame {
                    camera,
                    cars: [
                        car(0, mine, PAINTS[0], comparison.mine.lap_number, 1.0),
                        car(
                            1,
                            reference,
                            PAINTS[1],
                            comparison.reference.lap_number,
                            GHOST_ALPHA + (1.0 - GHOST_ALPHA) * solid,
                        ),
                    ],
                    loss: p.loss,
                    gain: p.gain,
                    lines: [p.mine, p.reference],
                    heat: self.camera == camera::View::Track,
                };
                renderer.render(pixels.into(), &frame)
            }
        };
        let Some(texture) = texture else { return message("Building the track") };
        self.drawn = Some((key, texture));
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(texture, rect, whole, Color32::WHITE);

        let to_screen = |point: Vec3| {
            let at = camera.project(point)?;
            Some(pos2(rect.center().x + at.x * rect.width() / 2.0, rect.center().y - at.y * rect.height() / 2.0))
        };
        if self.camera == camera::View::Track {
            corner_labels(&painter, rect, comparison, world, to_screen, p);
        }
        car_tags(&painter, rect, comparison, poses.map(|pose| pose.position), apart, self.camera, to_screen, p);
        place(&painter, rect, session, comparison, p);
        scoreboard(&painter, rect, session, comparison, at, p);
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, "3D view of both laps"));
    }

    /// Připraví trať a dráhy aut, když se změnila kola.
    fn prepare(&mut self, ctx: &egui::Context, session: &Session) {
        let Some(graphics) = &self.graphics else { return };
        let (Some((fastest, trace)), Some(comparison)) = (session.fastest(), &session.comparison) else { return };
        if self.renderer.is_none() {
            let starting = self.starting.get_or_insert_with(|| {
                let (sender, receiver) = mpsc::channel();
                let (graphics, ctx) = (graphics.clone(), ctx.clone());
                thread::spawn(move || {
                    let _ = sender.send(SceneRenderer::new(&graphics));
                    ctx.request_repaint();
                });
                receiver
            });
            match starting.try_recv() {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.graphics = None;
                    return;
                }
            }
        }
        let world = &mut self.world;
        if let Some(renderer) = &mut self.renderer
            && let Some((lap, receiver)) = &world.building
            && let Ok(built) = receiver.try_recv()
        {
            match built {
                Some(built) => {
                    renderer.set_world(&built);
                    world.ready = Some(Arc::new(built));
                    world.failed = None;
                }
                None => {
                    world.ready = None;
                    world.failed = Some(lap.clone());
                }
            }
            world.lap = Some(lap.clone());
            world.building = None;
            self.paths_for = None;
        }
        if world.building.is_none() && world.lap.as_deref() != Some(fastest) {
            // Na jiné trati by auta jela po špatné silnici, tak radši chvíli nic.
            let other_track = world.lap.as_ref().is_none_or(|lap| !session.laps.iter().any(|l| l.id == *lap));
            if other_track {
                world.ready = None;
            }
            let (sender, receiver) = mpsc::channel();
            let (trace, track, ctx) = (trace.clone(), comparison.mine.track.clone(), ctx.clone());
            thread::spawn(move || {
                // Okno se mezitím mohlo zavřít, pak výsledek nikdo nečeká.
                let _ = sender.send(World::new(&trace, &track));
                ctx.request_repaint();
            });
            world.building = Some((fastest.to_owned(), receiver));
        }

        let (Some(renderer), Some(ready)) = (&mut self.renderer, &world.ready) else { return };
        let wanted =
            (world.lap.clone().unwrap_or_default(), comparison.mine.id.clone(), comparison.reference.id.clone());
        if self.paths_for.as_ref() != Some(&wanted) {
            let (mine, reference) = (&*comparison.mine_trace, &*comparison.reference_trace);
            let paths = [CarPath::new(mine, ready), CarPath::new(reference, ready)];
            let brakes = [&mine.brake[..], &reference.brake[..]];
            renderer.set_ribbons(ready, [&paths[0], &paths[1]], brakes, &comparison.local_loss);
            self.paths = Some(paths);
            self.paths_for = Some(wanted);
            self.drawn = None;
        }
    }
}

fn play_icon(painter: &Painter, center: Pos2, playing: bool, color: Color32) {
    if playing {
        for x in [-3.5, 3.5] {
            painter.rect_filled(Rect::from_center_size(center + vec2(x, 0.0), vec2(3.5, 12.0)), 0.0, color);
        }
        return;
    }
    let points = [vec2(-4.0, -6.5), vec2(7.0, 0.0), vec2(-4.0, 6.5)].map(|v| center + v).to_vec();
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Tažení otáčí kamerou, kolečko přibližuje, dvojklik vrátí původní pohled.
fn turn_camera(ui: &Ui, response: &egui::Response, orbit: &mut Orbit, view: camera::View) {
    if view != camera::View::Tv && response.dragged_by(PointerButton::Primary) {
        let drag = response.drag_delta();
        orbit.yaw = (orbit.yaw - drag.x * 0.008).rem_euclid(std::f32::consts::TAU);
        orbit.pitch = (orbit.pitch + drag.y * 0.006).clamp(-1.4, 1.4);
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta().y);
        let farthest = if view == camera::View::Track { 1.2 } else { 4.0 };
        orbit.zoom = (orbit.zoom * (-scroll * 0.003).exp()).clamp(0.25, farthest);
    }
    if response.double_clicked() {
        *orbit = Orbit::default();
    }
}

fn metres_between(comparison: &Comparison, at: [f32; 2]) -> f32 {
    (at[1] - at[0]) / SEGMENTS as f32 * comparison.reference_trace.length_m
}

/// Jméno nad autem. Když jsou auta skoro na sobě, vodorovně se od sebe odsunou.
#[allow(clippy::too_many_arguments)]
fn car_tags(
    painter: &Painter,
    area: Rect,
    comparison: &Comparison,
    positions: [Vec3; 2],
    apart: f32,
    view: camera::View,
    to_screen: impl Fn(Vec3) -> Option<Pos2>,
    p: &Palette,
) {
    let whole_track = view == camera::View::Track;
    let laps = [(&comparison.mine, p.mine), (&comparison.reference, p.reference)];
    let feet = positions.map(|v| to_screen(v + Vec3::Y * if whole_track { 0.0 } else { 1.35 }));
    // Na celé trati jsou auta menší než bod.
    if whole_track {
        for (foot, (_, color)) in feet.iter().zip(&laps).rev() {
            if let Some(foot) = foot {
                painter.circle(*foot, 6.5, *color, Stroke::new(2.0, Color32::WHITE));
            }
        }
    }
    let close = apart < 9.0 || whole_track;
    let mine_left = match feet {
        [Some(a), Some(b)] => a.x <= b.x,
        _ => true,
    };
    for (i, (foot, (lap, color))) in feet.into_iter().zip(laps).enumerate() {
        let Some(foot) = foot.filter(|foot| area.shrink(10.0).contains(*foot)) else { continue };
        let text = painter.layout_no_wrap(format!("Lap {}", lap.lap_number), semibold(13.0), Color32::WHITE);
        let half = text.size().x / 2.0 + 7.0;
        let shift = match close {
            true if (i == 0) == mine_left => -half - 9.0,
            true => half + 9.0,
            false => 0.0,
        };
        let tag = Rect::from_center_size(foot + vec2(shift, -26.0), vec2(half * 2.0, 20.0));
        painter.line_segment([foot, pos2(tag.center().x, tag.bottom())], Stroke::new(1.5, color));
        painter.rect_filled(tag, 0.0, color);
        painter.galley(tag.center() - text.size() / 2.0, text, Color32::WHITE);
    }
}

/// Zatáčky s největší ztrátou při pohledu na celou trať.
fn corner_labels(
    painter: &Painter,
    area: Rect,
    comparison: &Comparison,
    world: &World,
    to_screen: impl Fn(Vec3) -> Option<Pos2>,
    p: &Palette,
) {
    let mut worst: Vec<_> = comparison.corners.iter().filter(|c| c.loss > 0.05).collect();
    worst.sort_by(|a, b| b.loss.total_cmp(&a.loss));
    let middle = to_screen((world.low + world.high) / 2.0).unwrap_or(area.center());
    for result in worst.into_iter().take(4) {
        let Some(apex) = to_screen(world.along(result.corner.apex as f32).centre) else { continue };
        let name = painter.layout_no_wrap(result.corner.name.clone(), semibold(14.0), p.ink);
        let loss = painter.layout_no_wrap(format!("{} s", signed_seconds(result.loss, 2)), condensed(16.0), p.loss);
        let size = vec2(name.size().x + loss.size().x + 24.0, 24.0);
        // Popisek jde ven od středu trati, ať ji nezakrývá.
        let side = if apex.x > middle.x { 1.0 } else { -1.0 };
        let mut label = Rect::from_center_size(apex + vec2(side * (size.x / 2.0 + 26.0), 0.0), size);
        label = label.translate(vec2((area.right() - 8.0 - label.right()).min(0.0), 0.0));
        label = label.translate(vec2((area.left() + 8.0 - label.left()).max(0.0), 0.0));
        let near = pos2(if side > 0.0 { label.left() } else { label.right() }, label.center().y);
        painter.line_segment([apex, near], Stroke::new(1.5, p.background));
        painter.rect_filled(label, 0.0, p.background);
        painter.galley(label.left_center() + vec2(8.0, -name.size().y / 2.0), name.clone(), p.ink);
        painter.galley(label.right_center() - vec2(8.0 + loss.size().x, loss.size().y / 2.0), loss, p.loss);
    }
}

/// Vlevo nahoře: kde na trati auta jsou a odkud se rozdíl počítá.
fn place(painter: &Painter, area: Rect, session: &Session, comparison: &Comparison, p: &Palette) {
    let view = &session.view;
    let cursor = view.cursor();
    let corner = match view.corner {
        Some(chosen) => comparison.corners.get(chosen),
        None => comparison.corner_at(cursor),
    };
    let name = corner.map_or("Straight", |c| c.corner.name.as_str());
    let detail = if view.corner.is_some() {
        "both cars start level".to_owned()
    } else {
        format!("{:.0} m", comparison.reference_trace.metres(cursor))
    };
    let name = painter.layout_no_wrap(name.to_owned(), condensed(20.0), p.ink);
    let detail = painter.layout_no_wrap(detail, body(13.0), p.muted);
    let size = vec2(name.size().x + detail.size().x + 32.0, 32.0);
    let rect = Rect::from_min_size(area.left_top(), size);
    painter.rect_filled(rect, 0.0, p.background);
    painter.galley(rect.left_center() + vec2(12.0, -name.size().y / 2.0), name, p.ink);
    painter.galley(rect.right_center() - vec2(12.0 + detail.size().x, detail.size().y / 2.0 - 1.5), detail, p.muted);
}

/// Spodní lišta jako v televizním přenosu: moje auto, rozdíl, srovnávací auto.
fn scoreboard(painter: &Painter, area: Rect, session: &Session, comparison: &Comparison, at: [f32; 2], p: &Palette) {
    let width = (area.width() - 24.0).min(660.0);
    let height = 62.0;
    let bar = Rect::from_center_size(pos2(area.center().x, area.bottom() - height / 2.0), vec2(width, height));
    painter.rect_filled(bar, 0.0, p.background);
    let middle = Rect::from_center_size(bar.center(), vec2(172.0, height));
    for x in [middle.left(), middle.right()] {
        painter.vline(x, bar.shrink(10.0).y_range(), Stroke::new(1.0, p.line));
    }

    let gap = comparison.gap_seconds(&session.view);
    let color = p.of_loss(gap, 0.0005);
    let text = format!("{} s", signed_seconds(gap, 3));
    painter.text(middle.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, text, condensed(30.0), color);
    let metres = metres_between(comparison, at);
    let words = match metres {
        m if m > 0.5 => format!("{m:.0} m behind"),
        m if m < -0.5 => format!("{:.0} m ahead", -m),
        _ => "side by side".into(),
    };
    painter.text(middle.center() + vec2(0.0, 17.0), Align2::CENTER_CENTER, words, body(13.5), p.muted);

    let left = Rect::from_min_max(bar.min, pos2(middle.left(), bar.bottom()));
    let right = Rect::from_min_max(pos2(middle.right(), bar.top()), bar.max);
    car_values(painter, left, &comparison.mine_trace, comparison.mine.lap_number, at[0], p.mine, -1.0, p);
    car_values(
        painter,
        right,
        &comparison.reference_trace,
        comparison.reference.lap_number,
        at[1],
        p.reference,
        1.0,
        p,
    );
}

/// Rychlost, kvalt a pedály jednoho auta. `side` je -1 vlevo a 1 vpravo, pravá strana je zrcadlová.
#[allow(clippy::too_many_arguments)]
fn car_values(
    painter: &Painter,
    rect: Rect,
    trace: &Trace,
    number: i32,
    at: f32,
    color: Color32,
    side: f32,
    p: &Palette,
) {
    let outer = if side < 0.0 { rect.left() } else { rect.right() };
    // Vzdálenost od vnějšího kraje lišty směrem ke středu.
    let inward = |distance: f32| outer - side * distance;
    let stripe = Rect::from_two_pos(pos2(outer, rect.top()), pos2(inward(5.0), rect.bottom()));
    painter.rect_filled(stripe, 0.0, color);
    let align = if side < 0.0 { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER };
    let text = |distance: f32, y: f32, text: String, font: FontId, color| {
        painter.text(pos2(inward(distance), rect.center().y + y), align, text, font, color);
    };
    text(17.0, -16.0, format!("Lap {number}"), semibold(13.5), color);
    text(17.0, 9.0, format!("{:.0}", value_at(&trace.speed, at)), condensed(32.0), p.ink);
    text(70.0, 14.0, "km/h".into(), body(12.5), p.muted);
    let gear = match trace.gear[(at as usize).min(SEGMENTS)] as i32 {
        -1 => "R".to_owned(),
        0 => "N".to_owned(),
        gear => gear.to_string(),
    };
    text(116.0, -16.0, "Gear".into(), body(12.5), p.muted);
    text(116.0, 9.0, gear, condensed(32.0), p.ink);

    // Pedály jsou vodorovné pruhy u středu lišty, u obou aut rostou směrem ven.
    let room = rect.width() - 160.0 - 14.0;
    if room < 40.0 {
        return;
    }
    let inner = inward(rect.width() - 12.0);
    for (y, name, values, fill) in [(-15.0, "Throttle", &trace.gas, p.gain), (13.0, "Brake", &trace.brake, p.loss)] {
        let align = if side < 0.0 { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
        painter.text(pos2(inner, rect.center().y + y - 4.0), align, name, body(12.0), p.muted);
        let track = |part: f32| {
            let y = rect.center().y + y + 8.0;
            Rect::from_two_pos(pos2(inner, y - 3.0), pos2(inner + side * room.min(86.0) * part, y + 3.0))
        };
        painter.rect_filled(track(1.0), 0.0, p.line);
        painter.rect_filled(track(value_at(values, at).clamp(0.0, 1.0)), 0.0, fill);
    }
}

/// Lišta pod 3D pohledem.
pub fn toolbar(ui: &mut Ui, duel: &mut Duel, session: &mut Session, layout: &mut super::Split) {
    ui.horizontal_centered(|ui| {
        duel.controls(ui, session);
        if *layout != super::Split::Charts {
            ui.add_space(8.0);
            duel.camera_choice(ui);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            controls::choices(ui, layout, &super::Split::ALL);
        });
    });
}
