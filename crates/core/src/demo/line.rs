//! Stopa ukázkových kol. Data tratě mají jen střed, skutečné auto ale zatáčky řeže.

type Point = [f32; 2];

/// Kam až smí střed auta od středu trati.
const MAX_OFFSET_M: f32 = 4.6;
/// Jakou část poloměru zatáčky smí auto říznout.
const MAX_CUT: f32 = 0.16;
const RELAXATION_STEPS: usize = 1500;

/// Výška trati v metrech podle vzdálenosti od startu. Odhad podle známého převýšení Spa, ne měření.
const SPA_HEIGHT: &[(f32, f32)] = &[
    (0.0, 414.0),
    (370.0, 418.0),
    (700.0, 402.0),
    (1000.0, 379.0),
    (1060.0, 380.0),
    (1230.0, 408.0),
    (1350.0, 415.0),
    (1900.0, 442.0),
    (2350.0, 468.0),
    (2650.0, 463.0),
    (3000.0, 445.0),
    (3300.0, 425.0),
    (3700.0, 407.0),
    (4100.0, 392.0),
    (4500.0, 382.0),
    (4850.0, 374.0),
    (5150.0, 366.0),
    (5500.0, 377.0),
    (5950.0, 393.0),
    (6600.0, 410.0),
    (7010.0, 414.0),
];

pub fn height(metres: f32) -> f32 {
    let next = SPA_HEIGHT.partition_point(|(at, _)| *at <= metres).clamp(1, SPA_HEIGHT.len() - 1);
    let ((a, from), (b, to)) = (SPA_HEIGHT[next - 1], SPA_HEIGHT[next]);
    let part = ((metres - a) / (b - a)).clamp(0.0, 1.0);
    from + (to - from) * part
}

/// Vyhladí uzavřenou řadu váženým průměrem se sousedy.
pub fn smooth(values: &[f32], passes: usize) -> Vec<f32> {
    let n = values.len();
    let mut values = values.to_vec();
    for _ in 0..passes {
        values = (0..n).map(|i| (values[(i + n - 1) % n] + 2.0 * values[i] + values[(i + 1) % n]) / 4.0).collect();
    }
    values
}

pub struct Centre {
    points: Vec<Point>,
    /// Jednotkový směr doleva od jízdy.
    left: Vec<Point>,
}

impl Centre {
    pub fn new(x: &[f32], z: &[f32]) -> Self {
        // Zdrojové body jsou zaokrouhlené na metry, bez vyhlazení by trať byla kostrbatá.
        let (x, z) = (smooth(x, 3), smooth(z, 3));
        let n = x.len();
        let left = (0..n)
            .map(|i| {
                let (a, b) = ((i + n - 1) % n, (i + 1) % n);
                let (dx, dz) = (x[b] - x[a], z[b] - z[a]);
                let length = dx.hypot(dz);
                [-dz / length, dx / length]
            })
            .collect();
        Self { points: x.into_iter().zip(z).map(|(x, z)| [x, z]).collect(), left }
    }

    /// Nejplynulejší stopa, která se vejde na trať. Vrací vzdálenost od středu, doleva kladně.
    pub fn racing_line(&self) -> Vec<f32> {
        let n = self.points.len();
        // V ostré zatáčce je vnitřní stopa o hodně kratší než střed a auto by v ní zdánlivě zpomalilo.
        let limit: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b) = (self.left[(i + n - 1) % n], self.left[(i + 1) % n]);
                let (p, q) = (self.points[(i + n - 1) % n], self.points[(i + 1) % n]);
                let radius = (q[0] - p[0]).hypot(q[1] - p[1]) / (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-6);
                (radius * MAX_CUT).min(MAX_OFFSET_M)
            })
            .collect();
        let limit = smooth(&limit, 4);
        let mut offset = vec![0.0; n];
        let at = |offset: &[f32], i: usize| {
            let (p, left) = (self.points[i % n], self.left[i % n]);
            [p[0] + left[0] * offset[i % n], p[1] + left[1] * offset[i % n]]
        };
        for _ in 0..RELAXATION_STEPS {
            for i in 0..n {
                let around = [at(&offset, i + n - 2), at(&offset, i + n - 1), at(&offset, i + 1), at(&offset, i + 2)];
                let best = |k: usize| (4.0 * (around[1][k] + around[2][k]) - around[0][k] - around[3][k]) / 6.0;
                let (p, left) = (self.points[i], self.left[i]);
                let wanted = (best(0) - p[0]) * left[0] + (best(1) - p[1]) * left[1];
                offset[i] = (offset[i] + 1.3 * (wanted - offset[i])).clamp(-limit[i], limit[i]);
            }
        }
        offset
    }

    /// Stopa jednoho kola. Kde jede pomaleji než `fastest`, tam mine vrchol zatáčky, a nikdo nejezdí na centimetr.
    pub fn lap_line(&self, racing: &[f32], speed: &[f32], fastest: &[f32], lap: i32) -> (Vec<f32>, Vec<f32>) {
        let n = self.points.len();
        let deficit: Vec<f32> =
            speed.iter().zip(fastest).map(|(v, best)| ((best - v) / 100.0).clamp(0.0, 1.5)).collect();
        let deficit = smooth(&deficit, 12);
        let turn: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b) = (self.left[(i + n - 1) % n], self.left[(i + 1) % n]);
                // Kladně doleva, u zatáček zhruba do jedné.
                ((a[1] * b[0] - a[0] * b[1]) * -30.0).clamp(-1.0, 1.0)
            })
            .collect();
        let turn = smooth(&turn, 20);
        let phase = lap as f32 * 2.1;
        let offset: Vec<f32> = (0..n)
            .map(|i| {
                let around = i as f32 / n as f32 * std::f32::consts::TAU;
                let wobble = 0.22 * (around * 17.0 + phase).sin() + 0.16 * (around * 41.0 + phase * 2.3).sin();
                (racing[i] + wobble - turn[i] * deficit[i] * 2.2).clamp(-5.2, 5.2)
            })
            .collect();
        let place = |k: usize| (0..n).map(|i| self.points[i][k] + self.left[i][k] * offset[i]).collect();
        (place(0), place(1))
    }
}

/// Plynulá křivka uzavřenou řadou bodů. Místo je `i` plus `part` cesty k dalšímu bodu.
pub fn spline(values: &[f32], i: usize, part: f32) -> f32 {
    let n = values.len();
    let [a, b, c, d] = [values[(i + n - 1) % n], values[i % n], values[(i + 1) % n], values[(i + 2) % n]];
    let t = part;
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn racing_line_cuts_corners_and_stays_on_the_track() {
        // Ovál: dvě rovinky a dva oblouky o poloměru 60 metrů proti směru hodin.
        let (mut x, mut z) = (Vec::new(), Vec::new());
        for i in 0..40 {
            x.push(i as f32 * 10.0);
            z.push(0.0);
        }
        let arc = |cx: f32, from: f32, x: &mut Vec<f32>, z: &mut Vec<f32>| {
            for i in 0..19 {
                let angle = from + i as f32 / 19.0 * std::f32::consts::PI;
                x.push(cx + 60.0 * angle.cos());
                z.push(60.0 + 60.0 * angle.sin());
            }
        };
        arc(400.0, -std::f32::consts::FRAC_PI_2, &mut x, &mut z);
        for i in 0..40 {
            x.push(400.0 - i as f32 * 10.0);
            z.push(120.0);
        }
        arc(0.0, std::f32::consts::FRAC_PI_2, &mut x, &mut z);
        let line = Centre::new(&x, &z).racing_line();
        assert!(line.iter().all(|o| o.abs() <= MAX_OFFSET_M));
        assert!(line[49] > 3.0, "ve vrcholu levé zatáčky se jede u levého okraje: {}", line[49]);
        assert!(line[20] < line[49]);
    }

    #[test]
    fn spline_goes_through_its_points() {
        let values = [1.0, 4.0, 2.0, 8.0];
        assert_eq!(spline(&values, 2, 0.0), 2.0);
        assert_eq!(spline(&values, 3, 1.0), 1.0);
    }
}
