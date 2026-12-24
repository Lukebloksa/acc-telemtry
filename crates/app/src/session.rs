//! Načtená kola, výběr a hotové porovnání. Okno z toho jen kreslí.

use std::{collections::HashMap, io, ops::RangeInclusive, sync::Arc};

use acc_telemetrie_core::{
    compare::{SEGMENTS, Trace, local_loss, time_loss},
    corners::{Corner, CornerFacts, corner_facts, corner_loss, find_corners},
    lap::LapInfo,
    store::LapStore,
};

/// Kolik posledních platných kol se drží v paměti pro porovnávání.
const MAX_TRACES: usize = 40;
/// Od kolika sekund se ztráta v zatáčce počítá jako opakovaná chyba.
const REPEATED_LOSS: f32 = 0.05;

/// Trať a auto, jak je posílá hra. Porovnávají se jen kola se stejnou dvojicí.
pub type Group = (String, String);

pub struct Session {
    store: LapStore,
    all: Vec<LapInfo>,
    pub damaged: usize,
    pub groups: Vec<Group>,
    pub group: Option<Group>,
    /// Kola vybrané tratě a auta od nejnovějšího.
    pub laps: Vec<LapInfo>,
    traces: HashMap<String, Arc<Trace>>,
    mine: Option<String>,
    reference: Option<String>,
    /// Vybral si kolo člověk? Dokud ne, výběr se drží nejnovějšího a nejrychlejšího.
    picked: bool,
    pub comparison: Option<Comparison>,
    pub view: View,
}

/// Co je zrovna vidět v grafech a kde je ukazatel. Místa jsou čísla bodů v [`Trace`].
pub struct View {
    pub cursor: usize,
    pub range: RangeInclusive<usize>,
    pub corner: Option<usize>,
}

impl View {
    pub fn show_all(&mut self) {
        self.range = 0..=SEGMENTS;
        self.corner = None;
    }
}

pub struct Comparison {
    pub mine: LapInfo,
    pub reference: LapInfo,
    pub mine_trace: Arc<Trace>,
    pub reference_trace: Arc<Trace>,
    pub loss: Vec<f32>,
    pub local_loss: Vec<f32>,
    /// V pořadí na trati.
    pub corners: Vec<CornerResult>,
    /// Kolik platných kol se kromě srovnávacího porovnalo.
    pub compared_laps: usize,
}

pub struct CornerResult {
    pub corner: Corner,
    pub loss: f32,
    /// V kolika platných kolech se tu proti srovnávacímu ztrácí.
    pub repeated: usize,
    pub mine: CornerFacts,
    pub reference: CornerFacts,
}

impl Session {
    pub fn new(store: LapStore) -> io::Result<Self> {
        let mut session = Self {
            store,
            all: Vec::new(),
            damaged: 0,
            groups: Vec::new(),
            group: None,
            laps: Vec::new(),
            traces: HashMap::new(),
            mine: None,
            reference: None,
            picked: false,
            comparison: None,
            view: View { cursor: 0, range: 0..=SEGMENTS, corner: None },
        };
        session.reload()?;
        Ok(session)
    }

    /// Znovu načte seznam kol, třeba když se právě nějaké uložilo.
    pub fn reload(&mut self) -> io::Result<()> {
        let list = self.store.list()?;
        let had_newest = self.all.first().map(|l| l.id.clone());
        self.all = list.laps;
        self.damaged = list.damaged;
        self.groups.clear();
        for lap in &self.all {
            let group = (lap.track.clone(), lap.car.clone());
            if !self.groups.contains(&group) {
                self.groups.push(group);
            }
        }
        // Nové kolo z jiné tratě nebo auta přepne seznam na sebe.
        let is_new = self.all.first().map(|l| &l.id) != had_newest.as_ref();
        if is_new || !self.group.as_ref().is_some_and(|g| self.groups.contains(g)) {
            let newest = self.groups.first().cloned();
            if newest != self.group {
                self.select_group(newest);
                return Ok(());
            }
        }
        self.refresh_group();
        Ok(())
    }

    pub fn select_group(&mut self, group: Option<Group>) {
        self.group = group;
        self.traces.clear();
        self.picked = false;
        self.view.show_all();
        self.refresh_group();
    }

    fn refresh_group(&mut self) {
        self.laps = match &self.group {
            Some((track, car)) => self.all.iter().filter(|l| l.track == *track && l.car == *car).cloned().collect(),
            None => Vec::new(),
        };
        let usable = self.laps.iter().filter(|l| l.is_usable());
        let mut wanted: Vec<&str> = usable.clone().take(MAX_TRACES).map(|l| l.id.as_str()).collect();
        wanted.extend(usable.min_by_key(|l| l.lap_time_ms).map(|l| l.id.as_str()));
        for id in wanted {
            if self.traces.contains_key(id) {
                continue;
            }
            match self.store.load(id).ok().and_then(|lap| Trace::new(&lap)) {
                Some(trace) => {
                    self.traces.insert(id.to_owned(), Arc::new(trace));
                }
                None => self.damaged += 1,
            }
        }

        let exists = |id: &Option<String>| id.as_ref().is_some_and(|id| self.traces.contains_key(id));
        if !self.picked || !exists(&self.mine) || !exists(&self.reference) {
            let mut ready = self.laps.iter().filter(|l| self.traces.contains_key(&l.id));
            let fastest = ready.clone().min_by_key(|l| l.lap_time_ms).map(|l| l.id.clone());
            self.mine = ready.find(|l| Some(&l.id) != fastest.as_ref()).map(|l| l.id.clone());
            self.reference = fastest;
        }
        self.compare();
    }

    pub fn is_mine(&self, lap: &LapInfo) -> bool {
        self.mine.as_ref() == Some(&lap.id)
    }

    pub fn is_reference(&self, lap: &LapInfo) -> bool {
        self.reference.as_ref() == Some(&lap.id)
    }

    /// Dá se kolo vybrat? Neplatná a boxová kola ani poškozené soubory ne.
    pub fn can_compare(&self, lap: &LapInfo) -> bool {
        lap.is_usable() && self.traces.contains_key(&lap.id)
    }

    pub fn pick_mine(&mut self, id: &str) {
        if self.reference.as_deref() == Some(id) {
            self.reference = self.mine.take();
        }
        self.mine = Some(id.to_owned());
        self.picked = true;
        self.compare();
    }

    pub fn pick_reference(&mut self, id: &str) {
        if self.mine.as_deref() == Some(id) {
            self.mine = self.reference.take();
        }
        self.reference = Some(id.to_owned());
        self.picked = true;
        self.compare();
    }

    /// Čas nejrychlejšího platného kola.
    pub fn best_time_ms(&self) -> Option<i32> {
        self.laps.iter().filter(|l| l.is_usable()).map(|l| l.lap_time_ms).min()
    }

    fn compare(&mut self) {
        self.comparison = self.build_comparison();
        let corners = self.comparison.as_ref().map_or(0, |c| c.corners.len());
        if self.view.corner.is_some_and(|i| i >= corners) {
            self.view.show_all();
        }
    }

    fn build_comparison(&self) -> Option<Comparison> {
        let find = |id: &Option<String>| {
            let id = id.as_ref()?;
            Some((self.laps.iter().find(|l| l.id == *id)?.clone(), self.traces.get(id)?.clone()))
        };
        let (mine, mine_trace) = find(&self.mine)?;
        let (reference, reference_trace) = find(&self.reference)?;

        // Zatáčky hledáme vždy v nejrychlejším kole, ať se nemění podle toho, co je vybrané.
        let fastest = self.traces.values().min_by(|a, b| a.lap_time().total_cmp(&b.lap_time()))?;
        let loss = time_loss(&mine_trace, &reference_trace);
        let others: Vec<Vec<f32>> = self
            .traces
            .iter()
            .filter(|(id, _)| **id != reference.id)
            .map(|(_, trace)| time_loss(trace, &reference_trace))
            .collect();
        let corners = find_corners(fastest, &mine.track)
            .into_iter()
            .map(|corner| CornerResult {
                loss: corner_loss(&loss, &corner),
                repeated: others.iter().filter(|other| corner_loss(other, &corner) > REPEATED_LOSS).count(),
                mine: corner_facts(&mine_trace, &corner),
                reference: corner_facts(&reference_trace, &corner),
                corner,
            })
            .collect();
        Some(Comparison {
            local_loss: local_loss(&loss, reference_trace.length_m),
            compared_laps: others.len(),
            mine,
            reference,
            mine_trace,
            reference_trace,
            loss,
            corners,
        })
    }

    /// Přiblíží grafy na zatáčku, druhým kliknutím zase oddálí.
    pub fn toggle_corner(&mut self, index: usize) {
        let Some(comparison) = &self.comparison else { return };
        if self.view.corner == Some(index) {
            self.view.show_all();
            return;
        }
        let corner = &comparison.corners[index].corner;
        // Za výjezdem stačí kousek rovinky, jinak by dlouhá rovinka zatáčku zmáčkla.
        let exit = (SEGMENTS as f32 * 450.0 / comparison.reference_trace.length_m) as usize;
        let lead = exit / 9;
        // První úsek začíná už na startu, u něj ukážeme všechno.
        self.view.range = corner.start.saturating_sub(lead)..=corner.end.min(corner.apex + exit).min(SEGMENTS);
        self.view.cursor = corner.apex;
        self.view.corner = Some(index);
    }
}
