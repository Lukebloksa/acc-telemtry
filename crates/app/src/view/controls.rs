//! Drobné ovládací prvky společné pro celé okno.

use eframe::egui::{Align2, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

use crate::theme::{body, palette, semibold};

pub const HEIGHT: f32 = 28.0;

/// Řada voleb v jednom rámečku, vybraná je vyplněná.
pub fn choices<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) {
    let p = palette(ui);
    let padding = 11.0;
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, name)| {
            ui.painter().layout_no_wrap((*name).to_owned(), semibold(13.5), p.ink).size().x + 2.0 * padding
        })
        .collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum(), HEIGHT), Sense::hover());
    let mut left = rect.left();
    for ((option, name), width) in options.iter().zip(widths) {
        let cell = eframe::egui::Rect::from_min_size(pos2(left, rect.top()), vec2(width, HEIGHT));
        let response = ui.interact(cell, ui.scope_id().with(("choice", *name)), Sense::click());
        let selected = *option == *value;
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, *name));
        let painter = ui.painter();
        if selected {
            painter.rect_filled(cell, 0.0, p.ink);
        } else if response.hovered() || response.has_focus() {
            painter.rect_filled(cell, 0.0, p.line);
        }
        let color = if selected { p.background } else { p.ink };
        painter.text(cell.center(), Align2::CENTER_CENTER, *name, semibold(13.5), color);
        if left > rect.left() && !selected {
            painter.vline(left, cell.shrink2(vec2(0.0, 7.0)).y_range(), Stroke::new(1.0, p.line));
        }
        if response.clicked() {
            *value = *option;
        }
        left += width;
    }
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, p.edge), StrokeKind::Inside);
}

/// Tlačítko ve stejném stylu jako [`choices`].
pub fn button(ui: &mut Ui, name: &str) -> Response {
    let p = palette(ui);
    let text = ui.painter().layout_no_wrap(name.to_owned(), body(14.0), p.ink);
    let (rect, response) = ui.allocate_exact_size(text.size() * vec2(1.0, 0.0) + vec2(22.0, HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let painter = ui.painter();
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 0.0, p.line);
    }
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, p.edge), StrokeKind::Inside);
    painter.galley(rect.center() - text.size() / 2.0, text, p.ink);
    response
}
