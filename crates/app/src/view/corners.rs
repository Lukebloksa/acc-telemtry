use acc_telemetrie_core::{compare::Trace, corners::CornerFacts};
use eframe::egui::{Align2, Grid, RichText, Role, ScrollArea, Sense, Stroke, Ui, WidgetInfo, vec2};

use crate::{
    format::signed_seconds,
    session::{Comparison, CornerResult, Session},
    theme::{body, condensed, palette, semibold},
};

const ROW_HEIGHT: f32 = 28.0;
/// S méně koly se nedá říct, jestli se chyba opakuje.
const MIN_LAPS_FOR_REPEATS: usize = 3;

/// Vrátí `true`, když si člověk vybral zatáčku, aby se souboj v ní hned pustil.
pub fn show(ui: &mut Ui, session: &mut Session) -> bool {
    let Some(comparison) = &session.comparison else { return false };
    let p = palette(ui);
    ui.heading("Corners by time lost");

    let mut order: Vec<usize> = (0..comparison.corners.len()).collect();
    order.sort_by(|&a, &b| comparison.corners[b].loss.total_cmp(&comparison.corners[a].loss));
    let largest = comparison.corners.iter().map(|c| c.loss.abs()).fold(0.01, f32::max);
    let selected = session.view.corner;
    let mut clicked = None;

    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if order.is_empty() {
            ui.colored_label(p.muted, "No corners found in these laps.");
        }
        for index in order {
            let result = &comparison.corners[index];
            if row(ui, result, largest, selected == Some(index)) {
                clicked = Some(index);
            }
            if selected == Some(index) {
                details(ui, comparison, result);
            }
        }
    });
    let Some(index) = clicked else { return false };
    session.toggle_corner(index);
    session.view.corner.is_some()
}

fn row(ui: &mut Ui, result: &CornerResult, largest: f32, selected: bool) -> bool {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let name = result.corner.name.as_str();
    response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, selected, name));
    let painter = ui.painter();
    if selected || response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 0.0, p.line.gamma_multiply(if selected { 0.8 } else { 0.45 }));
    }
    painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.line));

    let color = p.of_loss(result.loss, 0.005);
    let font = if selected { semibold(15.0) } else { body(15.0) };
    painter.text(rect.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, name, font, p.ink);
    let text = signed_seconds(result.loss, 2);
    painter.text(rect.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, text, condensed(17.0), color);
    // Pruh jde od čísla doleva a jeho délka odpovídá ztrátě.
    let full = (rect.width() - 230.0).max(20.0);
    let right = rect.right() - 58.0;
    let bar = eframe::egui::Rect::from_x_y_ranges(
        right - full * result.loss.abs() / largest..=right,
        rect.center().y - 3.0..=rect.center().y + 3.0,
    );
    painter.rect_filled(bar, 0.0, color);
    response.clicked()
}

fn details(ui: &mut Ui, comparison: &Comparison, result: &CornerResult) {
    let p = palette(ui);
    let (mine, reference) = (&*comparison.mine_trace, &*comparison.reference_trace);
    ui.add_space(6.0);
    ui.indent("details", |ui| {
        Grid::new("facts").num_columns(3).spacing([18.0, 4.0]).show(ui, |ui| {
            ui.label("");
            ui.colored_label(p.mine, format!("Lap {}", comparison.mine.lap_number));
            ui.colored_label(p.reference, format!("Lap {}", comparison.reference.lap_number));
            ui.end_row();
            let mut line = |name: &str, value: &dyn Fn(&Trace, &CornerFacts) -> String| {
                ui.colored_label(p.muted, name);
                ui.label(value(mine, &result.mine));
                ui.label(value(reference, &result.reference));
                ui.end_row();
            };
            line("Braking point", &|t, f| f.braking.map_or("no braking".into(), |i| format!("{:.0} m", t.metres(i))));
            line("Minimum speed", &|t, f| format!("{:.0} km/h", t.speed[f.slowest]));
            line("Full throttle", &|t, f| f.full_throttle.map_or("never".into(), |i| format!("{:.0} m", t.metres(i))));
        });
        let text = if comparison.compared_laps < MIN_LAPS_FOR_REPEATS {
            "Not enough valid laps to tell if this repeats.".to_owned()
        } else {
            format!("You lose time here in {} of {} valid laps.", result.repeated, comparison.compared_laps)
        };
        ui.label(RichText::new(text).font(body(14.0)).color(p.muted));
    });
    ui.add_space(8.0);
}
