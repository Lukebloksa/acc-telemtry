//! Ukázková jízda: Mercedes-AMG GT3 na Spa. Tvar trati je skutečný, jízdní data a stopa jsou
//! vymyšlené a výška trati je odhad.

mod line;

use std::{io, sync::Arc, time::Duration};

use serde::Deserialize;

use self::line::{Centre, spline};
use crate::{
    frame::{Conditions, Frame, GameStatus, Sample},
    source::TelemetrySource,
};

const DATA: &str = include_str!("../../assets/ukazka-spa.json");
const FRAMES_PER_SECOND: f64 = 60.0;
/// Po kolika snímcích si ukázka odpočine. Jízda tak běží asi 80krát rychleji.
const FRAMES_PER_TICK: u64 = 80;
/// Kolo, proti kterému se počítá, kde ostatní jedou horší stopou.
const FASTEST_LAP: i32 = 6;
const PIT_LANE: f32 = 0.05;
/// Poslední část po projetí cílem, aby se stihlo uzavřít poslední kolo.
const COOL_DOWN_SECONDS: f64 = 2.0;

#[derive(Deserialize)]
struct Data {
    step_m: f32,
    x: Vec<f32>,
    y: Vec<f32>,
    laps: Vec<Profile>,
}

/// Průběh kola po `step_m` metrech. Rychlost je v desetinách km/h, plyn a brzda v procentech, volant ve stupních.
#[derive(Deserialize)]
struct Profile {
    number: i32,
    speed: Vec<f32>,
    gas: Vec<f32>,
    brake: Vec<f32>,
    steer: Vec<f32>,
    gear: Vec<i32>,
}

struct DemoLap {
    profile: usize,
    /// Stopa kola v každém bodě trati.
    x: Vec<f32>,
    z: Vec<f32>,
    /// Kolikrát je kolo pomalejší než jeho předloha.
    slowdown: f64,
    out_lap: bool,
    in_lap: bool,
    cut_track: bool,
    /// Čas od startu v každém bodě trati, poslední hodnota je čas kola.
    times: Vec<f64>,
}

impl DemoLap {
    fn time_ms(&self) -> i32 {
        self.times.last().map_or(0, |t| (t * 1000.0).round() as i32)
    }
}

pub struct DemoSource {
    data: Data,
    height: Vec<f32>,
    laps: Vec<DemoLap>,
    conditions: Arc<Conditions>,
    lap: usize,
    lap_start: f64,
    frame: u64,
    finished: bool,
}

impl Default for DemoSource {
    fn default() -> Self {
        let data: Data = serde_json::from_str(DATA).expect("ukázková data jsou součástí programu");
        let centre = Centre::new(&data.x, &data.y);
        let racing_line = centre.racing_line();
        let profile_of = |number: i32| data.laps.iter().position(|l| l.number == number).expect("předloha kola");
        let fastest = &data.laps[profile_of(FASTEST_LAP)].speed;
        let height: Vec<f32> = (0..data.x.len()).map(|i| line::height(i as f32 * data.step_m)).collect();
        let height = line::smooth(&height, 12);
        let lap = |number: i32, target_seconds: Option<f64>| {
            let profile = profile_of(number);
            let (x, z) = centre.lap_line(&racing_line, &data.laps[profile].speed, fastest, number);
            let mut times = vec![0.0];
            for speed in &data.laps[profile].speed {
                let metres_per_second = f64::from(*speed) / 36.0;
                times.push(times[times.len() - 1] + f64::from(data.step_m) / metres_per_second);
            }
            let slowdown = target_seconds.map_or(1.0, |t| t / times[times.len() - 1]);
            times.iter_mut().for_each(|t| *t *= slowdown);
            DemoLap { profile, x, z, slowdown, out_lap: false, in_lap: false, cut_track: false, times }
        };
        let laps = vec![
            DemoLap { out_lap: true, ..lap(2, Some(161.306)) },
            lap(2, None),
            lap(3, None),
            DemoLap { cut_track: true, ..lap(5, Some(140.412)) },
            lap(5, None),
            lap(6, None),
            lap(7, None),
            DemoLap { in_lap: true, ..lap(2, Some(167.951)) },
        ];
        let conditions = Arc::new(Conditions {
            car: "mercedes_amg_gt3".into(),
            track: "Spa".into(),
            track_status: "OPTIMUM".into(),
            air_temperature: 22.0,
            road_temperature: 28.0,
            ..Conditions::default()
        });
        Self { data, height, laps, conditions, lap: 0, lap_start: 0.0, frame: 0, finished: false }
    }
}

impl TelemetrySource for DemoSource {
    fn read(&mut self) -> io::Result<Option<Frame>> {
        let time = self.frame as f64 / FRAMES_PER_SECOND;
        self.frame += 1;
        while let Some(lap) = self.laps.get(self.lap)
            && time - self.lap_start >= lap.times[lap.times.len() - 1]
        {
            self.lap_start += lap.times[lap.times.len() - 1];
            self.lap += 1;
        }
        let in_lap_time = time - self.lap_start;
        self.finished = self.lap == self.laps.len() && in_lap_time > COOL_DOWN_SECONDS;

        let last_lap_ms = self.lap.checked_sub(1).map_or(i32::MAX, |i| self.laps[i].time_ms());
        Ok(Some(Frame {
            time,
            status: GameStatus::Live,
            completed_laps: self.lap as i32,
            last_lap_ms,
            conditions: self.conditions.clone(),
            sample: self.sample(in_lap_time),
            ..Frame::default()
        }))
    }

    fn is_connected(&self) -> bool {
        true
    }

    fn is_finished(&self) -> bool {
        self.finished
    }

    fn interval(&self) -> Duration {
        if self.frame.is_multiple_of(FRAMES_PER_TICK) { Duration::from_millis(16) } else { Duration::ZERO }
    }
}

impl DemoSource {
    fn sample(&self, time: f64) -> Sample {
        let lap = &self.laps[self.lap.min(self.laps.len() - 1)];
        let profile = &self.data.laps[lap.profile];
        let points = profile.speed.len();

        let next = lap.times.partition_point(|t| *t <= time).clamp(1, points);
        let i = next - 1;
        let part = ((time - lap.times[i]) / (lap.times[next] - lap.times[i])).clamp(0.0, 1.0) as f32;
        let mix = |values: &[f32]| values[i] + (values[next % points] - values[i]) * part;

        let position = (i as f32 + part) / points as f32;
        let speed_kmh = mix(&profile.speed) / 10.0 / lap.slowdown as f32;
        let gas = mix(&profile.gas) / 100.0;
        let brake = mix(&profile.brake) / 100.0;
        let steer_degrees = mix(&profile.steer);
        let gear = profile.gear[i];

        let ahead = profile.speed[next % points] - profile.speed[i];
        let speed_ms = speed_kmh / 3.6;
        let braking_g = ahead / 36.0 * speed_ms / self.data.step_m / 9.81;
        let traction_control = if gear <= 3 && (0.3..0.95).contains(&gas) { 0.4 } else { 0.0 };
        let abs = if brake > 0.85 { 0.5 } else { 0.0 };
        let warm_up = (self.frame as f32 / 20_000.0).min(1.0);
        let wheels = |front: f32, rear: f32| [front, front + 0.1, rear, rear + 0.1];

        Sample {
            lap_time_ms: (time * 1000.0) as i32,
            is_valid_lap: !(lap.cut_track && position > 0.36),
            in_pits: (lap.out_lap && position < PIT_LANE) || (lap.in_lap && position > 1.0 - PIT_LANE),
            position,
            x: spline(&lap.x, i, part),
            y: spline(&self.height, i, part),
            z: spline(&lap.z, i, part),
            speed_kmh,
            gas,
            brake,
            clutch: 0.0,
            // Volant Mercedesu má v ukázce rozsah 270 stupňů na každou stranu.
            steer: steer_degrees / 270.0,
            gear,
            rpm: (3000.0 + 4300.0 * (speed_kmh / (45.0 + 38.0 * gear as f32)).min(1.0)) as i32,
            acceleration: [speed_ms * speed_ms * steer_degrees / 90_000.0, 0.0, braking_g],
            tc: traction_control,
            abs,
            tc_in_action: i32::from(traction_control > 0.0),
            abs_in_action: i32::from(abs > 0.0),
            fuel: 60.0 - self.frame as f32 / 60.0 / 140.0 * 3.4,
            tyre_pressure: wheels(25.2 + 1.8 * warm_up, 25.0 + 1.7 * warm_up),
            tyre_temperature: wheels(68.0 + 18.0 * warm_up, 66.0 + 17.0 * warm_up),
            brake_temperature: wheels(320.0 + 260.0 * brake, 260.0 + 180.0 * brake),
        }
    }
}
