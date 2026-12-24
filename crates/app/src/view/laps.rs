use acc_telemetrie_core::lap::{LapInfo, LapKind};
use eframe::egui::{
    Align, Color32, FontId, Label, Layout, Response, RichText, Role, ScrollArea, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, vec2,
};

use crate::{
    format::{lap_time, signed_seconds},
    session::Session,
    theme::{body, condensed, palette},
};

const ROW_HEIGHT: f32 = 30.0;
const CHOICE_WIDTH: f32 = 30.0;

pub fn show(ui: &mut Ui, session: &mut Session) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        ui.heading("Laps");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_sized([CHOICE_WIDTH, 16.0], label("Ref".into(), body(13.0), p.reference));
            ui.add_sized([CHOICE_WIDTH, 16.0], label("Mine".into(), body(13.0), p.mine));
        });
    });

    let best = session.best_time_ms();
    let laps = session.laps.clone();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for lap in &laps {
            row(ui, session, lap, best);
        }
        if session.damaged > 0 {
            ui.add_space(8.0);
            ui.colored_label(p.muted, format!("{} lap file(s) could not be read.", session.damaged));
        }
    });
}

fn row(ui: &mut Ui, session: &mut Session, lap: &LapInfo, best: Option<i32>) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));
    let selectable = session.can_compare(lap);
    let ink = if selectable { p.ink } else { p.muted };

    let mut row =
        ui.new_child(UiBuilder::new().id_salt(&lap.id).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    let ui = &mut row;
    ui.spacing_mut().item_spacing.x = 8.0;
    ui.add_sized([22.0, ROW_HEIGHT], label(lap.lap_number.to_string(), condensed(17.0), p.muted));
    ui.label(RichText::new(lap_time(lap.lap_time_ms)).font(condensed(18.0)).color(ink)).on_hover_ui(|ui| {
        ui.label(details(lap));
    });
    ui.label(RichText::new(note(lap, best)).font(body(13.0)).color(p.muted));

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if !selectable {
            return;
        }
        let number = lap.lap_number;
        if choice(ui, session.is_reference(lap), p.reference, &format!("Compare with lap {number}")).clicked() {
            session.pick_reference(&lap.id);
        }
        if choice(ui, session.is_mine(lap), p.mine, &format!("Use lap {number} as mine")).clicked() {
            session.pick_mine(&lap.id);
        }
    });
}

fn label(text: String, font: FontId, color: Color32) -> Label {
    Label::new(RichText::new(text).font(font).color(color))
}

/// Kulaté tlačítko v barvě kola, vybrané je vyplněné.
fn choice(ui: &mut Ui, selected: bool, color: Color32, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(CHOICE_WIDTH, ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, name));
    let radius = if response.hovered() || response.has_focus() { 8.0 } else { 7.0 };
    let outline = if selected || response.hovered() || response.has_focus() { color } else { palette(ui).road };
    ui.painter().circle_stroke(rect.center(), radius, Stroke::new(2.0, outline));
    if selected {
        ui.painter().circle_filled(rect.center(), 4.0, color);
    }
    response.on_hover_text(name)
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
