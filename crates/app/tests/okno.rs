//! Projde okno bez obrazovky. Se `SCREENSHOTS=složka` navíc uloží obrázky.

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

use acc_telemetrie::app::App;
use acc_telemetrie_core::{demo::DemoSource, recorder::LapRecorder, source::TelemetrySource, store::LapStore};
use eframe::egui::Theme;
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};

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
        .wgpu()
        .with_pixels_per_point(if env::var_os("SCREENSHOTS").is_some() { 2.0 } else { 1.0 })
        .build_eframe(move |cc| App::new(cc, folder));
    harness.run_steps(4);
    harness
}

fn screenshot(harness: &mut Harness<'_, App>, name: &str) {
    if let Some(folder) = env::var_os("SCREENSHOTS") {
        let image = harness.render().expect("vykreslení");
        image.save(Path::new(&folder).join(format!("{name}.png"))).unwrap();
    }
}

/// Trať se staví na pozadí, tak na ni počkáme.
fn wait_for(harness: &mut Harness<'_, App>, label: &str) {
    for _ in 0..1200 {
        if harness.query_by_label(label).is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
        harness.run_steps(1);
    }
    screenshot(harness, "chyba");
    panic!("„{label}“ se neobjevilo");
}

const SCENE: &str = "3D view of both laps";

#[test]
fn compares_two_laps() {
    let folder = temporary_folder("porovnani");
    drive_demo(&folder);

    let mut harness = open(&folder, Theme::Dark, [1440.0, 860.0]);
    wait_for(&mut harness, SCENE);
    screenshot(&mut harness, "cele-kolo-tmave");

    harness.get_by_label("My lap: Lap 7  2:18.978").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Choose lap 4").is_some_and(|n| n.accesskit_node().is_disabled()));
    screenshot(&mut harness, "vyber-kola");
    harness.get_by_label("Choose lap 2").click();
    harness.run_steps(3);
    harness.get_by_label("My lap: Lap 2  2:21.703");

    harness.get_by_label("Pouhon").click();
    harness.run_steps(40);
    harness.get_by_label("Braking point");
    harness.get_by_label("You lose time here in 4 of 4 valid laps.");
    // Vybraná zatáčka se rovnou přehrává.
    harness.get_by_label("Pause").click();
    harness.run_steps(2);
    harness.get_by_label("Play");
    screenshot(&mut harness, "pouhon-tmave");
    harness.get_by_label("Show full lap").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Braking point").is_none());

    for (camera, name) in [("Heli", "heli"), ("Trackside", "kamera-u-trati"), ("Whole track", "cela-trat")] {
        harness.get_by_label(camera).click();
        harness.run_steps(3);
        screenshot(&mut harness, name);
    }
    harness.get_by_label("Charts").click();
    harness.run_steps(3);
    assert!(harness.query_by_label(SCENE).is_none());
    screenshot(&mut harness, "jen-grafy");
    harness.get_by_label("3D").click();
    harness.run_steps(3);
    harness.get_by_label(SCENE);
    assert!(harness.query_by_label("Show full lap").is_none());
    screenshot(&mut harness, "jen-3d");

    let mut small = open(&folder, Theme::Light, [1120.0, 620.0]);
    wait_for(&mut small, SCENE);
    screenshot(&mut small, "male-svetle");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn starts_empty_and_runs_the_demo() {
    let folder = temporary_folder("prazdne");
    let mut harness = open(&folder, Theme::Light, [1440.0, 860.0]);
    harness.get_by_label("No laps yet");
    screenshot(&mut harness, "prazdne-svetle");
    harness.get_by_label("Try it without the game").click();
    harness.run_steps(3);
    wait_for(&mut harness, "Demo, made-up driving data");
    wait_for(&mut harness, SCENE);
    harness.get_by_label("Compared with: Lap 6  2:18.035");
    harness.get_by_label("Pouhon").click();
    harness.run_steps(90);
    screenshot(&mut harness, "ukazka-svetle");
    harness.get_by_label("Back to my laps").click();
    harness.run_steps(3);
    harness.get_by_label("No laps yet");
    fs::remove_dir_all(folder).unwrap();
}
