pub mod charts;
pub mod controls;
pub mod corners;
pub mod duel;
pub mod laps;
pub mod map;

/// Co je uprostřed okna.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Scene,
    Both,
    Charts,
}

impl Split {
    pub const ALL: [(Self, &'static str); 3] = [(Self::Scene, "3D"), (Self::Both, "Both"), (Self::Charts, "Charts")];
}
