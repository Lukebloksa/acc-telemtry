use std::sync::Arc;

use chrono::Local;

use crate::{
    frame::{Conditions, Frame, GameStatus, Sample},
    lap::{CHANNELS, Lap, LapInfo, LapKind},
};

const RACE_SESSION: i32 = 2;
/// Hra nemusí v jednom okamžiku přepnout počet kol, stopky i čas posledního kola, proto chvíli čekáme.
const SETTLE_SECONDS: f64 = 1.0;
const TIME_DROP_MS: i32 = 1000;
const MIN_LAP_MS: i32 = 5000;
const MAX_POSITION_JUMP: f32 = 0.05;
/// Pojistka, kdyby auto stálo na trati celé hodiny: asi 30 minut.
const MAX_SAMPLES: usize = 64 * 60 * 30;

/// Skládá snímky do kol.
#[derive(Default)]
pub struct LapRecorder {
    is_demo: bool,
    current: Option<Buffer>,
    /// Dokončené kolo, které čeká, až se hodnoty ve hře ustálí, a čas, od kdy čeká.
    pending: Option<(Buffer, f64)>,
    last: Option<Frame>,
}

impl LapRecorder {
    pub fn new(is_demo: bool) -> Self {
        Self { is_demo, ..Self::default() }
    }

    /// Zpracuje snímek a vrátí kolo, pokud se jím některé uzavřelo.
    pub fn process(&mut self, frame: Frame) -> Option<Lap> {
        match frame.status {
            GameStatus::Live => {}
            GameStatus::Off => return self.stop(),
            // V pauze a v záznamu jen čekáme, rozjeté kolo zůstává.
            GameStatus::Pause | GameStatus::Replay => return None,
        }

        let mut finished = None;
        if self.last.as_ref().is_some_and(|last| is_new_session(last, &frame)) {
            finished = self.stop();
        }

        if let Some(last) = &self.last {
            let time_dropped = frame.sample.lap_time_ms < last.sample.lap_time_ms - TIME_DROP_MS;
            let lap_counted = frame.completed_laps > last.completed_laps;
            if self.pending.is_some() {
                // Stopky se vynulovaly až po započtení kola. Vzorky mezitím patřily ještě starému kolu.
                if time_dropped {
                    self.current = None;
                }
            } else if time_dropped || lap_counted {
                self.pending = self.current.take().map(|buffer| (buffer, frame.time));
            }
        }

        self.current.get_or_insert_with(|| Buffer::new(&frame)).add(&frame);
        let settled = self.pending.as_ref().is_some_and(|(_, since)| frame.time - since >= SETTLE_SECONDS);
        self.last = Some(frame);
        if settled {
            finished = self.finish_pending();
        }
        finished
    }

    /// Vrátí právě dokončené kolo a zahodí rozjeté. Volat, když hra skončí nebo se odpojí.
    pub fn stop(&mut self) -> Option<Lap> {
        let lap = self.finish_pending();
        self.current = None;
        self.last = None;
        lap
    }

    fn finish_pending(&mut self) -> Option<Lap> {
        let (buffer, _) = self.pending.take()?;
        let last = self.last.as_ref()?;
        // Počet kol se mohl zvednout až po vynulování stopek.
        if let Some(current) = &mut self.current {
            current.laps_at_start = last.completed_laps;
        }
        let counted = last.completed_laps > buffer.laps_at_start;
        buffer.into_lap(last.last_lap_ms, counted, self.is_demo)
    }
}

fn is_new_session(last: &Frame, frame: &Frame) -> bool {
    frame.session != last.session
        || frame.session_index != last.session_index
        || frame.completed_laps < last.completed_laps
        || frame.conditions.car != last.conditions.car
        || frame.conditions.track != last.conditions.track
}

struct Buffer {
    laps_at_start: i32,
    session: i32,
    conditions: Arc<Conditions>,
    samples: Vec<Sample>,
}

impl Buffer {
    fn new(frame: &Frame) -> Self {
        Self {
            laps_at_start: frame.completed_laps,
            session: frame.session,
            conditions: frame.conditions.clone(),
            samples: Vec::new(),
        }
    }

    fn add(&mut self, frame: &Frame) {
        if self.samples.len() < MAX_SAMPLES {
            self.samples.push(frame.sample);
            self.conditions = frame.conditions.clone();
        }
    }

    /// Pozice na trati se může přehodit o pár snímků jindy než stopky, okraje proto ořízneme.
    fn trimmed(&self) -> &[Sample] {
        let Some(end_time) = self.samples.last().map(|s| s.lap_time_ms) else { return &[] };
        let from = self.samples.iter().take_while(|s| s.position > 0.9 && s.lap_time_ms < 2000).count();
        let rest = &self.samples[from..];
        let cut = rest.iter().rev().take_while(|s| s.position < 0.1 && s.lap_time_ms > end_time - 2000).count();
        &rest[..rest.len() - cut]
    }

    fn into_lap(self, last_lap_ms: i32, counted: bool, is_demo: bool) -> Option<Lap> {
        let samples = self.trimmed();
        let (first, end) = (samples.first()?, samples.last()?);
        if end.lap_time_ms - first.lap_time_ms < MIN_LAP_MS {
            return None;
        }

        let complete = first.position < 0.03
            && end.position > 0.97
            && samples.windows(2).all(|w| (w[1].position - w[0].position).abs() < MAX_POSITION_JUMP);
        // Stopky se vynulovaly uprostřed kola a hra kolo nezapočítala: návrat do boxů nebo restart.
        if !counted && !complete {
            return None;
        }

        let (first_half, second_half) = samples.split_at(samples.len() / 2);
        let kind = if first_half.iter().any(|s| s.in_pits) {
            LapKind::OutLap
        } else if second_half.iter().any(|s| s.in_pits) {
            LapKind::InLap
        } else if self.session == RACE_SESSION && self.laps_at_start == 0 {
            LapKind::OutLap
        } else if complete {
            LapKind::Normal
        } else {
            LapKind::Incomplete
        };

        // V první vteřině může být platnost ještě z minulého kola. Skutečné porušení trvá i potom.
        let is_valid = samples.iter().all(|s| s.is_valid_lap || s.lap_time_ms < TIME_DROP_MS);
        let time_from_game = last_lap_ms.abs_diff(end.lap_time_ms) < TIME_DROP_MS as u32;
        let recorded_at = Local::now();
        let lap_number = self.laps_at_start + 1;

        let info = LapInfo {
            id: format!("{}-{lap_number}", recorded_at.format("%Y%m%d-%H%M%S-%3f")),
            recorded_at,
            car: self.conditions.car.clone(),
            track: self.conditions.track.clone(),
            session: self.session,
            lap_number,
            lap_time_ms: if time_from_game { last_lap_ms } else { end.lap_time_ms },
            time_from_game,
            is_valid,
            kind,
            is_demo,
            air_temperature: self.conditions.air_temperature,
            road_temperature: self.conditions.road_temperature,
            rain_tyres: self.conditions.rain_tyres,
            track_status: self.conditions.track_status.clone(),
            game_version: self.conditions.game_version.clone(),
            shared_memory_version: self.conditions.shared_memory_version.clone(),
        };
        let channels =
            CHANNELS.iter().map(|(name, get)| (name.to_string(), samples.iter().map(get).collect())).collect();
        Some(Lap { info, channels })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lap::channel;

    /// Zjednodušená hra: jedno kolo trvá 100 s, 20 snímků za sekundu.
    struct Game {
        recorder: LapRecorder,
        frame: Frame,
        laps: Vec<Lap>,
    }

    const LAP_MS: i32 = 100_000;

    impl Game {
        fn new() -> Self {
            let mut frame = Frame { status: GameStatus::Live, last_lap_ms: i32::MAX, ..Frame::default() };
            frame.sample.is_valid_lap = true;
            Self { recorder: LapRecorder::default(), frame, laps: Vec::new() }
        }

        fn send(&mut self) {
            self.laps.extend(self.recorder.process(self.frame.clone()));
            self.frame.time += 0.05;
        }

        /// Jede od stopek `from` do `to` a cestou může snímky upravit.
        fn drive(&mut self, from: i32, to: i32, change: impl Fn(&mut Frame)) {
            for ms in (from..to).step_by(50) {
                self.frame.sample.lap_time_ms = ms;
                self.frame.sample.position = ms as f32 / LAP_MS as f32;
                let original = self.frame.sample;
                change(&mut self.frame);
                self.send();
                self.frame.sample.is_valid_lap = original.is_valid_lap;
                self.frame.sample.in_pits = original.in_pits;
            }
        }

        fn cross_line(&mut self) {
            self.frame.completed_laps += 1;
            self.frame.last_lap_ms = LAP_MS;
        }

        fn settle(&mut self) {
            self.drive(0, 1500, |_| {});
        }
    }

    #[test]
    fn records_a_clean_lap_with_time_from_game() {
        let mut game = Game::new();
        game.drive(0, LAP_MS, |_| {});
        game.cross_line();
        game.settle();
        let [lap] = &game.laps[..] else { panic!("{} kol", game.laps.len()) };
        assert!(lap.info.is_usable());
        assert_eq!((lap.info.lap_number, lap.info.lap_time_ms), (1, LAP_MS));
        assert_eq!(lap.channels[channel::TIME_MS].len(), 2000);
    }

    #[test]
    fn marks_invalid_out_and_in_laps() {
        let mut game = Game::new();
        game.drive(0, LAP_MS, |f| f.sample.in_pits = f.sample.position < 0.05);
        game.cross_line();
        game.drive(0, LAP_MS, |f| f.sample.is_valid_lap = f.sample.position < 0.5);
        game.cross_line();
        game.drive(0, LAP_MS, |f| f.sample.in_pits = f.sample.position > 0.95);
        game.cross_line();
        game.settle();
        let seen: Vec<_> = game.laps.iter().map(|l| (l.info.kind, l.info.is_valid)).collect();
        assert_eq!(seen, [(LapKind::OutLap, true), (LapKind::Normal, false), (LapKind::InLap, true)]);
        assert!(game.laps.iter().all(|l| !l.info.is_usable()));
    }

    #[test]
    fn validity_left_over_from_previous_lap_is_ignored() {
        let mut game = Game::new();
        game.drive(0, LAP_MS, |f| f.sample.is_valid_lap = f.sample.lap_time_ms > 200);
        game.cross_line();
        game.settle();
        assert!(game.laps[0].info.is_valid);
    }

    #[test]
    fn survives_values_switching_at_different_moments() {
        // Nejdřív se započítá kolo, stopky a pozice se vynulují až o tři snímky později.
        let mut late_clock = Game::new();
        late_clock.drive(0, LAP_MS - 150, |_| {});
        late_clock.cross_line();
        late_clock.drive(LAP_MS - 150, LAP_MS, |_| {});
        late_clock.drive(0, LAP_MS, |_| {});
        late_clock.cross_line();
        late_clock.settle();

        // Stopky se vynulují první, počet kol a poslední čas přijdou až za půl sekundy.
        let mut late_count = Game::new();
        for _ in 0..2 {
            late_count.drive(500, LAP_MS, |_| {});
            late_count.drive(0, 500, |_| {});
            late_count.cross_line();
        }
        late_count.drive(500, 2000, |_| {});

        for game in [late_clock, late_count] {
            assert_eq!(game.laps.iter().map(|l| l.info.lap_number).collect::<Vec<_>>(), [1, 2]);
            assert!(game.laps.iter().all(|l| l.info.is_usable()));
        }
    }

    #[test]
    fn restart_or_return_to_pits_drops_unfinished_lap() {
        let mut game = Game::new();
        game.drive(0, LAP_MS / 2, |_| {});
        game.drive(0, LAP_MS, |_| {});
        game.cross_line();
        game.settle();
        assert_eq!(game.laps.len(), 1);
        assert!(game.laps[0].info.is_usable());
    }

    #[test]
    fn started_in_the_middle_of_a_lap_is_incomplete() {
        let mut game = Game::new();
        game.drive(LAP_MS / 2, LAP_MS, |_| {});
        game.cross_line();
        game.settle();
        assert_eq!(game.laps[0].info.kind, LapKind::Incomplete);
    }

    #[test]
    fn missing_game_time_falls_back_to_measured_and_is_not_used() {
        let mut game = Game::new();
        game.drive(0, LAP_MS, |_| {});
        game.cross_line();
        game.frame.last_lap_ms = i32::MAX;
        game.settle();
        let info = &game.laps[0].info;
        assert_eq!(info.lap_time_ms, LAP_MS - 50);
        assert!(!info.time_from_game && !info.is_usable());
    }

    #[test]
    fn pause_keeps_the_lap_and_quitting_saves_the_finished_one() {
        let mut game = Game::new();
        game.drive(0, LAP_MS / 2, |_| {});
        game.frame.status = GameStatus::Pause;
        game.send();
        game.frame.time += 600.0;
        game.frame.status = GameStatus::Live;
        game.drive(LAP_MS / 2, LAP_MS, |_| {});
        game.cross_line();
        game.drive(0, 200, |_| {});
        assert!(game.laps.is_empty());
        game.frame.status = GameStatus::Off;
        game.send();
        assert_eq!(game.laps.len(), 1);
        assert!(game.laps[0].info.is_usable());
    }

    #[test]
    fn first_race_lap_is_not_compared() {
        let mut game = Game::new();
        game.frame.session = RACE_SESSION;
        game.drive(0, LAP_MS, |_| {});
        game.cross_line();
        game.drive(0, LAP_MS, |_| {});
        game.cross_line();
        game.settle();
        assert_eq!(game.laps[0].info.kind, LapKind::OutLap);
        assert_eq!(game.laps[1].info.kind, LapKind::Normal);
    }
}
