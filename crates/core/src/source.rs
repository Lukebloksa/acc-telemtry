use std::{io, time::Duration};

use crate::frame::Frame;

/// Odkud se berou snímky: ze hry, nebo z ukázky.
pub trait TelemetrySource: Send {
    /// Nový snímek, nebo `None`, když od minula nic nepřibylo.
    fn read(&mut self) -> io::Result<Option<Frame>>;

    /// U hry `false` znamená, že ACC neběží.
    fn is_connected(&self) -> bool;

    /// Zdroj už nic dalšího nevrátí (skončila ukázka).
    fn is_finished(&self) -> bool {
        false
    }

    /// Jak dlouho počkat před dalším čtením.
    fn interval(&self) -> Duration;
}
