//! Porovnání dvou kol podle pozice na trati, ne podle času.

use crate::lap::{Lap, channel};

/// Na kolik stejných úseků se trať dělí. Na Spa vychází jeden asi na 3,5 metru.
pub const SEGMENTS: usize = 2000;
/// Přes kolik metrů se průměruje místní ztráta, aby barvy na mapě neposkakovaly.
const LOSS_WINDOW_M: f32 = 80.0;

/// Kolo přepočítané na pevná místa trati. Každý sloupec má `SEGMENTS + 1` hodnot od startu do cíle.
#[derive(Clone, Debug)]
pub struct Trace {
    /// Sekundy od startu.
    pub time: Vec<f32>,
    pub speed: Vec<f32>,
    pub gas: Vec<f32>,
    pub brake: Vec<f32>,
    pub steer: Vec<f32>,
    pub gear: Vec<f32>,
    pub x: Vec<f32>,
    /// Výška trati. U starších kol jsou tu nuly.
    pub y: Vec<f32>,
    pub z: Vec<f32>,
    /// Délka kola v metrech spočítaná z rychlosti a času.
    pub length_m: f32,
}

impl Trace {
    /// `None`, když v kole chybí potřebná data.
    pub fn new(lap: &Lap) -> Option<Self> {
        let get = |name: &str| lap.channels.get(name);
        let position = get(channel::POSITION)?;
        let time_ms = get(channel::TIME_MS)?;

        // Jen vzorky, kde auto postoupilo dopředu, ať je pozice rostoucí.
        let mut forward: Vec<usize> = Vec::with_capacity(position.len());
        for (i, &p) in position.iter().enumerate() {
            if p > 0.0 && p < 1.0 && forward.last().is_none_or(|&last| p > position[last]) {
                forward.push(i);
            }
        }
        if forward.len() < 2 {
            return None;
        }

        let resample = |name: &str, step: bool| -> Option<Vec<f32>> {
            let values = get(name)?;
            Some(interpolate(&forward, position, values, step))
        };

        // Kolo začíná časem nula a končí časem kola, ať součet ztrát přesně sedí na výsledný čas.
        let mut positions = vec![0.0];
        let mut times = vec![0.0];
        for &i in &forward {
            let seconds = time_ms[i] / 1000.0;
            if seconds > times[times.len() - 1] {
                positions.push(position[i]);
                times.push(seconds);
            }
        }
        positions.push(1.0);
        times.push((lap.info.lap_time_ms as f32 / 1000.0).max(times[times.len() - 1]));
        let all: Vec<usize> = (0..positions.len()).collect();
        let time = interpolate(&all, &positions, &times, false);

        let speed = resample(channel::SPEED, false)?;
        let length_m =
            (0..SEGMENTS).map(|i| (speed[i] + speed[i + 1]) / 2.0 / 3.6 * (time[i + 1] - time[i])).sum::<f32>();
        Some(Self {
            time,
            speed,
            gas: resample(channel::GAS, false)?,
            brake: resample(channel::BRAKE, false)?,
            steer: resample(channel::STEER, false)?,
            gear: resample(channel::GEAR, true)?,
            x: resample(channel::X, false)?,
            y: resample(channel::Y, false).unwrap_or_else(|| vec![0.0; SEGMENTS + 1]),
            z: resample(channel::Z, false)?,
            length_m,
        })
    }

    pub fn lap_time(&self) -> f32 {
        self.time[SEGMENTS]
    }

    /// Čas od startu v místě `at`, které může ležet i mezi dvěma body.
    pub fn time_at(&self, at: f32) -> f32 {
        value_at(&self.time, at)
    }

    /// Kde bylo auto `seconds` od startu. Opak [`Self::time_at`].
    pub fn index_at(&self, seconds: f32) -> f32 {
        let next = self.time.partition_point(|t| *t <= seconds);
        if next == 0 {
            return 0.0;
        }
        let Some(after) = self.time.get(next) else { return SEGMENTS as f32 };
        let before = self.time[next - 1];
        (next - 1) as f32 + (seconds - before) / (after - before)
    }

    /// Kolik metrů od startu leží bod `index`.
    pub fn metres(&self, index: usize) -> f32 {
        index as f32 / SEGMENTS as f32 * self.length_m
    }
}

/// Hodnota sloupce z [`Trace`] v místě `at`, mezi body úměrně.
pub fn value_at(values: &[f32], at: f32) -> f32 {
    let at = at.clamp(0.0, (values.len() - 1) as f32);
    let i = (at as usize).min(values.len() - 2);
    values[i] + (values[i + 1] - values[i]) * (at - i as f32)
}

/// Přepočítá hodnoty na pevná místa trati. `step` bere poslední známou hodnotu, hodí se pro kvalt.
fn interpolate(indices: &[usize], position: &[f32], values: &[f32], step: bool) -> Vec<f32> {
    let mut next = 0;
    (0..=SEGMENTS)
        .map(|segment| {
            let target = segment as f32 / SEGMENTS as f32;
            while next < indices.len() && position[indices[next]] < target {
                next += 1;
            }
            if next == 0 {
                return values[indices[0]];
            }
            let a = indices[next - 1];
            let Some(&b) = indices.get(next) else { return values[a] };
            if step {
                return if position[b] == target { values[b] } else { values[a] };
            }
            let part = (target - position[a]) / (position[b] - position[a]);
            values[a] + (values[b] - values[a]) * part
        })
        .collect()
}

/// Průběžná ztráta v sekundách. Kladná čísla znamenají, že `mine` je pozadu za `reference`.
pub fn time_loss(mine: &Trace, reference: &Trace) -> Vec<f32> {
    mine.time.iter().zip(&reference.time).map(|(a, b)| a - b).collect()
}

/// Kolik milisekund se v daném místě ztrácí na jednom metru. Záporná čísla jsou zisk.
pub fn local_loss(loss: &[f32], length_m: f32) -> Vec<f32> {
    let metres = length_m / SEGMENTS as f32;
    let half = ((LOSS_WINDOW_M / metres / 2.0).round() as usize).max(1);
    (0..loss.len())
        .map(|i| {
            let (from, to) = (i.saturating_sub(half), (i + half).min(loss.len() - 1));
            (loss[to] - loss[from]) * 1000.0 / ((to - from) as f32 * metres)
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use chrono::Local;

    use super::*;
    use crate::lap::{LapInfo, LapKind};

    /// Kolo s rychlostí danou funkcí pozice, vzorkované 60krát za sekundu.
    pub fn lap(length_m: f32, speed_kmh: impl Fn(f32) -> f32) -> Lap {
        let mut channels: BTreeMap<String, Vec<f32>> = BTreeMap::new();
        let (mut metres, mut seconds) = (0.0, 0.0);
        while metres < length_m {
            let speed = speed_kmh(metres / length_m);
            for (name, value) in [
                (channel::TIME_MS, seconds * 1000.0),
                (channel::POSITION, metres / length_m),
                (channel::SPEED, speed),
                (channel::GEAR, if metres < length_m / 2.0 { 2.0 } else { 3.0 }),
            ] {
                channels.entry(name.into()).or_default().push(value);
            }
            for name in [channel::GAS, channel::BRAKE, channel::STEER, channel::X, channel::Z] {
                channels.entry(name.into()).or_default().push(0.0);
            }
            metres += speed / 3.6 / 60.0;
            seconds += 1.0 / 60.0;
        }
        let info = LapInfo {
            id: "test".into(),
            recorded_at: Local::now(),
            car: String::new(),
            track: String::new(),
            session: 0,
            lap_number: 1,
            lap_time_ms: (seconds * 1000.0) as i32,
            time_from_game: true,
            is_valid: true,
            kind: LapKind::Normal,
            is_demo: false,
            air_temperature: 0.0,
            road_temperature: 0.0,
            rain_tyres: false,
            track_status: String::new(),
            game_version: String::new(),
            shared_memory_version: String::new(),
        };
        Lap { info, channels }
    }

    #[test]
    fn total_loss_equals_difference_of_lap_times() {
        let slow = lap(4000.0, |_| 144.0);
        let fast = lap(4000.0, |p| if p < 0.5 { 144.0 } else { 160.0 });
        let (a, b) = (Trace::new(&slow).unwrap(), Trace::new(&fast).unwrap());
        assert!((a.length_m - 4000.0).abs() < 10.0);
        let loss = time_loss(&a, &b);
        let difference = (slow.info.lap_time_ms - fast.info.lap_time_ms) as f32 / 1000.0;
        assert!((loss[SEGMENTS] - difference).abs() < 0.001);
        assert!(loss[SEGMENTS / 2].abs() < 0.02, "v první půlce jedou stejně");

        // 1/40 s na metr proti 1/44,4 s na metr je ztráta 2,5 ms na metr.
        let local = local_loss(&loss, b.length_m);
        assert!(local[SEGMENTS / 4].abs() < 0.2);
        assert!((local[SEGMENTS * 3 / 4] - 2.5).abs() < 0.2);
    }

    #[test]
    fn time_and_place_convert_both_ways() {
        let trace = Trace::new(&lap(4000.0, |p| 120.0 + 60.0 * p)).unwrap();
        for at in [0.0, 0.4, 700.25, 1999.9] {
            assert!((trace.index_at(trace.time_at(at)) - at).abs() < 0.05);
        }
        assert_eq!(trace.index_at(-1.0), 0.0);
        assert_eq!(trace.index_at(1e6), SEGMENTS as f32);
    }

    #[test]
    fn gear_is_never_a_fraction() {
        let trace = Trace::new(&lap(4000.0, |_| 144.0)).unwrap();
        assert!(trace.gear.iter().all(|g| *g == 2.0 || *g == 3.0));
    }

    #[test]
    fn going_backwards_or_standing_does_not_break_the_order() {
        let mut lap = lap(4000.0, |_| 144.0);
        let position = lap.channels.get_mut(channel::POSITION).unwrap();
        for i in 500..520 {
            position[i] = position[500] - (i - 500) as f32 * 0.0001;
        }
        let trace = Trace::new(&lap).unwrap();
        assert!(trace.time.windows(2).all(|w| w[1] >= w[0]));
        assert!(trace.time.iter().all(|t| t.is_finite()));
    }

    #[test]
    fn lap_without_data_is_refused() {
        let mut lap = lap(4000.0, |_| 144.0);
        lap.channels.remove(channel::SPEED);
        assert!(Trace::new(&lap).is_none());
    }
}
