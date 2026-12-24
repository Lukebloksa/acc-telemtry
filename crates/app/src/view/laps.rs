//! Výběr dvou kol, která se porovnávají.

use acc_telemetrie_core::lap::{LapInfo, LapKind};
use eframe::egui::{
    Align2, Color32, Popup, Response, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

use crate::{
    format::{lap_time, signed_seconds},
    session::Session,
    theme::{Palette, body, condensed, palette, semibold},
};

const ROW_HEIGHT: f32 = 32.0;
const LIST_WIDTH: f32 = 292.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Mine,
    Reference,
}

/// Tlačítko v barvě auta, po kliknutí rozbalí seznam kol.
pub fn picker(ui: &mut Ui, session: &mut Session, side: Side) {
    let p = palette(ui);
    let Some(comparison) = &session.comparison else { return };
    let (lap, color, role) = match side {
        Side::Mine => (&comparison.mine, p.mine, "My lap"),
        Side::Reference => (&comparison.reference, p.reference, "Compared with"),
    };
    let title = format!("Lap {}  {}", lap.lap_number, lap_time(lap.lap_time_ms));
    let text = ui.painter().layout_no_wrap(title.clone(), condensed(20.0), p.ink);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 48.0, 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("{role}: {title}")));
    let painter = ui.painter();
    let active = response.hovered()
        || response.has_focus()
        || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
    painter.rect_filled(rect, 0.0, if active { p.line } else { p.background });
    painter.rect_filled(rect.with_max_x(rect.left() + 5.0), 0.0, color);
    painter.galley(rect.left_center() + vec2(15.0, -text.size().y / 2.0), text, p.ink);
    arrow(painter, rect.right_center() - vec2(15.0, 0.0), p.muted);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, p.edge), StrokeKind::Inside);
    let response = response.on_hover_text(role);
    Popup::menu(&response).width(LIST_WIDTH).show(|ui| list(ui, session, side));
}

fn arrow(painter: &eframe::egui::Painter, center: eframe::egui::Pos2, color: Color32) {
    let points = [vec2(-4.5, -2.5), vec2(4.5, -2.5), vec2(0.0, 3.0)].map(|v| center + v).to_vec();
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

fn list(ui: &mut Ui, session: &mut Session, side: Side) {
    let p = palette(ui);
    let best = session.best_time_ms();
    let laps = session.laps.clone();
    ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        ui.set_width(LIST_WIDTH);
        ui.spacing_mut().item_spacing.y = 0.0;
        for lap in &laps {
            if row(ui, session, lap, best, side, p).clicked() {
                match side {
                    Side::Mine => session.pick_mine(&lap.id),
                    Side::Reference => session.pick_reference(&lap.id),
                }
                ui.close();
            }
        }
        if session.damaged > 0 {
            ui.add_space(8.0);
            ui.colored_label(p.muted, format!("{} lap file(s) could not be read.", session.damaged));
        }
    });
}

fn row(ui: &mut Ui, session: &Session, lap: &LapInfo, best: Option<i32>, side: Side, p: &Palette) -> Response {
    let selectable = session.can_compare(lap);
    let sense = if selectable { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
    let selected = match side {
        Side::Mine => session.is_mine(lap),
        Side::Reference => session.is_reference(lap),
    };
    let time = lap_time(lap.lap_time_ms);
    response.widget_info(|| {
        WidgetInfo::selected(Role::MenuItemRadio, selectable, selected, format!("Choose lap {}", lap.lap_number))
    });
    let painter = ui.painter();
    if selected || (selectable && (response.hovered() || response.has_focus())) {
        painter.rect_filled(rect, 0.0, p.line.gamma_multiply(if selected { 1.0 } else { 0.5 }));
    }
    // Barevný proužek ukazuje, které kolo je teď které auto.
    let owner = if session.is_mine(lap) {
        Some(p.mine)
    } else if session.is_reference(lap) {
        Some(p.reference)
    } else {
        None
    };
    if let Some(color) = owner {
        painter.rect_filled(rect.with_max_x(rect.left() + 5.0), 0.0, color);
    }
    let ink = if selectable { p.ink } else { p.muted };
    let y = rect.center().y;
    painter.text(pos2(rect.left() + 34.0, y), Align2::RIGHT_CENTER, lap.lap_number, semibold(14.0), p.muted);
    painter.text(pos2(rect.left() + 50.0, y), Align2::LEFT_CENTER, time, condensed(18.0), ink);
    painter.text(pos2(rect.right() - 12.0, y), Align2::RIGHT_CENTER, note(lap, best), body(14.0), p.muted);
    response.on_hover_text(details(lap))
}

fn note(lap: &LapInfo, best: Option<i32>) -> String {
    match lap.kind {
        LapKind::OutLap => "out lap".into(),
        LapKind::InLap => "in lap".into(),
        LapKind::Incomplete => "incomplete".into(),
        LapKind::Normal if !lap.is_valid => "invalid".into(),
        LapKind::Normal if !lap.time_from_game => "no game time".into(),
        LapKind::Normal => match best {
            Some(best) if best < lap.lap_time_ms => signed_seconds((lap.lap_time_ms - best) as f32 / 1000.0, 3),
            _ => "best".into(),
        },
    }
}

fn details(lap: &LapInfo) -> String {
    let tyres = if lap.rain_tyres { "wet tyres" } else { "dry tyres" };
    let track = if lap.track_status.is_empty() { "unknown" } else { &lap.track_status };
    format!(
        "{}\nAir {:.0} °C, track {:.0} °C\nTrack state: {}, {tyres}",
        lap.recorded_at.format("%Y-%m-%d %H:%M"),
        lap.air_temperature,
        lap.road_temperature,
        track.to_lowercase(),
    )
}
