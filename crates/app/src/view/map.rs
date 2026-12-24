use acc_telemetrie_core::compare::{SEGMENTS, Trace};
use eframe::egui::{Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::{
    format::signed_seconds,
    session::{Comparison, View},
    theme::{Palette, body, palette, semibold},
};

/// Při jaké ztrátě v milisekundách na metr je barva nejsytější.
const FULL_COLOR_LOSS: f32 = 1.2;
/// Menší rozdíly se nebarví, je to jen šum.
const MIN_COLOR_LOSS: f32 = 0.15;
const STEP: usize = 4;
const LABELS: usize = 3;
const MIN_LABEL_LOSS: f32 = 0.05;

pub fn show(ui: &mut Ui, comparison: &Comparison, view: &mut View, height: f32) {
    let p = palette(ui);
    let (response, painter) = ui.allocate_painter(vec2(ui.available_width(), height), Sense::click_and_drag());
    // Vpravo je víc místa, popisky zatáček začínají u trati a míří doprava.
    let track_area = Rect::from_min_max(response.rect.min + vec2(18.0, 18.0), response.rect.max - vec2(54.0, 18.0));
    let Some(points) = project(&comparison.reference_trace, track_area) else {
        let text = "These laps have no track position data";
        painter.text(response.rect.center(), Align2::CENTER_CENTER, text, body(14.0), p.muted);
        return;
    };

    painter.add(Shape::closed_line(points.iter().copied().step_by(STEP).collect(), Stroke::new(7.0, p.road)));
    for i in (0..SEGMENTS).step_by(STEP) {
        let loss = comparison.local_loss[i + STEP / 2];
        if loss.abs() > MIN_COLOR_LOSS {
            let (from, to) = (points[i], points[(i + STEP).min(SEGMENTS)]);
            let color = loss_color(p, loss);
            painter.line_segment([from, to], Stroke::new(7.0, color));
            // Kolečko zaplní mezeru, která by v ostré zatáčce zůstala mezi dílky.
            painter.circle_filled(to, 3.5, color);
        }
    }

    // Vybraný úsek z grafů.
    if view.range != (0..=SEGMENTS) {
        let part = points[view.range.clone()].iter().copied().step_by(STEP).collect();
        painter.add(Shape::line(part, Stroke::new(1.5, p.ink)));
    }

    // Čára startu kolmo na trať.
    let along = (points[STEP * 2] - points[0]).normalized();
    let across = vec2(-along.y, along.x) * 9.0;
    painter.line_segment([points[0] - across, points[0] + across], Stroke::new(3.0, p.ink));

    labels(&painter, response.rect, comparison, &points, p);

    if let Some(pointer) = response.interact_pointer_pos() {
        let nearest = points
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance_sq(pointer).total_cmp(&b.distance_sq(pointer)));
        if let Some((i, point)) = nearest
            && point.distance(pointer) < 60.0
        {
            view.position = i as f32;
        }
    }
    let at = comparison.positions(view).map(|at| points[(at.round() as usize).min(SEGMENTS)]);
    painter.circle(at[1], 6.0, p.reference, Stroke::new(2.0, p.background));
    painter.circle(at[0], 6.0, p.mine, Stroke::new(2.0, p.background));
}

fn loss_color(p: &Palette, loss: f32) -> Color32 {
    let strength = (loss.abs() / FULL_COLOR_LOSS).min(1.0);
    p.road.lerp_to_gamma(if loss > 0.0 { p.loss } else { p.gain }, 0.25 + 0.75 * strength)
}

/// Souřadnice ze hry zmenšené do okna se zachováním tvaru. `None`, když v kole souřadnice nejsou.
fn project(trace: &Trace, rect: Rect) -> Option<Vec<Pos2>> {
    let bounds =
        |values: &[f32]| values.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(*v), high.max(*v)));
    let ((x0, x1), (z0, z1)) = (bounds(&trace.x), bounds(&trace.z));
    if x1 - x0 < 1.0 || z1 - z0 < 1.0 {
        return None;
    }
    let scale = (rect.width() / (x1 - x0)).min(rect.height() / (z1 - z0));
    let center = pos2((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    let to_screen = |(x, z): (&f32, &f32)| rect.center() + vec2(x - center.x, center.y - z) * scale;
    Some(trace.x.iter().zip(&trace.z).map(to_screen).collect())
}

/// Jména zatáček, kde se ztrácí nejvíc. Popisek jde směrem ven z trati a nesmí překrýt jiný.
fn labels(painter: &eframe::egui::Painter, area: Rect, comparison: &Comparison, points: &[Pos2], p: &Palette) {
    let mut worst: Vec<_> = comparison.corners.iter().filter(|c| c.loss > MIN_LABEL_LOSS).collect();
    worst.sort_by(|a, b| b.loss.total_cmp(&a.loss));
    let track: Vec<Pos2> = points.iter().copied().step_by(STEP * 2).collect();
    let mut taken: Vec<Rect> = Vec::new();
    for result in worst.into_iter().take(LABELS) {
        let name = painter.layout_no_wrap(result.corner.name.clone(), semibold(13.0), p.ink);
        let loss = painter.layout_no_wrap(format!("{} s", signed_seconds(result.loss, 2)), body(13.0), p.loss);
        let size = vec2(name.size().x.max(loss.size().x), name.size().y + loss.size().y);
        let apex = points[result.corner.apex];

        // Ze všech míst kolem zatáčky to, které zakrývá nejmíň trati a jiných popisků.
        let spots = (1..=4).flat_map(|ring| {
            (0..16).map(move |i| {
                let angle = i as f32 * std::f32::consts::TAU / 16.0;
                let distance = ring as f32 * 12.0;
                let offset = vec2(angle.cos() * (size.x / 2.0 + distance), angle.sin() * (size.y / 2.0 + distance));
                (Rect::from_center_size(apex + offset, size), distance)
            })
        });
        let cost = |(rect, distance): &(Rect, f32)| {
            let covered = track.iter().filter(|t| rect.expand(5.0).contains(**t)).count() as f32;
            let overlaps = taken.iter().any(|t| t.intersects(rect.expand(3.0))) || !area.contains_rect(*rect);
            covered * 60.0 + distance + if overlaps { 10_000.0 } else { 0.0 }
        };
        let Some((rect, _)) = spots.min_by(|a, b| cost(a).total_cmp(&cost(b))) else { continue };
        painter.galley(rect.min, name.clone(), p.ink);
        painter.galley(rect.min + vec2(0.0, name.size().y), loss, p.loss);
        taken.push(rect);
    }
}
