use std::sync::Arc;

/// Stav hry. Čísla odpovídají `AC_STATUS` ve sdílené paměti.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameStatus {
    #[default]
    Off,
    Replay,
    Live,
    Pause,
}

impl From<i32> for GameStatus {
    fn from(value: i32) -> Self {
        match value {
            1 => Self::Replay,
            2 => Self::Live,
            3 => Self::Pause,
            _ => Self::Off,
        }
    }
}

/// Co se během jízdy nemění nebo mění jen pomalu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conditions {
    pub car: String,
    pub track: String,
    pub game_version: String,
    pub shared_memory_version: String,
    pub track_status: String,
    pub air_temperature: f32,
    pub road_temperature: f32,
    pub rain_tyres: bool,
}

/// Hodnoty jednoho okamžiku. Čtveřice kol jsou v pořadí levé přední, pravé přední, levé zadní, pravé zadní.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub lap_time_ms: i32,
    pub is_valid_lap: bool,
    pub in_pits: bool,
    /// Pozice na trati, 0 = start, 1 = cíl.
    pub position: f32,
    pub x: f32,
    /// Nadmořská výška v metrech.
    pub y: f32,
    pub z: f32,
    pub speed_kmh: f32,
    pub gas: f32,
    pub brake: f32,
    pub clutch: f32,
    pub steer: f32,
    /// -1 = zpátečka, 0 = neutrál, 1 = první.
    pub gear: i32,
    pub rpm: i32,
    pub acceleration: [f32; 3],
    pub tc: f32,
    pub abs: f32,
    pub tc_in_action: i32,
    pub abs_in_action: i32,
    pub fuel: f32,
    pub tyre_pressure: [f32; 4],
    pub tyre_temperature: [f32; 4],
    pub brake_temperature: [f32; 4],
}

/// Jeden snímek jízdy, nezávisle na tom, jestli přišel ze hry nebo z ukázky.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// Čas zdroje v sekundách. U ukázky běží zrychleně.
    pub time: f64,
    pub status: GameStatus,
    pub session: i32,
    pub session_index: i32,
    pub completed_laps: i32,
    pub last_lap_ms: i32,
    pub conditions: Arc<Conditions>,
    pub sample: Sample,
}
