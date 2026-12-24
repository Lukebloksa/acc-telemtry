//! Projde okno bez obrazovky. Se `SCREENSHOTS=složka` navíc uloží obrázky.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use acc_telemetrie::app::App;
use acc_telemetrie_core::{demo::DemoSource, recorder::LapRecorder, source::TelemetrySource, store::LapStore};
use eframe::egui::{self, Theme};
use egui_kittest::{Harness, kittest::Queryable};

fn temporary_folder(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("acc-telemetrie-okno-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    folder
}

fn drive_demo(folder: &Path) {
    let store = LapStore::new(folder.join("laps"));
    let mut source = DemoSource::default();
    let mut recorder = LapRecorder::new(false);
    while !source.is_finished() {
        if let Some(lap) = source.read().unwrap().and_then(|frame| recorder.process(frame)) {
            store.save(&lap).unwrap();
        }
    }
}

fn open(folder: &Path, theme: Theme, size: [f32; 2]) -> Harness<'static, App> {
    let folder = folder.to_owned();
    let mut harness = Harness::builder()
        .with_size(size)
        .with_theme(theme)
        .with_pixels_per_point(if env::var_os("SCREENSHOTS").is_some() { 2.0 } else { 1.0 })
        .build_eframe(move |cc| App::new(&cc.egui_ctx, folder));
    harness.run_steps(4);
    harness
}

fn screenshot(harness: &mut Harness<'_, App>, name: &str) {
    if let Some(folder) = env::var_os("SCREENSHOTS") {
        let image = harness.render().expect("vykreslení");
        image.save(Path::new(&folder).join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn compares_laps_and_opens_a_corner() {
    let folder = temporary_folder("porovnani");
    drive_demo(&folder);
    let mut harness = open(&folder, Theme::Dark, [1360.0, 820.0]);
    harness.get_by_label_contains("Lap 7  2:18.978");
    harness.get_by_label_contains("Lap 6  2:18.035");
    harness.hover_at(egui::pos2(600.0, 300.0));
    harness.run_steps(3);
    screenshot(&mut harness, "cele-kolo-tmave");

    harness.get_by_label("Use lap 2 as mine").click();
    harness.run_steps(3);
    harness.get_by_label_contains("Lap 2  2:21.703");
    harness.get_by_label("Pouhon").click();
    harness.run_steps(3);
    harness.get_by_label("Braking point");
    harness.get_by_label("You lose time here in 4 of 4 valid laps.");
    screenshot(&mut harness, "pouhon-tmave");
    harness.get_by_label("Show full lap").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Braking point").is_none());
    assert!(harness.query_by_label("Use lap 4 as mine").is_none(), "neplatné kolo nejde vybrat");

    let mut small = open(&folder, Theme::Light, [1000.0, 620.0]);
    screenshot(&mut small, "male-svetle");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn starts_empty_and_runs_the_demo() {
    let folder = temporary_folder("prazdne");
    let mut harness = open(&folder, Theme::Light, [1360.0, 820.0]);
    harness.get_by_label("No laps yet");
    screenshot(&mut harness, "prazdne-svetle");
    harness.get_by_label("Try it without the game").click();
    harness.run_steps(3);
    while harness.query_by_label("Demo, made-up driving data").is_none() {
        std::thread::sleep(std::time::Duration::from_millis(50));
        harness.run_steps(1);
    }
    harness.run_steps(3);
    screenshot(&mut harness, "ukazka-svetle");
    harness.get_by_label_contains("Lap 6  2:18.035");
    harness.get_by_label("Back to my laps").click();
    harness.run_steps(3);
    harness.get_by_label("No laps yet");
    fs::remove_dir_all(folder).unwrap();
}
