use std::ops::RangeInclusive;

use acc_telemetrie_core::compare::{SEGMENTS, Trace};
use eframe::egui::{
    Align, Align2, Color32, Layout, Mesh, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, pos2, remap, vec2,
};

use crate::{
    format::signed_seconds,
    session::{Comparison, Session},
    theme::{Palette, body, palette, semibold},
};

const AXIS_WIDTH: f32 = 42.0;
const TITLE_HEIGHT: f32 = 20.0;
/// Nejmenší úsek, na který jde graf přiblížit.
const MIN_RANGE: usize = 60;

type Column = fn(&Trace) -> &[f32];

struct Chart {
    name: &'static str,
    unit: &'static str,
    column: Column,
    scale: f32,
    axis: Axis,
    /// Podíl výšky okna.
    height: f32,
}

enum Axis {
    /// Podle dat, zaokrouhleno na násobky.
    Fit(f32),
    /// Od nuly do sta.
    Percent,
    /// Stejně na obě strany od nuly.
    Symmetric(f32),
}

const LOSS_HEIGHT: f32 = 1.2;
const CHARTS: &[Chart] = &[
    Chart { name: "Speed", unit: "km/h", column: |t| &t.speed, scale: 1.0, axis: Axis::Fit(50.0), height: 2.2 },
    Chart { name: "Throttle", unit: "%", column: |t| &t.gas, scale: 100.0, axis: Axis::Percent, height: 1.0 },
    Chart { name: "Brake", unit: "%", column: |t| &t.brake, scale: 100.0, axis: Axis::Percent, height: 1.0 },
    Chart { name: "Steering", unit: "%", column: |t| &t.steer, scale: 100.0, axis: Axis::Symmetric(10.0), height: 1.0 },
];

pub fn show(ui: &mut Ui, session: &mut Session) {
    let Some(comparison) = &session.comparison else { return };
    let p = palette(ui);
    let view = &mut session.view;

    ui.horizontal(|ui| {
        let title = match view.corner {
            Some(i) => comparison.corners[i].corner.name.as_str(),
            None if view.range == (0..=SEGMENTS) => "Full lap",
            None => "Selected section",
        };
        ui.heading(title);
        ui.colored_label(p.muted, position_text(comparison, view.cursor, view.corner.is_none()));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if view.range != (0..=SEGMENTS) && ui.button("Show full lap").clicked() {
                view.show_all();
            }
            ui.label(RichText::new("Scroll to zoom, drag to move").font(body(13.0)).color(p.muted));
        });
    });

    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let total: f32 = LOSS_HEIGHT + CHARTS.iter().map(|c| c.height).sum::<f32>();
    let axis_label = 18.0;
    let unit = (response.rect.height() - axis_label) / total;
    let plot_x = response.rect.left() + AXIS_WIDTH..=response.rect.right() - 4.0;

    if let Some(pointer) = response.hover_pos() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        let factor = zoom * (scroll * 0.003).exp();
        let part = ((pointer.x - plot_x.start()) / (plot_x.end() - plot_x.start())).clamp(0.0, 1.0);
        if (factor - 1.0).abs() > 0.001 {
            view.range = zoomed(&view.range, part, factor);
            view.corner = None;
        }
        let length = (view.range.end() - view.range.start()) as f32;
        view.cursor = (*view.range.start() as f32 + part * length).round() as usize;
    }
    if response.dragged() && view.range != (0..=SEGMENTS) {
        let length = view.range.end() - view.range.start();
        let shift = -response.drag_delta().x / (plot_x.end() - plot_x.start()) * length as f32;
        // Zbytek po zaokrouhlení si pamatujeme, jinak by se při pomalém tažení graf nehnul.
        let id = response.id.with("shift");
        let shift = shift + ui.data(|d| d.get_temp::<f32>(id).unwrap_or(0.0));
        ui.data_mut(|d| d.insert_temp(id, shift.fract()));
        let start = (*view.range.start() as i64 + shift.trunc() as i64).clamp(0, (SEGMENTS - length) as i64) as usize;
        if start != *view.range.start() {
            view.range = start..=start + length;
            view.corner = None;
        }
    }

    let mut top = response.rect.top();
    let mut plot = |height: f32| {
        let rect = Rect::from_x_y_ranges(plot_x.clone(), top + TITLE_HEIGHT..=top + height * unit - 8.0);
        top += height * unit;
        Plot { painter: &painter, rect, range: view.range.clone(), cursor: view.cursor, p }
    };
    loss_chart(&plot(LOSS_HEIGHT), comparison);
    for chart in CHARTS {
        value_chart(&plot(chart.height), chart, comparison);
    }
    distance_axis(&painter, &response.rect, &plot_x, comparison, &view.range, p);
}

fn position_text(comparison: &Comparison, cursor: usize, with_corner: bool) -> String {
    let metres = comparison.reference_trace.metres(cursor);
    let corner = comparison.corners.iter().find(|c| (c.corner.start..=c.corner.end).contains(&cursor));
    match corner {
        Some(c) if with_corner => format!("{metres:.0} m, {}", c.corner.name),
        _ => format!("{metres:.0} m"),
    }
}

/// Přiblíží nebo oddálí tak, aby místo pod myší zůstalo na místě.
fn zoomed(range: &RangeInclusive<usize>, part: f32, factor: f32) -> RangeInclusive<usize> {
    let length = (range.end() - range.start()) as f32;
    let anchor = *range.start() as f32 + part * length;
    let new_length = (length / factor).clamp(MIN_RANGE as f32, SEGMENTS as f32);
    let start = (anchor - part * new_length).clamp(0.0, SEGMENTS as f32 - new_length).round() as usize;
    start..=(start + new_length.round() as usize).min(SEGMENTS)
}

struct Plot<'a> {
    painter: &'a Painter,
    rect: Rect,
    range: RangeInclusive<usize>,
    cursor: usize,
    p: &'static Palette,
}

impl Plot<'_> {
    fn x(&self, index: usize) -> f32 {
        let range = *self.range.start() as f32..=*self.range.end() as f32;
        remap(index as f32, range, self.rect.x_range())
    }

    fn points(&self, values: &[f32], scale: f32, axis: &RangeInclusive<f32>) -> Vec<Pos2> {
        self.range
            .clone()
            .map(|i| pos2(self.x(i), remap(values[i] * scale, axis.clone(), self.rect.bottom()..=self.rect.top())))
            .collect()
    }

    fn grid(&self, axis: &RangeInclusive<f32>, ticks: &[f32], decimals: usize) {
        for &tick in ticks {
            let y = remap(tick, axis.clone(), self.rect.bottom()..=self.rect.top());
            self.painter.hline(self.rect.x_range(), y, Stroke::new(1.0, self.p.line));
            let text = format!("{tick:.decimals$}").replace('-', "\u{2212}");
            let place = pos2(self.rect.left() - 6.0, y);
            self.painter.text(place, Align2::RIGHT_CENTER, text, body(12.0), self.p.muted);
        }
    }

    fn cursor_line(&self) {
        if self.range.contains(&self.cursor) {
            let y = self.rect.top() - 2.0..=self.rect.bottom() + 8.0;
            self.painter.vline(self.x(self.cursor), y, Stroke::new(1.0, self.p.ink));
        }
    }

    /// Název vlevo a hodnoty pod ukazatelem vpravo, každá v barvě svého kola.
    fn title(&self, name: &str, values: &[(String, Color32)], unit: &str) {
        let y = self.rect.top() - TITLE_HEIGHT / 2.0 - 1.0;
        self.painter.text(pos2(self.rect.left(), y), Align2::LEFT_CENTER, name, semibold(14.0), self.p.ink);
        let mut right = self.rect.right();
        let unit = [(unit.to_owned(), self.p.muted)];
        for (text, color) in unit.iter().chain(values.iter().rev()) {
            let rect = self.painter.text(pos2(right, y), Align2::RIGHT_CENTER, text, semibold(14.0), *color);
            right = rect.left() - 12.0;
        }
    }

    /// Výplň mezi dvěma křivkami. Barvu každého dílku určí rozdíl hodnot.
    fn fill_between(&self, a: &[Pos2], b: &[Pos2], color: impl Fn(f32) -> Color32) {
        let mut mesh = Mesh::default();
        for (a, b) in a.windows(2).zip(b.windows(2)) {
            let below = (a[0].y - b[0].y + a[1].y - b[1].y) / 2.0;
            if below.abs() < 0.3 {
                continue;
            }
            let color = color(below);
            let first = mesh.vertices.len() as u32;
            for point in [a[0], a[1], b[1], b[0]] {
                mesh.colored_vertex(point, color);
            }
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
        self.painter.add(Shape::mesh(mesh));
    }
}

fn loss_chart(plot: &Plot, comparison: &Comparison) {
    let p = plot.p;
    let (low, high) = bounds(&comparison.loss[plot.range.clone()], 1.0);
    let step = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0].into_iter().find(|s| (high - low) / s <= 3.0).unwrap_or(10.0);
    let bottom = (low / step).floor() * step;
    let axis = bottom..=((high / step).ceil() * step).max(bottom + step);
    plot.grid(&axis, &ticks(&axis, step), 1);
    let line = plot.points(&comparison.loss, 1.0, &axis);
    // Barva ukazuje, co se změnilo od začátku zobrazeného úseku.
    let start = line[0].y;
    let base: Vec<Pos2> = line.iter().map(|point| pos2(point.x, start)).collect();
    plot.fill_between(&line, &base, |below| if below < 0.0 { p.loss } else { p.gain }.gamma_multiply(0.22));
    plot.painter.add(Shape::line(line, Stroke::new(2.0, p.ink)));
    plot.cursor_line();
    let loss = comparison.loss[plot.cursor];
    let color = if loss > 0.0005 {
        p.loss
    } else if loss < -0.0005 {
        p.gain
    } else {
        p.muted
    };
    plot.title("Time lost", &[(signed_seconds(loss, 3), color)], "s");
}

fn value_chart(plot: &Plot, chart: &Chart, comparison: &Comparison) {
    let p = plot.p;
    let mine = (chart.column)(&comparison.mine_trace);
    let reference = (chart.column)(&comparison.reference_trace);
    let (axis, step) = match chart.axis {
        Axis::Percent => (-3.0..=103.0, 50.0),
        Axis::Fit(step) => {
            let (a, b) =
                (bounds(&mine[plot.range.clone()], chart.scale), bounds(&reference[plot.range.clone()], chart.scale));
            let (low, high) = (a.0.min(b.0), a.1.max(b.1));
            ((low / step).floor() * step..=(high / step).ceil() * step, step)
        }
        Axis::Symmetric(step) => {
            let (a, b) =
                (bounds(&mine[plot.range.clone()], chart.scale), bounds(&reference[plot.range.clone()], chart.scale));
            let most = a.0.abs().max(a.1.abs()).max(b.0.abs()).max(b.1.abs());
            let most = (most / step).ceil().max(1.0) * step;
            (-most..=most, most)
        }
    };
    plot.grid(&axis, &ticks(&axis, step), 0);
    let mine_line = plot.points(mine, chart.scale, &axis);
    let reference_line = plot.points(reference, chart.scale, &axis);
    if chart.name == "Speed" {
        // Níž znamená pomaleji.
        let color = |below: f32| if below > 0.0 { p.loss } else { p.gain }.gamma_multiply(0.38);
        plot.fill_between(&mine_line, &reference_line, color);
    }
    plot.painter.add(Shape::line(reference_line, Stroke::new(2.0, p.reference)));
    plot.painter.add(Shape::line(mine_line, Stroke::new(2.0, p.mine)));
    plot.cursor_line();
    let text = |values: &[f32]| {
        let value = (values[plot.cursor] * chart.scale).round() as i32;
        value.to_string().replace('-', "\u{2212}")
    };
    plot.title(chart.name, &[(text(mine), p.mine), (text(reference), p.reference)], chart.unit);
}

fn distance_axis(
    painter: &Painter,
    area: &Rect,
    plot_x: &RangeInclusive<f32>,
    comparison: &Comparison,
    range: &RangeInclusive<usize>,
    p: &Palette,
) {
    let trace = &comparison.reference_trace;
    let metres = trace.metres(*range.start())..=trace.metres(*range.end());
    let length = metres.end() - metres.start();
    let most_ticks = (plot_x.end() - plot_x.start()) / 70.0;
    let step = [50.0, 100.0, 200.0, 500.0, 1000.0].into_iter().find(|s| length / s <= most_ticks).unwrap_or(2000.0);
    for tick in ticks(&metres, step) {
        let x = remap(tick, metres.clone(), plot_x.clone());
        let anchor = if x < plot_x.start() + 20.0 {
            Align2::LEFT_BOTTOM
        } else if x > plot_x.end() - 30.0 {
            Align2::RIGHT_BOTTOM
        } else {
            Align2::CENTER_BOTTOM
        };
        painter.text(pos2(x, area.bottom()) - vec2(0.0, 1.0), anchor, format!("{tick:.0} m"), body(12.0), p.muted);
    }
}

fn bounds(values: &[f32], scale: f32) -> (f32, f32) {
    values.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v * scale), high.max(v * scale)))
}

/// Násobky kroku uvnitř osy.
fn ticks(axis: &RangeInclusive<f32>, step: f32) -> Vec<f32> {
    let first = (axis.start() / step - 0.001).ceil() as i32;
    let last = (axis.end() / step + 0.001).floor() as i32;
    (first..=last).map(|i| i as f32 * step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_point_under_the_mouse_and_stays_on_the_lap() {
        let near = zoomed(&(0..=SEGMENTS), 0.5, 4.0);
        assert_eq!(near, SEGMENTS * 3 / 8..=SEGMENTS * 5 / 8);
        assert_eq!(zoomed(&near, 0.0, 0.01), 0..=SEGMENTS);
        let closest = zoomed(&(0..=SEGMENTS), 1.0, 1e6);
        assert_eq!(closest, SEGMENTS - MIN_RANGE..=SEGMENTS);
    }

    #[test]
    fn ticks_are_multiples_inside_the_axis() {
        assert_eq!(ticks(&(-3.0..=103.0), 50.0), [0.0, 50.0, 100.0]);
        assert_eq!(ticks(&(-0.5..=1.0), 0.5), [-0.5, 0.0, 0.5, 1.0]);
    }
}
