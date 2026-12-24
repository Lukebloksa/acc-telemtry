use std::collections::BTreeMap;

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::frame::Sample;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LapKind {
    Normal,
    /// Zajížděcí kolo z boxů nebo první kolo závodu.
    OutLap,
    /// Kolo zakončené v boxech.
    InLap,
    /// Nahrála se jen část kola.
    Incomplete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LapInfo {
    pub id: String,
    pub recorded_at: DateTime<Local>,
    pub car: String,
    pub track: String,
    pub session: i32,
    pub lap_number: i32,
    pub lap_time_ms: i32,
    /// `false`: hra čas kola nedala a je dopočítaný z posledního vzorku.
    pub time_from_game: bool,
    pub is_valid: bool,
    pub kind: LapKind,
    pub is_demo: bool,
    pub air_temperature: f32,
    pub road_temperature: f32,
    pub rain_tyres: bool,
    pub track_status: String,
    pub game_version: String,
    pub shared_memory_version: String,
}

impl LapInfo {
    /// Smí se kolo použít pro porovnání a rady?
    pub fn is_usable(&self) -> bool {
        self.is_valid && self.kind == LapKind::Normal && self.time_from_game
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lap {
    pub info: LapInfo,
    /// Sloupce stejné délky, klíče jsou v [`channel`].
    pub channels: BTreeMap<String, Vec<f32>>,
}

/// Názvy uložených hodnot. Jsou součástí souborů s koly, proto se nesmí měnit.
pub mod channel {
    pub const TIME_MS: &str = "timeMs";
    pub const POSITION: &str = "position";
    pub const X: &str = "x";
    /// Výška. Kola nahraná před verzí 0.2 ji nemají.
    pub const Y: &str = "y";
    pub const Z: &str = "z";
    pub const SPEED: &str = "speedKmh";
    pub const GAS: &str = "gas";
    pub const BRAKE: &str = "brake";
    pub const STEER: &str = "steer";
    pub const GEAR: &str = "gear";
}

type Getter = fn(&Sample) -> f32;

pub(crate) const CHANNELS: &[(&str, Getter)] = &[
    (channel::TIME_MS, |s| s.lap_time_ms as f32),
    (channel::POSITION, |s| s.position),
    (channel::X, |s| s.x),
    (channel::Y, |s| s.y),
    (channel::Z, |s| s.z),
    (channel::SPEED, |s| s.speed_kmh),
    (channel::GAS, |s| s.gas),
    (channel::BRAKE, |s| s.brake),
    ("clutch", |s| s.clutch),
    (channel::STEER, |s| s.steer),
    (channel::GEAR, |s| s.gear as f32),
    ("rpm", |s| s.rpm as f32),
    ("gX", |s| s.acceleration[0]),
    ("gY", |s| s.acceleration[1]),
    ("gZ", |s| s.acceleration[2]),
    ("tc", |s| s.tc),
    ("abs", |s| s.abs),
    ("tcInAction", |s| s.tc_in_action as f32),
    ("absInAction", |s| s.abs_in_action as f32),
    ("fuel", |s| s.fuel),
    ("tyrePressureFL", |s| s.tyre_pressure[0]),
    ("tyrePressureFR", |s| s.tyre_pressure[1]),
    ("tyrePressureRL", |s| s.tyre_pressure[2]),
    ("tyrePressureRR", |s| s.tyre_pressure[3]),
    ("tyreTemperatureFL", |s| s.tyre_temperature[0]),
    ("tyreTemperatureFR", |s| s.tyre_temperature[1]),
    ("tyreTemperatureRL", |s| s.tyre_temperature[2]),
    ("tyreTemperatureRR", |s| s.tyre_temperature[3]),
    ("brakeTemperatureFL", |s| s.brake_temperature[0]),
    ("brakeTemperatureFR", |s| s.brake_temperature[1]),
    ("brakeTemperatureRL", |s| s.brake_temperature[2]),
    ("brakeTemperatureRR", |s| s.brake_temperature[3]),
];
