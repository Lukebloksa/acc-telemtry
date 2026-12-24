//! Zatáčky a jejich pořadí podle ztraceného času.
//!
//! ACC zatáčky neposílá. Hledáme je proto v rychlosti: zatáčka je místo, kde auto zpomalí a zase zrychlí.

use crate::compare::{SEGMENTS, Trace};

/// O kolik km/h musí auto zpomalit a zase zrychlit, aby se místo počítalo jako zatáčka.
const MIN_SPEED_CHANGE: f32 = 6.0;
/// Kolik metrů před brzděním už úsek patří k zatáčce.
const BRAKING_LEAD_M: f32 = 100.0;
const BRAKING: f32 = 0.10;
const FULL_THROTTLE: f32 = 0.95;
/// Jak daleko od známé zatáčky smí být nejpomalejší místo, aby dostalo její jméno.
const NAME_TOLERANCE_M: f32 = 60.0;

/// Jméno a rozsah zatáčky v metrech od startu.
type Named = (&'static str, f32, f32);

/// Rozsahy jsou odhad z tvaru trati, ne údaj ze hry.
const SPA: &[Named] = &[
    ("La Source", 320.0, 420.0),
    ("Eau Rouge / Raidillon", 960.0, 1240.0),
    ("Les Combes", 2300.0, 2510.0),
    ("Malmedy", 2590.0, 2720.0),
    ("Bruxelles", 2900.0, 3110.0),
    ("Turn 9", 3200.0, 3380.0),
    ("Pouhon", 3650.0, 4100.0),
    ("Fagnes", 4400.0, 4700.0),
    ("Campus", 4760.0, 4960.0),
    ("Stavelot", 5030.0, 5260.0),
    ("Blanchimont", 5640.0, 6200.0),
    ("Bus Stop", 6460.0, 6860.0),
];

/// Úsek trati od brzdění do zatáčky až po další zatáčku. Čísla jsou místa v [`Trace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Corner {
    pub name: String,
    pub start: usize,
    pub apex: usize,
    pub end: usize,
}

/// Rozdělí celé kolo na zatáčky. Úseky na sebe navazují, takže součet jejich ztrát je celková ztráta.
pub fn find_corners(trace: &Trace, track: &str) -> Vec<Corner> {
    let names = if track.eq_ignore_ascii_case("spa") { SPA } else { &[] };
    let mut corners: Vec<Corner> = Vec::new();
    for (start, apex) in slow_points(&trace.speed) {
        let metres = trace.metres(apex);
        let known = names
            .iter()
            .find(|(_, from, to)| (from - NAME_TOLERANCE_M..=to + NAME_TOLERANCE_M).contains(&metres))
            .map(|(name, ..)| *name);
        match corners.last_mut() {
            // Dvě zpomalení v jedné pojmenované zatáčce, třeba v šikaně.
            Some(last) if known == Some(last.name.as_str()) => {
                if trace.speed[apex] < trace.speed[last.apex] {
                    last.apex = apex;
                }
            }
            _ => {
                let name = known.map_or_else(|| format!("Turn {}", corners.len() + 1), str::to_owned);
                corners.push(Corner { name, start, apex, end: SEGMENTS });
            }
        }
    }
    // Kdo brzdí dřív než nejrychlejší kolo, ztrácí už před jeho brzdným bodem. Patří to k téhle zatáčce.
    let lead = (BRAKING_LEAD_M / trace.length_m * SEGMENTS as f32) as usize;
    for i in 1..corners.len() {
        let middle = (corners[i - 1].apex + corners[i].start) / 2;
        corners[i].start = corners[i].start.saturating_sub(lead).max(middle);
        corners[i - 1].end = corners[i].start;
    }
    if let Some(first) = corners.first_mut() {
        first.start = 0;
    }
    corners
}

/// Dvojice (kde začalo zpomalování, kde bylo auto nejpomalejší).
fn slow_points(speed: &[f32]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let (mut top, mut bottom) = (0, 0);
    let mut slowing = false;
    for (i, &v) in speed.iter().enumerate() {
        if slowing {
            if v < speed[bottom] {
                bottom = i;
            } else if v > speed[bottom] + MIN_SPEED_CHANGE {
                found.push((top, bottom));
                slowing = false;
                top = i;
            }
        } else if v >= speed[top] - 0.3 {
            // Malá tolerance posune začátek na konec rovinky, kde auto jede stále stejně rychle.
            top = i;
        } else if v < speed[top] - MIN_SPEED_CHANGE {
            slowing = true;
            bottom = i;
        }
    }
    found
}

/// Kolik sekund se v zatáčce ztratilo. `loss` je výsledek [`crate::compare::time_loss`].
pub fn corner_loss(loss: &[f32], corner: &Corner) -> f32 {
    loss[corner.end] - loss[corner.start]
}

/// Jak bylo kolo v zatáčce zajeté. Čísla jsou místa v [`Trace`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerFacts {
    /// `None`, když se v zatáčce nebrzdí.
    pub braking: Option<usize>,
    pub slowest: usize,
    /// `None`, když se v zatáčce nedošlo na plný plyn.
    pub full_throttle: Option<usize>,
}

pub fn corner_facts(trace: &Trace, corner: &Corner) -> CornerFacts {
    let slowest =
        (corner.start..corner.end).min_by(|&a, &b| trace.speed[a].total_cmp(&trace.speed[b])).unwrap_or(corner.apex);
    // Brzdit se mohlo začít ještě před začátkem úseku.
    let is_braking = |i: usize| trace.brake[i] > BRAKING;
    let first = (corner.start..slowest).find(|&i| is_braking(i));
    let braking = first.map(|i| (0..i).rev().take_while(|&i| is_braking(i)).last().unwrap_or(i));
    CornerFacts { braking, slowest, full_throttle: (slowest..corner.end).find(|&i| trace.gas[i] >= FULL_THROTTLE) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::tests::lap;

    /// Dvě zatáčky, ve 30 % a 70 % kola.
    fn two_corners(position: f32) -> f32 {
        let dip = |at: f32, depth: f32| depth * (1.0 - ((position - at).abs() / 0.1)).max(0.0);
        200.0 - dip(0.3, 100.0) - dip(0.7, 60.0)
    }

    #[test]
    fn splits_the_lap_without_gaps() {
        let trace = Trace::new(&lap(4000.0, two_corners)).unwrap();
        let corners = find_corners(&trace, "monza");
        assert_eq!(corners.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Turn 1", "Turn 2"]);
        assert_eq!((corners[0].start, corners[1].end), (0, SEGMENTS));
        assert_eq!(corners[0].end, corners[1].start);
        assert!(corners[0].apex.abs_diff(SEGMENTS * 3 / 10) < 10);
        // Brzdit se začíná v 60 % kola a úsek začíná o 100 metrů (2,5 %) dřív.
        assert!(corners[1].start.abs_diff(SEGMENTS * 575 / 1000) < 10);
    }

    #[test]
    fn small_lift_is_not_a_corner() {
        let trace = Trace::new(&lap(4000.0, |p| if (0.4..0.45).contains(&p) { 196.0 } else { 200.0 })).unwrap();
        assert!(find_corners(&trace, "monza").is_empty());
    }
}
