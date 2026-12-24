use std::{
    env,
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use acc_telemetrie_core::{
    demo::DemoSource,
    frame::GameStatus,
    service::{Live, RecordingService},
    store::LapStore,
};
use eframe::egui::{self, Align, CentralPanel, ComboBox, Frame, Layout, Margin, Panel, RichText, Ui};

use crate::{
    format::{lap_time, name, signed_seconds},
    session::{Group, Session},
    theme::{self, body, condensed, palette},
    view::{
        Split, charts, controls, corners,
        duel::{self, Duel},
        laps::{self, Side},
        map,
    },
};

/// Jak často se za jízdy překreslí stopky. Víc není potřeba a šetří to výkon pro hru.
const LIVE_REPAINT: Duration = Duration::from_millis(250);
const IDLE_REPAINT: Duration = Duration::from_secs(1);

pub struct App {
    ctx: egui::Context,
    folder: PathBuf,
    /// Nahrávání ze hry běží pořád, i když se člověk dívá na ukázku.
    recording: Recording,
    demo: Option<RecordingService>,
    is_demo: bool,
    seen_laps: usize,
    session: Option<Session>,
    duel: Duel,
    split: Split,
    was_driving: bool,
    error: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
enum Recording {
    /// Drží i zámek, který hlídá, aby stejnou jízdu nenahrávala dvě okna najednou.
    Running(RecordingService, File),
    AnotherWindow,
    Unavailable(String),
}

impl App {
    /// Kam se ukládají kola. Na Windows `%LOCALAPPDATA%\ACC Telemetry`.
    pub fn data_folder() -> PathBuf {
        let base = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
            .unwrap_or_else(env::temp_dir);
        base.join("ACC Telemetry")
    }

    pub fn new(cc: &eframe::CreationContext<'_>, folder: PathBuf) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install(ctx);
        let mut app = Self {
            ctx: ctx.clone(),
            recording: start_recording(ctx, &folder),
            folder,
            demo: None,
            is_demo: false,
            seen_laps: 0,
            session: None,
            duel: Duel::new(cc.wgpu_render_state.as_ref()),
            split: Split::Both,
            was_driving: false,
            error: None,
        };
        app.open_session();
        app
    }

    fn store(&self) -> LapStore {
        LapStore::new(self.folder.join(if self.is_demo { "demo" } else { "laps" }))
    }

    fn open_session(&mut self) {
        self.seen_laps = self.live().saved_laps;
        match Session::new(self.store()) {
            Ok(session) => {
                self.session = Some(session);
                self.error = None;
            }
            Err(e) => {
                self.session = None;
                self.error = Some(format!("Can't open the laps folder: {e}"));
            }
        }
    }

    fn start_demo(&mut self) {
        self.demo = None;
        self.is_demo = true;
        let store = self.store();
        if let Err(e) = store.clear() {
            self.is_demo = false;
            self.error = Some(format!("Can't start the demo: {e}"));
            return;
        }
        let ctx = self.ctx.clone();
        self.demo = Some(RecordingService::start(DemoSource::default(), store, true, move || ctx.request_repaint()));
        self.open_session();
    }

    fn leave_demo(&mut self) {
        self.demo = None;
        self.is_demo = false;
        self.open_session();
    }

    /// Stav nahrávání, na které se člověk právě dívá.
    fn live(&self) -> Live {
        match (&self.demo, &self.recording) {
            (Some(demo), _) if self.is_demo => demo.live(),
            (_, Recording::Running(service, _lock)) => service.live(),
            _ => Live::default(),
        }
    }

    fn status(&self, live: &Live) -> String {
        if self.is_demo {
            return match &live.frame {
                Some(frame) => {
                    format!("Demo, recording lap {}  {}", frame.completed_laps + 1, lap_time(frame.sample.lap_time_ms))
                }
                None => "Demo, made-up driving data".into(),
            };
        }
        match &self.recording {
            Recording::AnotherWindow => return "Recording runs in another window".into(),
            Recording::Unavailable(reason) => return reason.clone(),
            Recording::Running(..) => {}
        }
        match &live.frame {
            Some(frame) => match frame.status {
                GameStatus::Live => {
                    format!("Recording lap {}  {}", frame.completed_laps + 1, lap_time(frame.sample.lap_time_ms))
                }
                GameStatus::Pause => "Game paused".into(),
                GameStatus::Replay => "Replay, not recording".into(),
                GameStatus::Off => "ACC is in the menu".into(),
            },
            None => "Waiting for ACC".into(),
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, live: &Live) {
        ui.horizontal_centered(|ui| {
            self.group_picker(ui);
            if let Some(session) = &mut self.session
                && session.comparison.is_some()
            {
                ui.add_space(14.0);
                laps::picker(ui, session, Side::Mine);
                ui.label(RichText::new("vs").color(palette(ui).muted));
                laps::picker(ui, session, Side::Reference);
                if let Some(comparison) = &session.comparison {
                    let gap = (comparison.mine.lap_time_ms - comparison.reference.lap_time_ms) as f32 / 1000.0;
                    let text = RichText::new(format!("{} s", signed_seconds(gap, 3))).font(condensed(24.0));
                    ui.add_space(6.0);
                    ui.label(text.color(palette(ui).of_loss(gap, 0.0005)));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.is_demo {
                    if controls::button(ui, "Back to my laps").clicked() {
                        self.leave_demo();
                    }
                } else if controls::button(ui, "Try demo").clicked() {
                    self.start_demo();
                }
                if controls::button(ui, "Laps folder").clicked()
                    && let Err(e) = open_folder(self.store().folder())
                {
                    self.error = Some(format!("Can't open the folder: {e}"));
                }
                let color = if live.frame.is_some() { palette(ui).ink } else { palette(ui).muted };
                ui.add(egui::Label::new(RichText::new(self.status(live)).color(color)).truncate());
            });
        });
    }

    fn group_picker(&mut self, ui: &mut Ui) {
        let Some(session) = &mut self.session else { return };
        let Some(group) = session.group.clone() else {
            ui.label(RichText::new("ACC Telemetry").font(condensed(22.0)));
            return;
        };
        let title = |(track, car): &Group| format!("{}  {}", name(track), name(car));
        if session.groups.len() < 2 {
            ui.label(RichText::new(title(&group)).font(condensed(22.0)));
            return;
        }
        let mut selected = group.clone();
        ComboBox::from_id_salt("group").width(280.0).selected_text(title(&group)).show_ui(ui, |ui| {
            for option in &session.groups {
                ui.selectable_value(&mut selected, option.clone(), title(option));
            }
        });
        if selected != group {
            session.select_group(Some(selected));
        }
    }

    fn empty_state(&mut self, ui: &mut Ui) {
        let has_laps = self.session.as_ref().is_some_and(|s| !s.laps.is_empty());
        let (title, text) = if has_laps {
            ("Not enough data yet", "Drive at least two valid laps with the same car on the same track.")
        } else if self.is_demo {
            ("Demo is driving", "Laps show up on the left as they finish.")
        } else {
            ("No laps yet", "Leave this window open and drive. Laps are saved on their own.")
        };
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.36);
            ui.label(RichText::new(title).font(condensed(26.0)));
            ui.label(RichText::new(text).color(palette(ui).muted));
            if !self.is_demo {
                ui.add_space(10.0);
                if controls::button(ui, "Try it without the game").clicked() {
                    self.start_demo();
                }
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let mut live = self.live();
        if live.saved_laps != self.seen_laps {
            self.seen_laps = live.saved_laps;
            if let Some(Err(e)) = self.session.as_mut().map(Session::reload) {
                self.error = Some(format!("Can't read laps: {e}"));
            }
        }
        self.ctx.request_repaint_after(if live.frame.is_some() { LIVE_REPAINT } else { IDLE_REPAINT });

        let p = palette(ui);
        let bar = Frame::new().fill(p.panel).inner_margin(Margin::symmetric(14, 0));
        Panel::top("bar").exact_size(48.0).frame(bar).show(ui, |ui| self.top_bar(ui, &live));

        let problem = live.save_error.take().or(live.read_error.take()).or_else(|| self.error.clone());
        if let Some(problem) = problem {
            let frame = Frame::new().fill(p.loss).inner_margin(Margin::symmetric(14, 6));
            Panel::top("problem").frame(frame).show(ui, |ui| {
                ui.label(RichText::new(problem).font(body(15.0)).color(egui::Color32::WHITE));
            });
        }

        // Hra má mít veškerý výkon pro sebe, při vyjetí na trať se proto souboj zastaví.
        let driving = !self.is_demo && live.frame.as_ref().is_some_and(|frame| frame.status == GameStatus::Live);
        if driving && !self.was_driving {
            self.duel.playing = false;
        }
        self.was_driving = driving;

        let side = Frame::new().fill(p.background).inner_margin(Margin::symmetric(14, 10));
        let ready = self.session.as_ref().is_some_and(|session| session.comparison.is_some());
        let Some(session) = self.session.as_mut().filter(|_| ready) else {
            CentralPanel::default().frame(side).show(ui, |ui| self.empty_state(ui));
            return;
        };
        self.duel.advance(ui.ctx(), session);
        Panel::right("track").default_size(320.0).size_range(290.0..=520.0).frame(side).show(ui, |ui| {
            if let Some(comparison) = &session.comparison {
                let height = (ui.available_height() * 0.42).min(ui.available_width() * 1.2);
                map::show(ui, comparison, &mut session.view, height);
            }
            if corners::show(ui, session) {
                self.duel.playing = true;
            }
        });

        let bar = Frame::new().fill(p.background).inner_margin(Margin::symmetric(14, 0));
        let show_charts = |ui: &mut Ui, session: &mut Session, duel: &mut Duel| {
            charts::show(ui, session, &mut duel.playing);
        };
        match self.split {
            Split::Scene => {
                Panel::bottom("toolbar").exact_size(44.0).show_separator_line(false).frame(bar).show(ui, |ui| {
                    duel::toolbar(ui, &mut self.duel, session, &mut self.split);
                });
                CentralPanel::default().frame(Frame::new()).show(ui, |ui| self.duel.show(ui, session));
            }
            Split::Both => {
                let available = ui.available_height();
                Panel::bottom("charts")
                    .resizable(true)
                    .default_size(available * 0.46)
                    .size_range(220.0..=(available - 240.0).max(230.0))
                    .frame(side)
                    .show(ui, |ui| {
                        let size = eframe::egui::vec2(ui.available_width(), 34.0);
                        ui.allocate_ui(size, |ui| duel::toolbar(ui, &mut self.duel, session, &mut self.split));
                        show_charts(ui, session, &mut self.duel);
                    });
                CentralPanel::default().frame(Frame::new()).show(ui, |ui| self.duel.show(ui, session));
            }
            Split::Charts => {
                Panel::top("toolbar").exact_size(44.0).show_separator_line(false).frame(bar).show(ui, |ui| {
                    duel::toolbar(ui, &mut self.duel, session, &mut self.split);
                });
                CentralPanel::default().frame(side).show(ui, |ui| show_charts(ui, session, &mut self.duel));
            }
        }
    }
}

fn start_recording(ctx: &egui::Context, folder: &Path) -> Recording {
    let lock = fs::create_dir_all(folder)
        .and_then(|()| File::options().create(true).truncate(false).write(true).open(folder.join("recording.lock")));
    let lock = match lock {
        Ok(file) => file,
        Err(e) => return Recording::Unavailable(format!("Can't save laps: {e}")),
    };
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Recording::AnotherWindow,
        Err(TryLockError::Error(e)) => return Recording::Unavailable(format!("Can't save laps: {e}")),
    }
    #[cfg(windows)]
    {
        let ctx = ctx.clone();
        let source = acc_telemetrie_core::shared_memory::AccSource::default();
        let store = LapStore::new(folder.join("laps"));
        Recording::Running(RecordingService::start(source, store, false, move || ctx.request_repaint()), lock)
    }
    #[cfg(not(windows))]
    {
        let _ = ctx;
        Recording::Unavailable("ACC runs only on Windows".into())
    }
}

fn open_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(program).arg(folder).spawn().map(drop)
}
