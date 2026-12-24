use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::{frame::Frame, lap::Lap, recorder::LapRecorder, source::TelemetrySource, store::LapStore};

const RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// Co se právě děje, pro zobrazení v okně.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub frame: Option<Frame>,
    pub read_error: Option<String>,
    pub save_error: Option<String>,
    /// Kolik kol se od spuštění uložilo.
    pub saved_laps: usize,
    pub finished: bool,
}

/// Vlákno na pozadí: čte zdroj, skládá kola a ukládá je.
pub struct RecordingService {
    live: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RecordingService {
    /// `notify` se zavolá z vlákna nahrávání, když přibude kolo nebo zdroj skončí.
    pub fn start(
        source: impl TelemetrySource + 'static,
        store: LapStore,
        is_demo: bool,
        notify: impl Fn() + Send + 'static,
    ) -> Self {
        let live = Arc::new(Mutex::new(Live::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            source,
            store,
            recorder: LapRecorder::new(is_demo),
            live: live.clone(),
            stop: stop.clone(),
            notify,
        };
        let thread = thread::spawn(move || worker.run());
        Self { live, stop, thread: Some(thread) }
    }

    pub fn live(&self) -> Live {
        lock(&self.live).clone()
    }
}

impl Drop for RecordingService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Worker<S, N> {
    source: S,
    store: LapStore,
    recorder: LapRecorder,
    live: Arc<Mutex<Live>>,
    stop: Arc<AtomicBool>,
    notify: N,
}

impl<S: TelemetrySource, N: Fn()> Worker<S, N> {
    fn run(mut self) {
        lower_priority();
        while !self.stop.load(Ordering::Relaxed) && !self.source.is_finished() {
            let wait = match self.source.read() {
                Ok(Some(frame)) => {
                    let mut live = lock(&self.live);
                    live.frame = Some(frame.clone());
                    live.read_error = None;
                    drop(live);
                    let lap = self.recorder.process(frame);
                    self.save(lap);
                    self.source.interval()
                }
                Ok(None) => {
                    if !self.source.is_connected() {
                        let mut live = lock(&self.live);
                        live.frame = None;
                        live.read_error = None;
                        drop(live);
                        let lap = self.recorder.stop();
                        self.save(lap);
                    }
                    self.source.interval()
                }
                Err(e) => {
                    lock(&self.live).read_error = Some(format!("Can't read data from the game: {e}"));
                    RETRY_INTERVAL
                }
            };
            self.sleep(wait);
        }
        let lap = self.recorder.stop();
        self.save(lap);
        let mut live = lock(&self.live);
        live.frame = None;
        live.finished = true;
        drop(live);
        (self.notify)();
    }

    /// Chyba při ukládání (třeba plný disk) nesmí zastavit nahrávání dalších kol.
    fn save(&self, lap: Option<Lap>) {
        let Some(lap) = lap else { return };
        let result = self.store.save(&lap);
        let mut live = lock(&self.live);
        match result {
            Ok(()) => {
                live.saved_laps += 1;
                live.save_error = None;
            }
            Err(e) => live.save_error = Some(format!("Lap could not be saved: {e}")),
        }
        drop(live);
        (self.notify)();
    }

    /// Spí po kouscích, ať zavření okna nečeká.
    fn sleep(&self, mut wait: Duration) {
        while !wait.is_zero() && !self.stop.load(Ordering::Relaxed) {
            let part = wait.min(Duration::from_millis(100));
            thread::sleep(part);
            wait -= part;
        }
    }
}

fn lock(live: &Mutex<Live>) -> std::sync::MutexGuard<'_, Live> {
    live.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Hra má mít před nahráváním vždy přednost.
fn lower_priority() {
    #[cfg(windows)]
    // SAFETY: GetCurrentThread vrací vždy platný odkaz na vlastní vlákno.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
