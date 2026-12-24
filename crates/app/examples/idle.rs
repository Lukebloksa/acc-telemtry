//! Dočasné měření: kolikrát se okno v klidu překreslí a proč.
use acc_telemetrie::app::App;
use eframe::egui;
use std::{collections::BTreeMap, time::Instant};
struct Probe { app: App, start: Instant, frames: BTreeMap<u64, u32>, causes: BTreeMap<String, u32>, sizes: Vec<String>, printed: bool }
impl eframe::App for Probe {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        *self.frames.entry(self.start.elapsed().as_secs()).or_default() += 1;
        for c in ui.ctx().repaint_causes() { *self.causes.entry(c.to_string()).or_default() += 1; }
        let s = ui.input(|i| { let v = i.viewport(); format!("inner {:?} outer {:?} mon {:?} ppp {:?}", v.inner_rect, v.outer_rect, v.monitor_size, v.native_pixels_per_point) });
        if self.sizes.last() != Some(&s) { self.sizes.push(s); }
        self.app.ui(ui, frame);
        if self.start.elapsed().as_secs() >= 12 && !self.printed {
            self.printed = true;
            println!("frames/s {:?}\ncauses {:?}\nsizes {} {:?}", self.frames, self.causes, self.sizes.len(), &self.sizes[..self.sizes.len().min(6)]);
            std::process::exit(0);
        }
    }
}
fn main() -> eframe::Result {
    let a: Vec<f32> = std::env::args().skip(1).map(|x| x.parse().unwrap()).collect();
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title("ACC Telemetry").with_inner_size([a[0], a[1]]).with_min_inner_size([a[2], a[3]]), ..Default::default() };
    eframe::run_native("ACC Telemetry", options, Box::new(|cc| Ok(Box::new(Probe { app: App::new(cc, App::data_folder()), start: Instant::now(), frames: Default::default(), causes: Default::default(), sizes: vec![], printed: false }))))
}
