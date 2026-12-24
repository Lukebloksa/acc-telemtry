//! 3D souboj dvou kol. [`world`] postaví okolí trati, [`motion`] počítá, kde auta jsou, [`camera`] odkud se na ně
//! kouká a [`render`] to nakreslí do obrázku, který si okno vloží jako každý jiný.

pub mod camera;
pub mod models;
pub mod motion;
pub mod render;
pub mod world;

#[cfg(test)]
pub mod tests {
    use acc_telemetrie_core::{compare::Trace, demo::DemoSource, recorder::LapRecorder, source::TelemetrySource};

    /// Použitelná ukázková kola od nejrychlejšího.
    pub fn demo_traces() -> Vec<Trace> {
        let mut source = DemoSource::default();
        let mut recorder = LapRecorder::new(true);
        let mut traces = Vec::new();
        while !source.is_finished() {
            if let Some(lap) = source.read().unwrap().and_then(|frame| recorder.process(frame))
                && lap.info.is_usable()
            {
                traces.push(Trace::new(&lap).unwrap());
            }
        }
        traces.sort_by(|a, b| a.lap_time().total_cmp(&b.lap_time()));
        traces
    }
}
