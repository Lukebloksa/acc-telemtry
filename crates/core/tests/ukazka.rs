use std::{fs, time::Duration};

use acc_telemetrie_core::{
    compare::{Trace, time_loss},
    corners::{corner_loss, find_corners},
    demo::DemoSource,
    lap::{LapKind, channel},
    recorder::LapRecorder,
    service::RecordingService,
    source::TelemetrySource,
    store::LapStore,
};

fn temporary_store(name: &str) -> LapStore {
    let folder = std::env::temp_dir().join(format!("acc-telemetrie-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    LapStore::new(folder)
}

#[test]
fn demo_goes_through_the_whole_recording() {
    let store = temporary_store("ukazka");
    let service = RecordingService::start(DemoSource::default(), store.clone(), true, || {});
    while !service.live().finished {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(service.live().save_error, None);

    let mut laps = store.list().unwrap().laps;
    laps.reverse();
    let seen: Vec<_> = laps.iter().map(|l| (l.lap_number, l.kind, l.is_valid)).collect();
    use LapKind::*;
    assert_eq!(
        seen,
        [
            (1, OutLap, true),
            (2, Normal, true),
            (3, Normal, true),
            (4, Normal, false),
            (5, Normal, true),
            (6, Normal, true),
            (7, Normal, true),
            (8, InLap, true),
        ]
    );
    assert_eq!(laps[0].lap_time_ms, 161_306);
    assert!(laps.iter().all(|l| l.time_from_game && l.is_demo && l.track == "Spa"));

    let lap = store.load(&laps[1].id).unwrap();
    assert_eq!(lap.info, laps[1]);
    let position = &lap.channels[channel::POSITION];
    assert!(position.len() > 8000);
    assert!(position.windows(2).all(|w| w[1] >= w[0]));

    store.clear().unwrap();
    assert!(store.list().unwrap().laps.is_empty());
    fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn damaged_files_are_skipped_and_counted() {
    let store = temporary_store("poskozene");
    assert_eq!(store.list().unwrap().laps.len(), 0);
    fs::create_dir_all(store.folder()).unwrap();
    fs::write(store.folder().join("a.acclap"), b"neco jineho nez kolo").unwrap();
    fs::write(store.folder().join("b.acclap"), b"ACC").unwrap();
    fs::write(store.folder().join("poznamka.txt"), b"nase").unwrap();
    assert_eq!(store.list().unwrap().damaged, 2);
    store.clear().unwrap();
    assert!(store.folder().join("poznamka.txt").exists());
    fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn demo_laps_compare_like_a_real_session() {
    let mut source = DemoSource::default();
    let mut recorder = LapRecorder::new(true);
    let mut laps = Vec::new();
    while !source.is_finished() {
        laps.extend(source.read().unwrap().and_then(|frame| recorder.process(frame)));
    }
    let traces: Vec<_> = laps.iter().filter(|l| l.info.is_usable()).map(|l| Trace::new(l).unwrap()).collect();
    assert_eq!(traces.len(), 5);

    let fastest = traces.iter().min_by(|a, b| a.lap_time().total_cmp(&b.lap_time())).unwrap();
    assert!((fastest.length_m - 7010.0).abs() < 20.0, "{}", fastest.length_m);
    let corners = find_corners(fastest, "Spa");
    let names: Vec<_> = corners.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "La Source",
            "Eau Rouge / Raidillon",
            "Les Combes",
            "Malmedy",
            "Bruxelles",
            "Turn 9",
            "Pouhon",
            "Fagnes",
            "Campus",
            "Stavelot",
            "Blanchimont",
            "Bus Stop"
        ]
    );
    for trace in &traces {
        let loss = time_loss(trace, fastest);
        let sum: f32 = corners.iter().map(|c| corner_loss(&loss, c)).sum();
        assert!((sum - (trace.lap_time() - fastest.lap_time())).abs() < 0.001);
        println!(
            "{:.3} {:?}",
            trace.lap_time(),
            corners.iter().map(|c| (c.name.as_str(), corner_loss(&loss, c))).collect::<Vec<_>>()
        );
    }
}
