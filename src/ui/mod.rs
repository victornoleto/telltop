//! What the screen shows and how it reacts to input. Drawing lives in `draw.rs`.

mod draw;
mod format;
mod headline;
mod menu;
#[cfg(test)]
mod pictures;
mod theme;

pub use draw::draw;
pub use format::{clean, fit, lasted, roughly, size, speed};
pub use headline::headline;
pub use theme::{Theme, Tone};

use format::alphabetical;

use crate::actions::{Me, Target, Verdict, verdict};
use crate::ai::{Diagnosis, Suggestion};
use crate::collect::Snapshot;
use crate::config::Config;
use crate::group::{App, Part, Proc};
use crate::names::Label;
use crate::text::{Text, fill};
use crate::update::{News, Version, Way};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The id of the row that stands for all the light programs. It is not a program, so nothing can close it.
pub const LIGHT: &str = "light";
/// How long a program may take to end before telltop offers to force it.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the order holds after the user last moved.
const HOLD: Duration = Duration::from_secs(5);
const NOTICE: Duration = Duration::from_secs(6);
const HISTORY: usize = 600;
/// For the graphs of a thread or a program, which are a few characters wide.
const SHORT_HISTORY: usize = 20;

/// One reading of the machine, already grouped.
pub struct Reading {
    pub snapshot: Snapshot,
    pub apps: Vec<App>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    What,
    Memory,
    Cpu,
    Weight,
}

impl Sort {
    /// From left to right, as the columns are.
    pub const ALL: [Sort; 5] = [Sort::Name, Sort::What, Sort::Memory, Sort::Cpu, Sort::Weight];

    fn is_text(self) -> bool {
        matches!(self, Sort::Name | Sort::What)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum View {
    List,
    Detail,
    /// With what Esc goes back to.
    Help(Box<View>),
    /// With the picked item.
    Menu(usize),
    Options(Choosing),
    Close(Closing),
    Diagnosis(Diagnosing),
    Update(Updating),
}

/// The options, while they are open. What the user picks shows at once, and Esc brings `before` back.
#[derive(Debug, Clone, PartialEq)]
pub struct Choosing {
    pub row: usize,
    before: Box<Config>,
}

/// The dialog that closes a program or a single process.
#[derive(Debug, Clone, PartialEq)]
pub struct Closing {
    pub name: String,
    /// Such as `27 processes, 2.3 GB of memory`.
    pub size: String,
    pub on_close: String,
    pub verdict: Verdict,
    pub stage: Stage,
    /// Where Esc leads.
    pub back: Box<View>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Ask,
    Waiting(Instant),
    /// Still running after being asked.
    Stubborn(Vec<Target>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnosing {
    id: u64,
    pub answer: Answer,
    /// The suggestion the keys act on.
    pub picked: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Off,
    Waiting,
    Ready(Diagnosis),
    Failed(String),
}

/// The dialog about a new version.
#[derive(Debug, Clone, PartialEq)]
pub struct Updating {
    pub news: News,
    /// Where Esc leads.
    back: Box<View>,
    /// When it starts to listen. A key that is on its way when it opens was not meant for it.
    from: Instant,
}

/// What the main loop has to do after an input.
#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    Quit,
    Signal {
        targets: Vec<Target>,
        force: bool,
    },
    /// Ask the AI, and give the answer to `diagnosed` with this number.
    Diagnose(u64),
    /// The options changed from this to what `config` has. Give the result to `saved`.
    Save(Box<Config>),
    /// The filter asks for ports. Give who listens right now to `listening`.
    Ports,
    /// Ask which version is the newest, and give the answer to `news`.
    AskGithub,
    /// Put this version in this folder, and tell `news` how it went.
    Install(Version, PathBuf),
    /// Start again with this file, which is the new version.
    Reopen(PathBuf),
}

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f64>,
    pub gpu: VecDeque<f64>,
    pub mem: VecDeque<f64>,
    /// Bytes per second.
    pub read: VecDeque<f64>,
    pub write: VecDeque<f64>,
    pub cores: Vec<VecDeque<f64>>,
    /// CPU of the programs that are running, by id, and of the light ones together.
    pub apps: HashMap<String, VecDeque<f64>>,
}

impl History {
    fn add(&mut self, reading: &Reading) {
        let push = |series: &mut VecDeque<f64>, value: f64, limit: usize| {
            series.push_back(value);
            if series.len() > limit {
                series.pop_front();
            }
        };
        let snapshot = &reading.snapshot;
        push(&mut self.cpu, snapshot.cpu, HISTORY);
        push(&mut self.gpu, snapshot.gpu.unwrap_or(0.0), HISTORY);
        push(&mut self.mem, 100.0 * snapshot.mem_used as f64 / snapshot.mem_total.max(1) as f64, HISTORY);
        push(&mut self.read, snapshot.disk_read, HISTORY);
        push(&mut self.write, snapshot.disk_write, HISTORY);
        self.cores.resize_with(snapshot.cores.len(), VecDeque::new);
        for (series, value) in self.cores.iter_mut().zip(&snapshot.cores) {
            push(series, *value, SHORT_HISTORY);
        }
        let mut before = std::mem::take(&mut self.apps);
        let light = reading.apps.iter().filter(|app| app.is_light()).map(|app| app.cpu).sum();
        for (id, cpu) in reading.apps.iter().map(|app| (app.id.as_str(), app.cpu)).chain([(LIGHT, light)]) {
            let mut series = before.remove(id).unwrap_or_default();
            push(&mut series, cpu, SHORT_HISTORY);
            self.apps.insert(id.into(), series);
        }
    }
}

pub struct Ui {
    pub reading: Arc<Reading>,
    pub labels: HashMap<String, Label>,
    /// Where each program listens, by id and in order.
    ports: HashMap<String, Vec<u16>>,
    pub view: View,
    pub sort: Sort,
    /// True for the lightest first, or from A to Z.
    pub ascending: bool,
    pub filter: String,
    /// True while the filter is being typed.
    pub typing: bool,
    pub history: History,
    /// App ids in the order they are shown, with `LIGHT` before the light ones.
    pub rows: Vec<String>,
    /// What the row `LIGHT` stands for, when there is one.
    light: Option<App>,
    /// True while the light programs are listed one by one.
    pub unfolded: bool,
    pub selected: Option<String>,
    pub scroll: usize,
    /// Where the rows were last drawn, to match mouse clicks.
    pub list_area: Rect,
    /// The same for the names of the columns that sort the list.
    pub heads: [(Sort, Rect); 5],
    /// Where the items of the menu or the options were last drawn.
    spots: Vec<Rect>,
    pub detail_scroll: usize,
    held_until: Option<Instant>,
    /// True once the user picked a row.
    moved: bool,
    /// The process picked in the detail, `None` for the program as a whole.
    pub detail_pid: Option<i32>,
    /// Short news for the user, and when it goes away.
    notice: Option<(String, Instant)>,
    me: Me,
    /// Who can update this telltop.
    pub way: Way,
    /// The version that took the place of this one, while this one is still open.
    installed: Option<Version>,
    pub config: Config,
    /// In the language of `config`.
    pub text: &'static Text,
    /// Numbers the questions, so that a late answer is told apart from the current one.
    questions: u64,
}

impl Ui {
    pub fn new(me: Me, config: Config) -> Self {
        Self {
            reading: Arc::new(Reading { snapshot: Snapshot::default(), apps: Vec::new() }),
            labels: HashMap::new(),
            ports: HashMap::new(),
            view: View::List,
            sort: Sort::Memory,
            ascending: false,
            filter: String::new(),
            typing: false,
            history: History::default(),
            rows: Vec::new(),
            light: None,
            unfolded: false,
            selected: None,
            scroll: 0,
            list_area: Rect::default(),
            heads: Sort::ALL.map(|sort| (sort, Rect::default())),
            spots: Vec::new(),
            detail_scroll: 0,
            held_until: None,
            moved: false,
            detail_pid: None,
            notice: None,
            me,
            way: Way::here(),
            installed: None,
            text: Text::of(&config.language()),
            config,
            questions: 0,
        }
    }

    pub fn update(&mut self, reading: Arc<Reading>, now: Instant) {
        self.history.add(&reading);
        self.reading = reading;
        self.arrange(now);
        if self.notice.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.notice = None;
        }
        let pids = self.selected_app().map(|app| app.pids.clone()).unwrap_or_default();
        self.detail_pid = self.detail_pid.filter(|pid| pids.contains(pid));
        self.follow_closing(now);
    }

    /// Who listens where, as asked a moment ago.
    pub fn listening(&mut self, ports: HashMap<String, Vec<u16>>, now: Instant) {
        self.ports = ports;
        self.arrange(now);
    }

    /// True while the list depends on who listens right now.
    pub fn asks_for_ports(&self) -> bool {
        self.filter.starts_with(':')
    }

    /// The ports of a program that the filter is about: those that start with what follows the colon, or only that one
    /// when somebody listens there. `None` when the filter is about words.
    fn wanted_ports(&self, app: &App) -> Option<Vec<u16>> {
        let typed = self.filter.strip_prefix(':')?;
        let exact = |port: &u16| port.to_string() == typed;
        let taken = self.ports.values().flatten().any(exact);
        let wanted = |port: &u16| if taken { exact(port) } else { port.to_string().starts_with(typed) };
        Some(self.ports.get(&app.id).into_iter().flatten().copied().filter(wanted).collect())
    }

    /// Ends the dialog when the processes are gone, or offers force when they take too long.
    fn follow_closing(&mut self, now: Instant) {
        let View::Close(closing) = &mut self.view else { return };
        let (Stage::Waiting(since), Verdict::Allowed { all, .. }) = (&closing.stage, &closing.verdict) else { return };
        let runs = |t: &&Target| self.reading.snapshot.procs.iter().any(|p| (p.pid, p.start) == (t.pid, t.start));
        let left: Vec<Target> = all.iter().filter(runs).copied().collect();
        if left.is_empty() {
            let news = fill(self.text.closed, &[&closing.name]);
            self.notify(news, now);
            self.leave_closing();
        } else if now - *since >= PATIENCE {
            closing.stage = Stage::Stubborn(left);
        }
    }

    fn leave_closing(&mut self) {
        if let View::Close(closing) = &self.view {
            self.view = *closing.back.clone();
        }
    }

    fn ask_to_close(&mut self) {
        let Some(app) = self.selected_app() else { return };
        let label = self.label(app);
        let pid = self.detail_pid.filter(|_| self.view == View::Detail);
        let verdict = verdict(app, pid, &self.reading.snapshot.procs, &label.name, self.me);
        let (name, size, on_close) = match pid {
            None => {
                let size = fill(self.text.close_size, &[&processes(app.pids.len(), self.text), &size(app.mem)]);
                (label.name, size, label.on_close)
            }
            Some(pid) => {
                let mem = self.reading.snapshot.procs.iter().find(|p| p.pid == pid).map_or(0, |p| p.mem);
                let size = fill(self.text.close_one, &[&label.name, &size(mem)]);
                (fill(self.text.process, &[&pid.to_string()]), size, String::new())
            }
        };
        let back = Box::new(self.view.clone());
        self.view = View::Close(Closing { name, size, on_close, verdict, stage: Stage::Ask, back });
    }

    fn closing_key(&mut self, key: KeyEvent) -> Action {
        let View::Close(closing) = &self.view else { return Action::None };
        match (key.code, &closing.stage, &closing.verdict) {
            (KeyCode::Char('y'), Stage::Ask, Verdict::Allowed { first, .. }) => {
                return Action::Signal { targets: first.clone(), force: false };
            }
            (KeyCode::Char('f'), Stage::Stubborn(left), _) => {
                return Action::Signal { targets: left.clone(), force: true };
            }
            (KeyCode::Esc | KeyCode::Char('n' | 'q'), ..) => self.leave_closing(),
            _ => {}
        }
        Action::None
    }

    /// The main loop sent the signal that `key` asked for.
    pub fn signalled(&mut self, result: Result<usize, String>, now: Instant) {
        if let View::Close(closing) = &mut self.view {
            closing.stage = match result {
                Ok(_) => Stage::Waiting(now),
                Err(error) => Stage::Failed(error),
            };
        }
    }

    /// Decides which apps are listed, in which order, and keeps the selection on something that exists.
    fn arrange(&mut self, now: Instant) {
        // Until the user moves, the selection rests on the heaviest app rather than following the first one seen.
        let current = self.selected.clone().filter(|_| self.moved);
        // While the user moves, every row that was on screen keeps its place.
        let held = self.held_until.is_some_and(|until| now < until);
        let place: HashMap<&str, usize> = self.rows.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
        let place = |id: &str| place.get(id).copied().filter(|_| held);
        let ordered = |mut apps: Vec<&App>| -> Vec<String> {
            // Stable sorts: those that are the same in the column keep the order of their ids, whichever way it goes.
            apps.sort_by(|a, b| if self.ascending { a.id.cmp(&b.id) } else { b.id.cmp(&a.id) });
            match self.sort {
                Sort::Name => apps.sort_by_cached_key(|app| alphabetical(&self.label(app).name)),
                Sort::What => apps.sort_by_cached_key(|app| alphabetical(&self.what(app))),
                Sort::Memory => apps.sort_by_key(|app| app.mem),
                Sort::Cpu => apps.sort_by(|a, b| a.cpu.total_cmp(&b.cpu)),
                // Most programs have the same word there, so the memory decides among them.
                Sort::Weight => apps.sort_by_key(|app| (app.weight(self.reading.snapshot.mem_total), app.mem)),
            }
            if !self.ascending {
                apps.reverse();
            }
            // Stable sort: rows that are new here keep their order and go last.
            apps.sort_by_key(|app| place(&app.id).unwrap_or(usize::MAX));
            apps.into_iter().map(|app| app.id.clone()).collect()
        };

        // Light programs share one row, except the one in use and those that had their own a moment ago.
        let was_light = |id: &str| self.light.iter().flat_map(|light| &light.parts).any(|part| part.key == id);
        let stays = |app: &App| {
            (!self.unfolded && current.as_ref() == Some(&app.id)) || (place(&app.id).is_some() && !was_light(&app.id))
        };
        let listed: Vec<&App> = self.reading.apps.iter().filter(|a| self.matches(a)).collect();
        let (light, heavy): (Vec<&App>, Vec<&App>) = listed.iter().partition(|app| app.is_light() && !stays(app));
        let gathered = self.filter.is_empty() && light.len() > 1 && !heavy.is_empty();
        let group = gathered.then(|| gather(&light));
        let rows = if gathered {
            let light = if self.unfolded { ordered(light) } else { Vec::new() };
            let light = [LIGHT.to_string()].into_iter().chain(light);
            if self.ascending && !self.sort.is_text() {
                light.chain(ordered(heavy)).collect()
            } else {
                ordered(heavy).into_iter().chain(light).collect()
            }
        } else {
            ordered(listed)
        };
        self.light = group;
        let before = std::mem::replace(&mut self.rows, rows);
        let selected = self.selected.take();
        self.selected = current
            .and_then(|id| {
                // When it ended, the closest one that is still there takes its place.
                let at = before.iter().position(|row| *row == id).unwrap_or(before.len());
                let near = before[at..].iter().chain(before[..at].iter().rev());
                std::iter::once(&id).chain(near).find(|id| self.rows.contains(id)).cloned()
            })
            .or_else(|| self.rows.first().cloned());
        if self.selected != selected {
            // The program on screen ended. Its neighbour's detail would look like the same page.
            match &mut self.view {
                View::Detail => self.view = View::List,
                View::Help(back) if **back == View::Detail => **back = View::List,
                View::Close(closing) if *closing.back == View::Detail => *closing.back = View::List,
                _ => {}
            }
        }
    }

    fn matches(&self, app: &App) -> bool {
        if let Some(ports) = self.wanted_ports(app) {
            return !ports.is_empty();
        }
        let wanted = self.filter.to_lowercase();
        let label = self.label(app);
        wanted.is_empty()
            || [&label.name, &label.what, &app.id].iter().any(|text| text.to_lowercase().contains(&wanted))
    }

    pub fn key(&mut self, key: KeyEvent, now: Instant) -> Action {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Action::Quit;
        }
        if self.typing {
            match key.code {
                KeyCode::Char(c) => self.filter.push(c),
                KeyCode::Backspace => _ = self.filter.pop(),
                KeyCode::Enter => self.typing = false,
                KeyCode::Esc => self.clear_filter(),
                KeyCode::Up | KeyCode::Down => {
                    self.typing = false;
                    return self.key(key, now);
                }
                _ => return Action::None,
            }
            self.rearrange(now);
            return if self.filter == ":" { Action::Ports } else { Action::None };
        }
        if matches!(self.view, View::Close(_)) {
            return self.closing_key(key);
        }
        if matches!(self.view, View::Diagnosis(_)) {
            return self.diagnosis_key(key, now);
        }
        if let View::Menu(picked) = self.view {
            return self.menu_key(key, picked);
        }
        if matches!(self.view, View::Options(_)) {
            return self.options_key(key, now);
        }
        if matches!(self.view, View::Update(_)) {
            return self.update_key(key, now);
        }
        let page = self.list_area.height.max(2) as isize - 1;
        match key.code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Char('?') | KeyCode::Esc if self.leave_help() => {}
            KeyCode::Char('?') => self.view = View::Help(Box::new(self.view.clone())),
            KeyCode::Esc if self.view != View::List => self.view = View::List,
            KeyCode::Esc if self.filter.is_empty() => self.view = View::Menu(0),
            KeyCode::Esc => {
                self.clear_filter();
                self.rearrange(now);
            }
            KeyCode::Up => self.step(-1, now),
            KeyCode::Down => self.step(1, now),
            KeyCode::PageUp => self.step(-page, now),
            KeyCode::PageDown => self.step(page, now),
            KeyCode::Home => self.step(-(isize::MAX / 2), now),
            KeyCode::End => self.step(isize::MAX / 2, now),
            KeyCode::Enter if self.view == View::List && self.selected.is_some() => self.open(now),
            KeyCode::Char('/') => {
                self.view = View::List;
                self.typing = true;
            }
            KeyCode::Char('a') if !matches!(self.view, View::Help(_)) => return self.diagnose(),
            KeyCode::Char('k') if !matches!(self.view, View::Help(_)) => self.ask_to_close(),
            KeyCode::Char('m') => self.sort_by(Sort::Memory, now),
            KeyCode::Char('c') => self.sort_by(Sort::Cpu, now),
            _ => {}
        }
        Action::None
    }

    fn leave_help(&mut self) -> bool {
        let View::Help(back) = &mut self.view else { return false };
        self.view = std::mem::replace(back, View::List);
        true
    }

    fn menu_key(&mut self, key: KeyEvent, picked: usize) -> Action {
        let items = self.text.menu.len();
        match key.code {
            KeyCode::Up => self.view = View::Menu((picked + items - 1) % items),
            KeyCode::Down | KeyCode::Tab => self.view = View::Menu((picked + 1) % items),
            KeyCode::Enter => return self.menu_item(picked),
            KeyCode::Char('?') => return self.menu_item(1),
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Esc => self.view = View::List,
            _ => {}
        }
        Action::None
    }

    fn menu_item(&mut self, item: usize) -> Action {
        match item {
            0 => self.open_options(menu::THEME),
            1 => self.view = View::Help(Box::new(View::Menu(1))),
            _ => return Action::Quit,
        }
        Action::None
    }

    fn open_options(&mut self, row: usize) {
        self.view = View::Options(Choosing { row, before: Box::new(self.config.clone()) });
    }

    fn options_key(&mut self, key: KeyEvent, now: Instant) -> Action {
        let View::Options(choosing) = &mut self.view else { return Action::None };
        let options = self.text.option_names.len();
        match key.code {
            KeyCode::Up => choosing.row = (choosing.row + options - 1) % options,
            KeyCode::Down | KeyCode::Tab => choosing.row = (choosing.row + 1) % options,
            KeyCode::Left => self.turn(-1),
            KeyCode::Right => self.turn(1),
            KeyCode::Char('u') => return self.look(now),
            KeyCode::Enter => {
                let before = choosing.before.clone();
                self.view = View::List;
                if *before != self.config {
                    return Action::Save(before);
                }
            }
            KeyCode::Esc => {
                self.config = *choosing.before.clone();
                self.text = Text::of(&self.config.language());
                self.view = View::Menu(0);
            }
            _ => {}
        }
        Action::None
    }

    /// For a new version, because the user asked.
    fn look(&mut self, now: Instant) -> Action {
        // Until the user opens telltop again, this one is still the old version.
        let news = self.installed.map_or(News::Looking, News::Installed);
        let action = if news == News::Looking { Action::AskGithub } else { Action::None };
        self.view = View::Update(Updating { news, back: Box::new(self.view.clone()), from: now });
        action
    }

    /// Changes the picked option.
    fn turn(&mut self, by: isize) {
        let View::Options(choosing) = &self.view else { return };
        menu::turn(&mut self.config, &choosing.before, choosing.row, by);
        self.text = Text::of(&self.config.language());
    }

    /// The main loop wrote the options that `Action::Save` asked for. They are in use even when that failed.
    pub fn saved(&mut self, result: Result<(), String>, now: Instant) {
        let news = match result {
            Ok(()) => self.text.saved.into(),
            Err(error) => fill(self.text.not_saved, &[&error]),
        };
        self.notify(news, now);
    }

    pub fn mouse(&mut self, mouse: MouseEvent, now: Instant) -> Action {
        let click = mouse.kind == MouseEventKind::Down(MouseButton::Left);
        if click && matches!(self.view, View::Menu(_) | View::Options(_)) {
            return self.click(mouse.column, mouse.row, now);
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.step(-3, now),
            MouseEventKind::ScrollDown => self.step(3, now),
            MouseEventKind::Down(MouseButton::Left) if self.view == View::List => {
                let at = (mouse.column, mouse.row).into();
                if let Some((sort, _)) = self.heads.iter().find(|(_, head)| head.contains(at)) {
                    self.sort_by(*sort, now);
                    return Action::None;
                }
                if !self.list_area.contains(at) {
                    return Action::None;
                }
                let at = self.scroll + (mouse.row - self.list_area.y) as usize;
                let Some(id) = self.rows.get(at).cloned() else { return Action::None };
                if self.selected.as_ref() == Some(&id) && self.moved {
                    self.open(now);
                } else {
                    self.select(id, now);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// On the menu or the options.
    fn click(&mut self, column: u16, row: u16, now: Instant) -> Action {
        let Some(at) = self.spots.iter().position(|spot| spot.contains((column, row).into())) else {
            return Action::None;
        };
        if matches!(self.view, View::Menu(_)) {
            return self.menu_item(at);
        }
        if at == menu::VERSION && column >= self.spots[at].x + menu::LOOK_AT {
            return self.look(now);
        }
        let left = self.spots[at].x + menu::VALUE_AT;
        if let View::Options(choosing) = &mut self.view {
            choosing.row = at;
        }
        if column >= left {
            self.turn(if column < left + 2 { -1 } else { 1 });
        }
        Action::None
    }

    fn open(&mut self, now: Instant) {
        if self.selected.as_deref() == Some(LIGHT) {
            self.unfolded = !self.unfolded;
            self.rearrange(now);
            // As many of them as fit, below the row that was just opened.
            self.scroll = self.rows.iter().position(|id| id == LIGHT).unwrap_or(0);
            return;
        }
        self.detail_scroll = 0;
        self.detail_pid = None;
        self.view = View::Detail;
    }

    fn select(&mut self, id: String, now: Instant) {
        self.selected = Some(id);
        self.detail_scroll = 0;
        self.detail_pid = None;
        self.moved = true;
        self.held_until = Some(now + HOLD);
    }

    /// Moves the selection in the list, or among the processes of the detail.
    fn step(&mut self, by: isize, now: Instant) {
        match self.view {
            View::List => {}
            View::Detail => return self.step_process(by),
            View::Help(_)
            | View::Menu(_)
            | View::Options(_)
            | View::Close(_)
            | View::Diagnosis(_)
            | View::Update(_) => return,
        }
        let Some(last) = self.rows.len().checked_sub(1) else { return };
        let at = self.selected.as_ref().and_then(|id| self.rows.iter().position(|row| row == id)).unwrap_or(0);
        self.select(self.rows[at.saturating_add_signed(by).min(last)].clone(), now);
    }

    /// Above the first process is the program as a whole.
    fn step_process(&mut self, by: isize) {
        let Some(app) = self.selected_app() else { return };
        let pids: Vec<i32> = self.processes(app).iter().map(|p| p.pid).collect();
        let line = self.detail_pid.and_then(|pid| pids.iter().position(|p| *p == pid)).map_or(0, |at| at + 1);
        let line = line.saturating_add_signed(by).min(pids.len());
        self.detail_pid = line.checked_sub(1).map(|at| pids[at]);
    }

    /// The heaviest first or from A to Z, and the other way around when the list is already sorted by it.
    fn sort_by(&mut self, sort: Sort, now: Instant) {
        self.ascending = if self.sort == sort { !self.ascending } else { sort.is_text() };
        self.sort = sort;
        self.moved = false;
        self.rearrange(now);
    }

    fn clear_filter(&mut self) {
        self.filter.clear();
        self.typing = false;
    }

    /// Processes of an app in the order the detail lists them.
    pub fn processes(&self, app: &App) -> Vec<&Proc> {
        let mut procs: Vec<&Proc> =
            self.reading.snapshot.procs.iter().filter(|p| app.pids.binary_search(&p.pid).is_ok()).collect();
        procs.sort_by_key(|p| (std::cmp::Reverse(p.mem), p.pid));
        procs
    }

    /// Starts a question, unless one is already waiting for its answer.
    fn diagnose(&mut self) -> Action {
        if matches!(&self.view, View::Diagnosis(Diagnosing { answer: Answer::Waiting, .. })) {
            return Action::None;
        }
        self.questions += 1;
        let answer = if self.config.ai() { Answer::Waiting } else { Answer::Off };
        self.view = View::Diagnosis(Diagnosing { id: self.questions, answer, picked: 0 });
        if self.config.ai() { Action::Diagnose(self.questions) } else { Action::None }
    }

    pub fn diagnosed(&mut self, id: u64, answer: Result<Diagnosis, String>) {
        // The user may have left, or asked again since.
        if let View::Diagnosis(diagnosing) = &mut self.view
            && diagnosing.id == id
        {
            diagnosing.answer = answer.map_or_else(Answer::Failed, Answer::Ready);
        }
    }

    fn diagnosis_key(&mut self, key: KeyEvent, now: Instant) -> Action {
        let View::Diagnosis(diagnosing) = &mut self.view else { return Action::None };
        let tips: &[Suggestion] = if let Answer::Ready(ready) = &diagnosing.answer { &ready.suggestions } else { &[] };
        match key.code {
            KeyCode::Up => diagnosing.picked = diagnosing.picked.saturating_sub(1),
            KeyCode::Down => diagnosing.picked = (diagnosing.picked + 1).min(tips.len().saturating_sub(1)),
            KeyCode::Enter if diagnosing.answer == Answer::Off => self.open_options(menu::PROVIDER),
            KeyCode::Enter | KeyCode::Char('k') => {
                let Some(id) = tips.get(diagnosing.picked).map(|tip| tip.app_id.clone()) else { return Action::None };
                if self.app(&id).is_none() {
                    return Action::None;
                }
                // A filter could hide the program, and what is hidden cannot stay selected.
                self.clear_filter();
                self.rearrange(now);
                self.select(id, now);
                if key.code == KeyCode::Enter { self.open(now) } else { self.ask_to_close() }
            }
            KeyCode::Char('a') => return self.diagnose(),
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Esc => self.view = View::List,
            _ => {}
        }
        Action::None
    }

    /// What GitHub or the installer said.
    pub fn news(&mut self, news: News, now: Instant) {
        if let News::Installed(version) = news {
            self.installed = Some(version);
        }
        if let View::Update(updating) = &mut self.view {
            // Whatever the dialog is not waiting for came too late.
            let waiting = match updating.news {
                News::Looking => true,
                News::Installing(_) => matches!(news, News::Installed(_) | News::Failed(_)),
                _ => false,
            };
            if waiting {
                updating.news = news;
            }
        } else if matches!(news, News::Out(_)) && self.is_untouched() {
            let from = now + Duration::from_millis(500);
            self.view = View::Update(Updating { news, back: Box::new(View::List), from });
        } else if news != News::Newest {
            self.notify(news.words(self.text), now);
        }
    }

    /// The list is on the screen, and the user did nothing with it so far.
    fn is_untouched(&self) -> bool {
        self.view == View::List && self.filter.is_empty() && !self.typing && !self.moved
    }

    fn update_key(&mut self, key: KeyEvent, now: Instant) -> Action {
        let View::Update(updating) = &mut self.view else { return Action::None };
        if now < updating.from {
            return Action::None;
        }
        match (key.code, &updating.news, &self.way) {
            (KeyCode::Enter, News::Out(version), Way::Itself(folder)) => {
                let version = *version;
                updating.news = News::Installing(version);
                return Action::Install(version, folder.clone());
            }
            (KeyCode::Enter, News::Installed(_), Way::Itself(folder)) => return Action::Reopen(folder.join("telltop")),
            (KeyCode::Char('q'), ..) => return Action::Quit,
            (KeyCode::Esc, news, way) => {
                let later = matches!((news, way), (News::Out(_), Way::Itself(_))) && *updating.back == View::List;
                self.view = *updating.back.clone();
                if later {
                    self.notify(self.text.update_later.into(), now);
                }
            }
            _ => {}
        }
        Action::None
    }

    pub fn notify(&mut self, text: String, now: Instant) {
        self.notice = Some((text, now + NOTICE));
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_ref().map(|(text, _)| text.as_str())
    }

    /// The user asked for a different list, so the old order no longer holds.
    fn rearrange(&mut self, now: Instant) {
        self.held_until = None;
        self.arrange(now);
    }

    pub fn app(&self, id: &str) -> Option<&App> {
        self.reading.apps.iter().find(|a| a.id == id)
    }

    /// What a row shows. Only for drawing: the light programs together are not something to act on.
    pub fn row(&self, id: &str) -> Option<&App> {
        self.app(id).or(self.light.as_ref().filter(|light| light.id == id))
    }

    pub fn selected_app(&self) -> Option<&App> {
        self.app(self.selected.as_deref()?)
    }

    pub fn label(&self, app: &App) -> Label {
        if app.id == LIGHT {
            let what = if self.unfolded { self.text.light_open } else { self.text.light_closed };
            let name = fill(self.text.light, &[&app.parts.len().to_string()]);
            return Label { name, what: what.into(), ..Default::default() };
        }
        self.labels.get(&app.id).cloned().unwrap_or_else(|| {
            // Shown for a moment at start-up, while names are being looked up.
            let name = app.id.split_once(':').map_or(app.id.as_str(), |(_, name)| name);
            Label { name: clean(name), ..Default::default() }
        })
    }

    /// What a program is, or what little is known about it when nothing explains it.
    pub fn what(&self, app: &App) -> String {
        let what = self.label(app).what;
        if what.is_empty() { draw::kind_text(app, self.text) } else { what }
    }
}

/// The light programs as one, with a part for each. Give the heaviest first.
fn gather(light: &[&App]) -> App {
    let part = |app: &&App| Part {
        key: app.id.clone(),
        pids: app.pids.clone(),
        cpu: app.cpu,
        mem: app.mem,
        ..Default::default()
    };
    let mut pids: Vec<i32> = light.iter().flat_map(|app| app.pids.iter().copied()).collect();
    pids.sort_unstable();
    App {
        id: LIGHT.into(),
        pids,
        cpu: light.iter().map(|app| app.cpu).sum(),
        mem: light.iter().map(|app| app.mem).sum(),
        swap: light.iter().map(|app| app.swap).sum(),
        parts: light.iter().map(part).collect(),
        ..Default::default()
    }
}

pub fn processes(count: usize, text: &Text) -> String {
    if count == 1 { text.one_process.into() } else { fill(text.processes, &[&count.to_string()]) }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ai::Advice;
    use crate::config::{Provider, Update};
    use crate::group::{Kind, Uses};
    use crate::sensors::Battery;
    use ratatui::buffer::{Buffer, Cell};
    use ratatui::style::{Color, Modifier};
    use ratatui::{Terminal, backend::TestBackend};

    pub const GB: u64 = 1 << 30;
    const ME: Me = Me { pid: 99999, uid: 1000 };

    /// Without it, the tests would follow the language of the machine.
    pub fn english() -> Config {
        Config { language: "en".into(), ..Default::default() }
    }
    pub fn app(id: &str, mem_mb: u64, cpu: f64) -> App {
        let kind = if id.starts_with("desktop:") { Kind::Desktop } else { Kind::Program };
        App { id: id.into(), kind, pids: vec![1], roots: vec![1], cpu, mem: mem_mb << 20, ..Default::default() }
    }
    pub fn part(key: &str, pids: Vec<i32>, mem_mb: u64) -> Part {
        Part { key: key.into(), pids, mem: mem_mb << 20, ..Default::default() }
    }
    pub fn reading(apps: Vec<App>) -> Arc<Reading> {
        let snapshot = Snapshot {
            mem_total: 32 * GB,
            mem_used: 11 * GB,
            cpu: 12.0,
            cores: vec![12.0; 16],
            temp: Some(58.0),
            disks: vec![crate::collect::Disk { mount: "/".into(), total: 500 * GB, used: 305 * GB }],
            ..Default::default()
        };
        Arc::new(Reading { snapshot, apps })
    }
    pub fn press(ui: &mut Ui, code: KeyCode, now: Instant) -> Action {
        ui.key(KeyEvent::new(code, KeyModifiers::NONE), now)
    }
    pub fn screen(ui: &mut Ui, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, ui, &Theme::plain())).unwrap();
        terminal.backend().to_string()
    }
    fn started(apps: Vec<App>) -> (Ui, Instant) {
        let mut ui = Ui::new(ME, english());
        let now = Instant::now();
        ui.update(reading(apps), now);
        (ui, now)
    }

    #[test]
    fn heaviest_first_and_c_sorts_by_cpu() {
        let (mut ui, now) =
            started(vec![app("program:a", 10, 9.0), app("program:b", 900, 0.0), app("program:c", 50, 3.0)]);
        assert_eq!(ui.rows, ["program:b", "program:c", "program:a"]);
        press(&mut ui, KeyCode::Char('c'), now);
        assert_eq!(ui.rows, ["program:a", "program:c", "program:b"]);
        press(&mut ui, KeyCode::Char('m'), now);
        assert_eq!(ui.rows, ["program:b", "program:c", "program:a"]);
    }

    #[test]
    fn the_same_key_again_turns_the_order_around() {
        let (mut ui, now) =
            started(vec![app("program:a", 10, 9.0), app("program:b", 900, 0.0), app("program:c", 50, 3.0)]);
        press(&mut ui, KeyCode::Char('m'), now);
        assert_eq!(ui.rows, ["program:a", "program:c", "program:b"]);
        assert!(screen(&mut ui, 100, 30).contains("Memory▴"));
        press(&mut ui, KeyCode::Char('m'), now);
        assert_eq!(ui.rows, ["program:b", "program:c", "program:a"]);
        assert!(screen(&mut ui, 100, 30).contains("Memory▾"));
        press(&mut ui, KeyCode::Char('m'), now);
        press(&mut ui, KeyCode::Char('c'), now);
        assert_eq!(ui.rows, ["program:a", "program:c", "program:b"], "another column starts with the heaviest");
        press(&mut ui, KeyCode::Char('c'), now);
        assert_eq!(ui.rows, ["program:b", "program:c", "program:a"]);
    }

    #[test]
    fn a_click_on_the_name_of_a_column_sorts_by_it_and_another_turns_it_around() {
        for width in [60, 72, 100, 160] {
            // In the order of their weight, which is not that of any other column.
            let (mut ui, now) =
                started(vec![app("program:a", 50, 9.0), app("program:b", 900, 0.0), app("program:c", 60, 3.0)]);
            for (id, name, what) in [("a", "Zebra", "Calls"), ("b", "Álbum", "Pictures"), ("c", "editor", "Books")] {
                let label = Label { name: name.into(), what: what.into(), ..Default::default() };
                ui.labels.insert(format!("program:{id}"), label);
            }
            let columns = [
                ("App", ["bca", "acb"], '▴'),
                ("What it is", ["cab", "bac"], '▴'),
                ("Memory", ["bca", "acb"], '▾'),
                ("CPU", ["acb", "bca"], '▾'),
                ("Weight", ["abc", "cba"], '▾'),
            ];
            for (name, orders, first) in columns {
                for (order, mark) in orders.into_iter().zip([first, if first == '▴' { '▾' } else { '▴' }]) {
                    let head = |text: &str| {
                        let is_head = |l: &&str| l.contains("What it is") && l.contains("Weight");
                        text.lines().enumerate().find(|(_, l)| is_head(l)).map(|(y, l)| (y, l.to_string())).unwrap()
                    };
                    let (row, line) = head(&screen(&mut ui, width, 30));
                    // The first character of a line is a quotation mark.
                    let column = line[..line.find(name).unwrap()].chars().count() as u16 - 1;
                    let kind = MouseEventKind::Down(MouseButton::Left);
                    ui.mouse(MouseEvent { kind, column, row: row as u16, modifiers: KeyModifiers::NONE }, now);
                    let rows: String = ui.rows.iter().map(|id| id.trim_start_matches("program:")).collect();
                    assert_eq!(rows, order, "{name} at {width}");
                    let (_, line) = head(&screen(&mut ui, width, 30));
                    // Without room after it, the arrow of the last column is before its name.
                    let marked = [format!("{name}{mark}"), format!("{mark}{name}")];
                    assert!(line.contains(&marked[0]) || width < 74 && line.contains(&marked[1]), "{width}: {line}");
                    assert_eq!(line.matches(['▴', '▾']).count(), 1, "{line}");
                }
            }
        }
    }

    #[test]
    fn the_light_programs_stay_last_in_the_alphabet() {
        let (mut ui, now) = started(mixed());
        ui.sort_by(Sort::Name, now);
        assert_eq!(ui.rows, ["program:big", "program:busy", LIGHT]);
        ui.sort_by(Sort::Name, now);
        assert_eq!(ui.rows, ["program:busy", "program:big", LIGHT]);
    }

    #[test]
    fn the_light_programs_come_first_when_the_lightest_do() {
        let (mut ui, now) = started(mixed());
        press(&mut ui, KeyCode::Char('m'), now);
        assert_eq!(ui.rows, [LIGHT, "program:busy", "program:big"]);
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(ui.rows, [LIGHT, "program:b", "program:a", "program:busy", "program:big"]);

        // While the user moves, neither one that gets light nor one that was light changes places.
        press(&mut ui, KeyCode::Down, now);
        let mut calm = mixed();
        calm[1].cpu = 0.0;
        ui.update(reading(calm.clone()), now + Duration::from_secs(1));
        assert_eq!(ui.rows, [LIGHT, "program:b", "program:a", "program:busy", "program:big"]);
        ui.update(reading(calm), now + Duration::from_secs(20));
        assert_eq!(ui.rows, [LIGHT, "program:b", "program:busy", "program:a", "program:big"]);
    }

    #[test]
    fn order_holds_while_moving_and_catches_up_afterwards() {
        let (mut ui, now) =
            started(vec![app("program:a", 300, 0.0), app("program:b", 200, 0.0), app("program:c", 100, 0.0)]);
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(ui.selected.as_deref(), Some("program:b"));

        // b shrinks, a ends, d starts and is the heaviest.
        let later = || vec![app("program:b", 50, 0.0), app("program:c", 100, 0.0), app("program:d", 900, 0.0)];
        ui.update(reading(later()), now + Duration::from_secs(2));
        assert_eq!(ui.rows, ["program:b", "program:c", "program:d"], "known rows stay put, new ones go last");
        ui.update(reading(later()), now + Duration::from_secs(8));
        assert_eq!(ui.rows, ["program:d", "program:c", "program:b"]);
        assert_eq!(ui.selected.as_deref(), Some("program:b"), "the selection follows the program, not the line");
    }

    #[test]
    fn when_the_selected_program_ends_a_neighbour_is_selected() {
        let (mut ui, now) =
            started(vec![app("program:a", 300, 0.0), app("program:b", 200, 0.0), app("program:c", 100, 0.0)]);
        press(&mut ui, KeyCode::Down, now);
        ui.update(reading(vec![app("program:a", 300, 0.0), app("program:c", 100, 0.0)]), now);
        assert_eq!(ui.selected.as_deref(), Some("program:c"));
        ui.update(reading(vec![]), now);
        assert_eq!(ui.selected, None);
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::None);
    }

    #[test]
    fn filter_looks_at_name_explanation_and_id() {
        let (mut ui, now) =
            started(vec![app("program:a", 300, 0.0), app("program:redis", 200, 0.0), app("program:c", 100, 0.0)]);
        ui.labels.insert(
            "program:a".into(),
            Label { name: "Web Browser".into(), what: "Opens pages".into(), ..Default::default() },
        );
        let filter = |ui: &mut Ui, text: &str| {
            press(ui, KeyCode::Char('/'), now);
            text.chars().for_each(|c| _ = press(ui, KeyCode::Char(c), now));
            ui.rows.clone()
        };
        assert_eq!(filter(&mut ui, "BROWSER"), ["program:a"]);
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.rows.len(), 3, "Esc clears the filter");
        assert_eq!(filter(&mut ui, "pages"), ["program:a"]);
        press(&mut ui, KeyCode::Esc, now);
        // q and k are letters here, not commands.
        assert_eq!(filter(&mut ui, "redisqk"), [""; 0]);
        press(&mut ui, KeyCode::Backspace, now);
        press(&mut ui, KeyCode::Backspace, now);
        assert_eq!(ui.rows, ["program:redis"]);
        press(&mut ui, KeyCode::Enter, now);
        assert!(!ui.typing);
        assert_eq!(ui.rows, ["program:redis"], "Enter keeps the filter");
    }

    #[test]
    fn a_colon_looks_for_a_port() {
        let (mut ui, now) =
            started(vec![app("program:db", 300, 0.0), app("program:web", 200, 0.0), app("program:p80", 100, 0.0)]);
        let ports = |web: &[u16]| {
            HashMap::from([("program:db".to_string(), vec![5432]), ("program:web".to_string(), web.to_vec())])
        };
        press(&mut ui, KeyCode::Char('/'), now);
        assert_eq!(press(&mut ui, KeyCode::Char(':'), now), Action::Ports, "what is known may be old");
        assert_eq!(ui.rows, [""; 0]);
        ui.listening(ports(&[80, 443, 8080]), now);
        assert_eq!(ui.rows, ["program:db", "program:web"], "as soon as the answer comes");

        let row = |ui: &mut Ui, name: &str| {
            screen(ui, 60, 16).lines().find(|l| l.contains(name)).map(String::from).unwrap_or_default()
        };
        assert!(row(&mut ui, "db").contains("Port 5432  "), "{}", row(&mut ui, "db"));
        assert_eq!(press(&mut ui, KeyCode::Char('8'), now), Action::None);
        assert_eq!(ui.rows, ["program:web"], "80 and 8080 start with it");
        let text = screen(&mut ui, 120, 30);
        assert!(text.contains("Ports 80 and 8080  Program, 1 process"), "{text}");
        press(&mut ui, KeyCode::Char('0'), now);
        let text = screen(&mut ui, 120, 30);
        assert!(text.contains("Port 80  Program"), "the exact one leaves the others out: {text}");
        press(&mut ui, KeyCode::Char('1'), now);
        assert_eq!(ui.rows, [""; 0], "nobody is there");
        ui.listening(ports(&[80, 443, 801]), now);
        assert_eq!(ui.rows, ["program:web"]);

        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.rows.len(), 3);
        assert!(!screen(&mut ui, 120, 30).contains("Port"), "only when asked for");
    }

    #[test]
    fn a_port_is_never_cut_in_a_narrow_list() {
        for text in Text::ALL {
            let mut ui = Ui::new(ME, Config { language: text.tag.into(), ..Default::default() });
            let now = Instant::now();
            ui.update(reading(vec![app("program:db", 300, 0.0)]), now);
            ui.listening(HashMap::from([("program:db".to_string(), vec![55432])]), now);
            press(&mut ui, KeyCode::Char('/'), now);
            press(&mut ui, KeyCode::Char(':'), now);
            let screen = screen(&mut ui, 60, 16);
            assert!(screen.contains(&format!("{}  ", fill(text.port, &["55432"]))), "{screen}");
        }
    }

    #[test]
    fn no_remark_cuts_a_port() {
        for text in Text::ALL {
            let mut ui = Ui::new(ME, Config { language: text.tag.into(), ..Default::default() });
            let now = Instant::now();
            ui.update(reading(vec![App { unused: Some(23 * 3600), ..app("program:db", 300, 0.0) }]), now);
            ui.listening(HashMap::from([("program:db".to_string(), vec![22199, 33305, 33965, 35035, 47197])]), now);
            press(&mut ui, KeyCode::Char('/'), now);
            press(&mut ui, KeyCode::Char(':'), now);
            let ports = fill(text.ports, &[&fill(text.and_more, &["22199, 33305", "3"])]);
            for width in 90..=200 {
                let screen = screen(&mut ui, width, 16);
                assert!(screen.contains(&format!("{ports}  ")), "{width} columns: {screen}");
            }
        }
    }

    #[test]
    fn that_nobody_uses_a_program_may_cut_its_explanation() {
        for text in Text::ALL {
            let mut ui = Ui::new(ME, Config { language: text.tag.into(), ..Default::default() });
            let agent = App { unused: Some(23 * 3600), ..app("program:agent", 1000, 0.0) };
            ui.update(reading(vec![agent]), Instant::now());
            // As long as they get in the catalogue.
            let label = Label { name: "Agent".into(), what: "explained ".repeat(4)[..34].into(), ..Default::default() };
            ui.labels.insert("program:agent".into(), label);
            for (width, shows) in [(60, false), (80, false), (90, true), (100, true), (120, true), (160, true)] {
                let screen = screen(&mut ui, width, 30);
                let row = screen.lines().find(|l| l.contains("▸ Agent")).unwrap();
                assert_eq!(row.contains(&fill(text.unused, &["23h"])), shows, "{width} columns, {}: {row}", text.tag);
                assert!(row.contains("explained"), "{row}");
            }
        }
    }

    #[test]
    fn a_long_name_inside_does_not_push_the_numbers_away() {
        let folder = format!("folder:~/{}", "long-name-of-a-project-".repeat(4));
        let mut agent = app("program:agent", 1000, 12.3);
        agent.parts = vec![part(&folder, vec![1], 900), part("folder:~", vec![2], 100)];
        let (mut ui, _) = started(vec![agent]);
        for width in [60, 100, 120, 149, 200] {
            let screen = screen(&mut ui, width, 30);
            let row = screen.lines().find(|l| l.contains("▸")).unwrap();
            assert!(row.contains("12.3%") && row.contains("medium"), "{width}: {row}");
            assert!(width < 120 || row.contains("90% in long-name"), "{width}: {row}");
        }
    }

    #[test]
    fn the_detail_says_where_a_program_listens() {
        let (mut ui, now) = started(vec![app("program:web", 200, 0.0)]);
        press(&mut ui, KeyCode::Enter, now);
        assert!(!screen(&mut ui, 60, 30).contains("Port"));
        for (ports, want) in [
            (&[5432][..], "Port 5432."),
            (&[80, 443], "Ports 80 and 443."),
            (&[22199, 33305, 33965, 35035, 47197], "Ports 22199, 33305 and 3 more."),
        ] {
            ui.listening(HashMap::from([("program:web".to_string(), ports.to_vec())]), now);
            let text = screen(&mut ui, 60, 30);
            assert!(text.lines().any(|l| l.contains(&format!("│ {want}  "))), "{want} in {text}");
        }
    }

    #[test]
    fn the_detail_says_what_else_a_program_uses() {
        let mut web = app("program:web", 300, 0.0);
        (web.uses.net, web.uses.disk) = (2.6 * 1048576.0, 120.0 * 1048576.0);
        let (mut ui, now) = started(vec![web, app("program:calm", 200, 0.0)]);
        press(&mut ui, KeyCode::Enter, now);
        let text = screen(&mut ui, 80, 24);
        assert!(text.contains("│ Also uses: disk 120 MB/s, network 2.6 MB/s. "), "{text}");
        ui.listening(HashMap::from([("program:web".to_string(), vec![443, 80])]), now);
        assert!(screen(&mut ui, 80, 24).contains("│ Ports 443 and 80. Also uses: disk 120 MB/s, network 2.6 MB/s. "));
        press(&mut ui, KeyCode::Esc, now);
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Enter, now);
        assert!(!screen(&mut ui, 80, 24).contains("Also uses"));
    }

    #[test]
    fn the_detail_says_how_much_of_the_graphics_card_a_program_uses() {
        let mut game = app("program:game", 300, 0.0);
        let mut line = |gpu: f64, gpu_mem: u64| {
            (game.uses.gpu, game.uses.gpu_mem) = (gpu, gpu_mem);
            let (mut ui, now) = started(vec![game.clone()]);
            press(&mut ui, KeyCode::Enter, now);
            let text = screen(&mut ui, 80, 24);
            let line = text.lines().find(|line| line.contains("Also uses"));
            line.map(|line| line.trim_matches(['"', '│', ' ']).to_string())
        };
        assert_eq!(line(13.4, 2150 << 20).unwrap(), "Also uses: GPU 13%, 2.1 GB of video memory.");
        assert_eq!(line(0.6, 0).unwrap(), "Also uses: GPU 1%.");
        assert_eq!(line(0.4, 90 << 20).unwrap(), "Also uses: 90 MB of video memory.");
        assert_eq!(line(0.4, 400 << 10), None);
    }

    #[test]
    fn a_number_stays_on_the_line_of_its_unit() {
        let wrap = draw::wrap;
        assert_eq!(wrap("Also uses: disk 37.8 MB/s.", 22), ["Also uses: disk", "37.8 MB/s."]);
        assert_eq!(wrap("It gives back 2.1 GB of memory", 17), ["It gives back", "2.1 GB of memory"]);
        assert_eq!(wrap("It has 3 processes", 9), ["It has 3", "processes"]);
    }

    /// The meters with this name: how many blocks are full, and the percentage beside them.
    fn meters_of(text: &str, name: &str) -> Vec<(usize, String)> {
        let cells = text.lines().flat_map(|line| line.split('│'));
        let meters = cells.filter_map(|cell| cell.strip_prefix(&format!(" {name} "))?.split_once('%'));
        let meters = meters.map(|(meter, _)| meter.rsplit_once([' ', '·', '■']).unwrap());
        meters.map(|(blocks, percent)| (blocks.matches('■').count(), format!("{percent}%"))).collect()
    }

    #[test]
    fn without_room_for_its_own_the_graphics_card_is_a_guest_of_the_other_cards() {
        let (mut ui, now) = started(vec![]);
        let mut show = |temps: [Option<f64>; 2], gpu: Option<f64>, gpu_mem: Option<(u64, u64)>, width: u16| {
            let [temp, gpu_temp] = temps;
            let snapshot = Snapshot { cpu: 39.0, temp, gpu, gpu_temp, gpu_mem, ..reading(vec![]).snapshot.clone() };
            ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
            screen(&mut ui, width, 16)
        };
        let mut title = |temps, width| borders(&show(temps, Some(13.0), None, width), ABOVE)[0].clone();
        for width in [60, 80, 109] {
            assert_eq!(title([Some(58.0), Some(50.0)], width), " CPU  58°C  GPU  50°C ");
            assert_eq!(title([Some(58.0), None], width), " CPU  58°C ", "its meter has its name");
            assert_eq!(title([None, Some(50.0)], width), " CPU  GPU  50°C ");
            assert_eq!(title([None, None], width), " CPU ");
        }
        assert_eq!(title([Some(98.0), Some(101.0)], 60), " CPU 98°C GPU 101°C ", "closer before any of it goes");

        for width in [60, 100, 109] {
            let text = show([None, None], Some(13.0), None, width);
            assert_eq!(meters_of(&text, "CPU")[0].1, "39%", "{text}");
            assert_eq!(meters_of(&text, "GPU").len(), 1, "it shares the RAM, which has its meter:\n{text}");
            assert_eq!(meters_of(&text, "GPU")[0].1, "13%");
            let text = show([None, None], Some(13.0), Some((2 * GB, 8 * GB)), width);
            let shares: Vec<String> = meters_of(&text, "GPU").into_iter().map(|meter| meter.1).collect();
            assert_eq!(shares, ["13%", "25%"], "beside the CPU, and beside the RAM:\n{text}");
            let text = show([None, None], None, None, width);
            assert_eq!((meters_of(&text, "CPU").len(), meters_of(&text, "Used").len()), (0, 2), "{text}");
        }
    }

    #[test]
    fn a_wide_screen_has_a_card_for_the_graphics_card() {
        let (mut ui, now) = started(vec![]);
        let mut show = |gpu: Option<f64>, gpu_mem: Option<(u64, u64)>, width: u16| {
            let snapshot = Snapshot { gpu, gpu_mem, gpu_temp: Some(71.0), ..reading(vec![]).snapshot.clone() };
            let mut game = app("program:Game", 900, 2.0);
            game.uses.gpu = 60.0;
            ui.update(Arc::new(Reading { snapshot, apps: vec![game] }), now);
            screen(&mut ui, width, 16)
        };
        let shares = |text: &str, name: &str| meters_of(text, name).into_iter().map(|m| m.1).collect::<Vec<_>>();
        for width in [110, 160, 200] {
            let text = show(Some(80.0), Some((2 * GB, 8 * GB)), width);
            let titles = borders(&text, ABOVE);
            assert_eq!(titles[..2], [" CPU  58°C ", " GPU  71°C "], "{width}");
            assert_eq!(borders(&text, BELOW)[..2], ["", " Game 60% "], "{width}");
            assert_eq!(shares(&text, "Used"), ["12%", "80%", "34%"], "CPU, graphics card and RAM:\n{text}");
            assert_eq!(shares(&text, "Memory"), ["25%"], "its memory is on its own card:\n{text}");
            assert!(shares(&text, "GPU").is_empty());
            assert_eq!(titles.len(), 4);
        }
        assert!(shares(&show(Some(80.0), None, 160), "Memory").is_empty(), "it shares the RAM, which has its card");
        assert_eq!(borders(&show(None, None, 160), ABOVE).len(), 3, "there is none");
        assert_eq!(borders(&show(Some(80.0), None, 109), ABOVE).len(), 3, "there is no room");
    }

    #[test]
    fn a_card_has_its_name_and_its_heat_on_top_and_each_percentage_beside_its_meter() {
        for text in Text::ALL {
            let (mut ui, now) = started(vec![]);
            ui.text = text;
            let (gpu, gpu_temp, gpu_mem) = (Some(100.0), Some(71.0), Some((8 * GB, 8 * GB)));
            let disk_temp = Some(45.0);
            let calm = reading(vec![]).snapshot.clone();
            let snapshot = Snapshot { cpu: 100.0, mem_used: 32 * GB, gpu, gpu_temp, gpu_mem, disk_temp, ..calm };
            ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
            for (width, height) in [(60, 16), (80, 24), (100, 30), (110, 30), (120, 40), (160, 45), (240, 60)] {
                let drawn = screen(&mut ui, width, height);
                let titles = borders(&drawn, ABOVE);
                let (ours, [memory, disk]) = titles.split_last_chunk().unwrap();
                assert_eq!(*memory, format!(" {} ", text.memory), "{width}");
                let long = format!(" {}  45°C ", text.disk_and_net);
                assert!(*disk == long || *disk == format!(" {}  45°C ", text.disk), "{width}: {disk}");
                let wanted: &[&str] =
                    if width < 110 { &[" CPU  58°C  GPU  71°C "] } else { &[" CPU  58°C ", " GPU  71°C "] };
                assert_eq!(ours, wanted, "{width}");
                let first = meters_of(&drawn, if width < 110 { "CPU" } else { text.used })[0].clone();
                assert!(first.0 > 3 && first.1 == "100%", "{width}: {first:?}\n{drawn}");
            }
        }
    }

    #[test]
    fn a_tall_and_wide_screen_has_numbers_for_the_threads() {
        let (mut ui, now) = started(vec![]);
        for gpu in [None, Some(13.0)] {
            let snapshot = Snapshot { gpu, ..reading(vec![]).snapshot.clone() };
            ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
            for width in [150, 160, 200] {
                let text = screen(&mut ui, width, 40);
                assert!(text.contains(" 15 ") && !text.contains("Threads"), "{width}:\n{text}");
            }
        }
        assert!(screen(&mut ui, 110, 40).contains("Threads ▁"), "one bar for each where there is no room");
    }

    #[test]
    fn a_small_screen_hides_no_busy_thread() {
        let (mut ui, now) = started(vec![]);
        for (threads, gpu) in [(12, None), (16, Some(13.0)), (64, Some(13.0)), (256, None)] {
            for busy in [0, threads / 2, threads - 1] {
                let mut cores = vec![0.0; threads];
                cores[busy] = 100.0;
                let snapshot = Snapshot { cores, gpu, ..reading(vec![]).snapshot.clone() };
                ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
                for width in [60, 80, 100] {
                    let text = screen(&mut ui, width, 16);
                    assert_eq!(text.matches('█').count(), 1, "{busy} of {threads}, {width}:\n{text}");
                }
            }
        }
    }

    #[test]
    fn the_help_shows_how_to_look_for_a_port_in_every_language() {
        for text in Text::ALL {
            let mut ui = Ui::new(ME, Config { language: text.tag.into(), ..Default::default() });
            press(&mut ui, KeyCode::Char('?'), Instant::now());
            let screen = screen(&mut ui, 60, 16);
            for row in text.help_rows {
                assert!(screen.contains(row), "{row:?} is cut: {screen}");
            }
            assert!(text.help_rows[4].contains(":3000"), "{}", text.tag);
        }
    }

    /// Two that weigh, by memory and by CPU, and two that do not.
    fn mixed() -> Vec<App> {
        vec![
            app("program:big", 900, 0.0),
            app("program:busy", 5, 2.0),
            app("program:a", 9, 0.1),
            app("program:b", 3, 0.2),
        ]
    }

    #[test]
    fn light_programs_share_one_row_after_the_others() {
        let (mut ui, now) = started(mixed());
        assert_eq!(ui.rows, ["program:big", "program:busy", LIGHT]);
        let text = screen(&mut ui, 120, 30);
        let row = text.lines().find(|l| l.contains("2 light apps")).expect(&text);
        assert!(row.contains("12 MB") && row.contains("0.3%") && row.contains("low"), "{row}");
        press(&mut ui, KeyCode::Char('c'), now);
        assert_eq!(ui.rows, ["program:busy", "program:big", LIGHT]);

        press(&mut ui, KeyCode::End, now);
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(ui.rows, ["program:busy", "program:big", LIGHT, "program:b", "program:a"], "by CPU as well");
        assert_eq!((&ui.view, ui.selected.as_deref()), (&View::List, Some(LIGHT)));
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(ui.rows, ["program:busy", "program:big", LIGHT]);
    }

    #[test]
    fn there_is_nothing_to_gather_in_one_program_or_when_all_are_light() {
        let (ui, _) = started(vec![app("program:big", 900, 0.0), app("program:a", 9, 0.1)]);
        assert_eq!(ui.rows, ["program:big", "program:a"]);
        let (ui, _) = started(vec![app("program:a", 9, 0.1), app("program:b", 3, 0.2), app("program:c", 1, 0.2)]);
        assert_eq!(ui.rows, ["program:a", "program:b", "program:c"]);
    }

    #[test]
    fn a_filter_finds_light_programs_too() {
        let (mut ui, now) = started(mixed());
        press(&mut ui, KeyCode::Char('/'), now);
        "program:".chars().for_each(|c| _ = press(&mut ui, KeyCode::Char(c), now));
        assert_eq!(ui.rows, ["program:big", "program:a", "program:busy", "program:b"]);
        press(&mut ui, KeyCode::Char('b'), now);
        press(&mut ui, KeyCode::Enter, now);
        press(&mut ui, KeyCode::End, now);
        assert_eq!(ui.selected.as_deref(), Some("program:b"));
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.rows, ["program:big", "program:a", "program:busy", "program:b"], "one left is not a group");
        assert_eq!(ui.selected.as_deref(), Some("program:b"), "what the user picked stays picked");
    }

    #[test]
    fn nothing_can_close_the_light_programs_as_a_group() {
        let (mut ui, now) = started(mixed());
        press(&mut ui, KeyCode::End, now);
        assert_eq!(ui.selected.as_deref(), Some(LIGHT));
        assert_eq!(press(&mut ui, KeyCode::Char('k'), now), Action::None);
        assert_eq!(ui.view, View::List);
        assert!(!screen(&mut ui, 120, 30).contains("k close"), "nor is it offered");
    }

    #[test]
    fn a_program_in_use_does_not_disappear_when_it_gets_light() {
        let with = |mb: u64| {
            let mut apps = mixed();
            apps.push(app("program:mine", mb, 0.0));
            reading(apps)
        };
        let (mut ui, now) = started(vec![]);
        ui.update(with(12), now);
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(ui.selected.as_deref(), Some("program:mine"));
        press(&mut ui, KeyCode::Enter, now);
        let later = now + HOLD * 2;
        ui.update(with(8), later);
        assert_eq!((&ui.view, ui.selected.as_deref()), (&View::Detail, Some("program:mine")), "the detail stays open");
        press(&mut ui, KeyCode::Esc, later);
        press(&mut ui, KeyCode::Home, later);
        ui.update(with(8), later);
        assert_eq!(ui.rows, ["program:big", "program:mine", "program:busy", LIGHT], "rows hold while the user moves");
        ui.update(with(8), later + HOLD);
        assert_eq!(ui.rows, ["program:big", "program:busy", LIGHT]);
    }

    #[test]
    fn opening_the_light_programs_brings_them_into_view() {
        let mut apps: Vec<App> = (0..40).map(|i| app(&format!("program:big{i}"), 900 - i, 0.0)).collect();
        apps.extend((0..40).map(|i| app(&format!("program:tiny{i:02}"), 9, 0.0)));
        let (mut ui, now) = started(apps);
        press(&mut ui, KeyCode::End, now);
        assert!(!screen(&mut ui, 100, 30).contains("tiny"));
        press(&mut ui, KeyCode::Enter, now);
        let text = screen(&mut ui, 100, 30);
        assert!(text.contains("▸ 40 light apps") && text.contains("tiny00") && text.contains("tiny10"), "{text}");
    }

    #[test]
    fn a_wide_screen_lists_the_light_programs_beside() {
        let (mut ui, now) = started(mixed());
        ui.labels.insert("program:a".into(), Label { name: "Clock".into(), ..Default::default() });
        press(&mut ui, KeyCode::End, now);
        let text = screen(&mut ui, 160, 40);
        let beside = |name: &str| text.lines().any(|l| l.contains(name) && l.contains("9 MB"));
        assert!(text.contains("What is inside") && beside("Clock"), "{text}");
    }

    #[test]
    fn enter_opens_details_and_esc_goes_back() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(ui.view, View::Detail);
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.view, View::List);
        assert_eq!(press(&mut ui, KeyCode::Esc, now), Action::None, "Esc on the list does not quit by accident");
        assert_eq!(ui.view, View::Menu(0));
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(press(&mut ui, KeyCode::Char('q'), now), Action::Quit);
        assert_eq!(ui.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL), now), Action::Quit);
    }

    #[test]
    fn a_click_selects_and_a_second_click_opens() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0), app("program:b", 200, 0.0)]);
        screen(&mut ui, 100, 30);
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: ui.list_area.x + 5,
            row: ui.list_area.y + 1,
            modifiers: KeyModifiers::NONE,
        };
        ui.mouse(click, now);
        assert_eq!((ui.selected.as_deref(), &ui.view), (Some("program:b"), &View::List));
        ui.mouse(click, now);
        assert_eq!(ui.view, View::Detail);
        let outside = MouseEvent { row: ui.list_area.bottom() + 5, ..click };
        press(&mut ui, KeyCode::Esc, now);
        ui.mouse(outside, now);
        assert_eq!(ui.selected.as_deref(), Some("program:b"));
    }

    #[test]
    fn a_row_says_name_explanation_numbers_and_weight_in_words() {
        let mut editor = app("desktop:editor", 3686, 1.2);
        editor.parts = vec![part("extension:ms-python.vscode-pylance", vec![2], 1900), part("main", vec![1], 1786)];
        let (mut ui, _) = started(vec![editor, app("program:small", 20, 0.0)]);
        ui.labels.insert(
            "desktop:editor".into(),
            Label { name: "VS Code".into(), what: "Editor de código".into(), ..Default::default() },
        );
        let screen = screen(&mut ui, 120, 30);
        let row = screen.lines().find(|l| l.contains("VS Code")).expect("row is visible");
        for text in ["Editor de código", "52% vscode-pylance", "3.6 GB", "1.2%", "high"] {
            assert!(row.contains(text), "{text:?} missing in {row}");
        }
        assert!(screen.lines().any(|l| l.contains("small") && l.contains("20 MB") && l.contains("low")));
    }

    #[test]
    fn the_sessions_of_a_program_are_told_apart_by_folder() {
        let mut agent = app("program:agent", 1000, 0.0);
        agent.parts = vec![part("folder:~/work/my\u{202e}site", vec![2, 3], 880), part("folder:~", vec![4], 120)];
        let (mut ui, now) = started(vec![agent.clone()]);
        let row = |ui: &mut Ui| screen(ui, 120, 30).lines().find(|l| l.contains("agent")).unwrap().to_string();
        assert!(row(&mut ui).contains("88% in mysite"), "{}", row(&mut ui));
        press(&mut ui, KeyCode::Enter, now);
        let text = screen(&mut ui, 120, 30);
        assert!(text.contains("mysite (2)") && text.lines().any(|l| l.contains("│ ~  ")), "{text}");

        agent.parts = vec![part("folder:/", vec![2], 880), part("folder:~", vec![4], 120)];
        ui.update(reading(vec![agent]), now);
        assert!(screen(&mut ui, 120, 30).lines().any(|l| l.contains("│ /  ")), "the root folder has no name");
    }

    #[test]
    fn a_remark_shows_wherever_there_is_room_for_it() {
        let mut editor = app("program:ed", 1000, 0.0);
        editor.swap = 630 << 20;
        let (mut ui, _) = started(vec![editor]);
        let mut row = |what: &str, width: u16| {
            let label = Label { name: "Nice Ed".into(), what: what.into(), ..Default::default() };
            ui.labels.insert("program:ed".into(), label);
            screen(&mut ui, width, 30).lines().find(|l| l.contains("Nice Ed")).unwrap().to_string()
        };
        let short = row("Code editor", 100);
        assert!(short.contains("Code editor") && short.contains("63% in swap"), "{short}");
        let long = "Code editor with a long explanation";
        let narrow = row(long, 100);
        assert!(narrow.contains(long) && !narrow.contains("swap"), "{narrow}");
        let wide = row(&format!("{long} that goes on"), 120);
        assert!(wide.contains(long) && wide.contains("…  63% in swap"), "a wide list has room for both: {wide}");
    }

    #[test]
    fn a_program_that_sits_in_swap_says_so() {
        let editor = |swap_mb: u64| {
            let parts = vec![part("extension:a.pylance", vec![2], 3000), part("main", vec![1], 1000)];
            App { swap: swap_mb << 20, parts, ..app("desktop:editor", 4000, 0.0) }
        };
        let row = |ui: &mut Ui| screen(ui, 120, 30).lines().find(|l| l.contains("editor")).unwrap().to_string();
        let (mut ui, now) = started(vec![editor(2520)]);
        assert!(row(&mut ui).contains("63% in swap"), "it explains the number better than a part does");
        press(&mut ui, KeyCode::Enter, now);
        assert!(screen(&mut ui, 120, 30).contains("2.5 GB of it is in swap"));

        ui.update(reading(vec![editor(1560)]), now);
        assert!(screen(&mut ui, 120, 30).contains("1.5 GB of it is in swap"));
        press(&mut ui, KeyCode::Esc, now);
        assert!(row(&mut ui).contains("75% pylance"), "39% in swap does not explain the most");
        ui.update(reading(vec![editor(360)]), now);
        press(&mut ui, KeyCode::Enter, now);
        assert!(!screen(&mut ui, 120, 30).contains("in swap"), "9% is not worth a sentence");

        press(&mut ui, KeyCode::Esc, now);
        ui.update(reading(vec![App { swap: 40 << 20, ..app("desktop:editor", 50, 0.0) }]), now);
        assert!(!row(&mut ui).contains("in swap"), "40 MB do not explain anything about the machine");
    }

    #[test]
    fn the_detail_says_since_when_a_program_runs_and_who_opened_it() {
        let opened = |by: &[&str]| {
            let openers = by.iter().map(|id| id.to_string()).collect();
            let agent = App { age: 22_320, openers, ..app("program:agent", 1000, 0.0) };
            reading(
                [vec![agent], ["editor", "terminal"].map(|id| app(&format!("desktop:{id}"), 100, 0.0)).into()].concat(),
            )
        };
        let (mut ui, now) = started(vec![app("program:agent", 1000, 0.0)]);
        press(&mut ui, KeyCode::Enter, now);
        for (by, want) in [
            (&["desktop:editor"][..], "Running for 6h 12min. Opened by editor."),
            (&["desktop:editor", "desktop:terminal"], "Running for 6h 12min. Opened by editor and terminal."),
        ] {
            ui.update(opened(by), now);
            let text = screen(&mut ui, 60, 40);
            assert!(text.contains(want), "{text}");
        }
        ui.update(opened(&[]), now);
        let text = screen(&mut ui, 60, 40);
        assert!(text.contains("Running for 6h 12min.") && !text.contains("Opened"), "{text}");
    }

    #[test]
    fn the_light_programs_have_no_start_in_common() {
        let old = |id: &str, mb| App { age: 7200, ..app(id, mb, 0.0) };
        let (mut ui, now) = started(vec![old("program:a", 900), old("program:b", 5), old("program:c", 4)]);
        assert!(screen(&mut ui, 160, 40).contains("Running for 2h."));
        press(&mut ui, KeyCode::Down, now);
        let text = screen(&mut ui, 160, 40);
        assert!(text.contains("╭ 2 light apps ") && !text.contains("Running for"), "{text}");
    }

    #[test]
    fn a_program_that_nobody_touches_says_so() {
        let session = |folder: &str, unused| Part { unused, ..part(&format!("folder:{folder}"), vec![1], 500) };
        let agent = |unused| App {
            unused,
            swap: 700 << 20,
            parts: vec![session("~/old", Some(18_600)), session("~/new", None)],
            ..app("program:agent", 1000, 0.0)
        };
        let row = |ui: &mut Ui| screen(ui, 120, 30).lines().find(|l| l.contains("agent")).unwrap().to_string();
        let (mut ui, now) = started(vec![agent(None)]);
        assert!(row(&mut ui).contains("70% in swap"), "{}", row(&mut ui));
        ui.update(reading(vec![agent(Some(18_600))]), now);
        assert!(row(&mut ui).contains("  unused for 5h  "), "in whole hours: {}", row(&mut ui));

        press(&mut ui, KeyCode::Enter, now);
        let text = screen(&mut ui, 60, 40);
        assert!(text.contains("Unused for 5h."), "{text}");
        let lines: Vec<&str> = text.lines().collect();
        let below = |folder: &str| lines[1 + lines.iter().position(|l| l.contains(&format!("│ {folder}  "))).unwrap()];
        assert!(below("old").contains("│   unused for 5h  "), "{text}");
        assert!(!below("new").contains("unused"), "{text}");
    }

    #[test]
    fn the_selected_row_stays_visible_in_a_long_list() {
        let (mut ui, now) = started((0..200).map(|i| app(&format!("program:p{i:03}"), 1000 - i, 0.0)).collect());
        for _ in 0..150 {
            press(&mut ui, KeyCode::Down, now);
        }
        assert!(screen(&mut ui, 100, 30).contains("p150"));
        press(&mut ui, KeyCode::Home, now);
        assert!(screen(&mut ui, 100, 30).contains("p000"));
        press(&mut ui, KeyCode::End, now);
        assert!(screen(&mut ui, 100, 30).contains("p199"));
    }

    #[test]
    fn a_machine_on_its_battery_says_how_much_is_left() {
        let (mut ui, now) = started(vec![]);
        let calm = || {
            let battery = Some(Battery { percent: 82.4, left: Some(11_500.0) });
            Snapshot { battery, ..reading(vec![]).snapshot.clone() }
        };
        let mut says = |snapshot: Snapshot, width: u16, text: &'static Text| {
            ui.text = text;
            ui.update(Arc::new(Reading { snapshot, apps: vec![app("program:Browser", 900, 40.0)] }), now);
            let below = borders(&screen(&mut ui, width, 16), BELOW)[0].clone();
            below.split('─').filter(|part| !part.is_empty()).map(String::from).collect::<Vec<_>>()
        };
        let english = Text::of("en");
        for width in [63, 80, 100, 160] {
            assert_eq!(says(calm(), width, english), [" Battery 82%  3h 10min "], "{width}");
        }
        for text in Text::ALL {
            assert_eq!(says(calm(), 60, text), [format!(" {} 82% ", text.battery)], "the time is the first to go");
        }
        let silent = Snapshot { battery: Some(Battery { percent: 82.4, left: None }), ..calm() };
        assert_eq!(says(silent, 160, english), [" Battery 82% "]);

        let busy = || Snapshot { cpu: 45.0, ..calm() };
        assert_eq!(says(busy(), 100, english), [" Browser 40% ", " Battery 82%  3h 10min "]);
        assert_eq!(says(busy(), 80, english), [" Battery 82%  3h 10min "], "the list has the name too");
        let full = || Snapshot { cpu: 97.0, cpu_pressure: 60.0, ..calm() };
        assert_eq!(says(full(), 160, english), [" CPU is full  Browser 40% ", " Battery 82%  3h 10min "]);
        assert_eq!(says(full(), 80, english), [" CPU is full ", " Battery 82% "]);
        assert_eq!(says(full(), 60, english), [" CPU is full "], "a problem never goes");
        assert_eq!(says(Snapshot { battery: None, ..calm() }, 160, english), [""; 0], "plugged in");
    }

    #[test]
    fn any_terminal_size_draws_without_panicking() {
        let apps: Vec<App> = (0..40).map(|i| app(&format!("program:p{i}"), 1000 - i, 0.0)).collect();
        let (mut ui, now) = started(apps.clone());
        let options = View::Options(Choosing { row: 0, before: Box::new(english()) });
        let everything = Snapshot {
            gpu: Some(100.0),
            gpu_mem: Some((GB, GB)),
            gpu_temp: Some(100.0),
            disk_temp: Some(100.0),
            battery: Some(Battery { percent: 100.0, left: Some(1e5) }),
            heat: 90.0,
            cpu_pressure: 90.0,
            io_pressure: 90.0,
            net_in: 1e12,
            net_out: 1e12,
            disk_read: 1e12,
            disk_write: 1e12,
            ..reading(vec![]).snapshot.clone()
        };
        for snapshot in [ui.reading.snapshot.clone(), everything] {
            ui.update(Arc::new(Reading { snapshot, apps: apps.clone() }), now);
            for view in [View::List, View::Detail, View::Help(Box::new(View::List)), View::Menu(0), options.clone()] {
                ui.view = view;
                for (w, h) in
                    [(1, 1), (10, 3), (59, 40), (60, 16), (80, 24), (120, 40), (150, 40), (200, 50), (400, 100)]
                {
                    let text = screen(&mut ui, w, h);
                    if w == 59 {
                        assert!(text.contains("60x16"), "says which size it needs");
                    }
                }
            }
        }
        ui.update(reading(vec![]), now);
        ui.view = View::Detail;
        screen(&mut ui, 80, 24);
    }

    fn proc(pid: i32, ppid: i32, mem_mb: u64) -> Proc {
        Proc {
            pid,
            ppid,
            start: 7,
            uid: 1000,
            comm: "web".into(),
            args: vec!["web".into()],
            mem: mem_mb << 20,
            ..Default::default()
        }
    }
    fn with_procs(procs: &[Proc]) -> Arc<Reading> {
        let mut web = app("program:web", 100, 0.0);
        web.pids = procs.iter().map(|p| p.pid).collect();
        web.pids.sort();
        web.roots = web.pids.iter().take(1).copied().collect();
        let mut nginx = app("service:nginx", 10, 0.0);
        (nginx.kind, nginx.pids) = (Kind::Service, vec![]);
        let mut reading = Reading {
            apps: if procs.is_empty() { vec![nginx] } else { vec![web, nginx] },
            snapshot: Snapshot::default(),
        };
        reading.snapshot.procs = procs.to_vec();
        Arc::new(reading)
    }
    fn t(pid: i32) -> Target {
        Target { pid, start: 7 }
    }

    #[test]
    fn the_close_dialog_speaks_of_unsaved_work_once() {
        for tag in ["en", "pt-BR", "es"] {
            let text = Text::of(tag);
            // An editor, one that saves by itself, a browser and a program that nobody explained.
            for id in ["program:vim", "desktop:obsidian", "desktop:firefox", "program:mine"] {
                let mut ui = Ui::new(ME, Config { language: tag.into(), ..Default::default() });
                let now = Instant::now();
                ui.update(with_procs(&[proc(10, 1, 60)]), now);
                ui.labels.insert("program:web".into(), crate::catalog::find(id, text).unwrap_or_default());
                press(&mut ui, KeyCode::Char('k'), now);
                let screen = screen(&mut ui, 100, 30);
                let times = screen.lines().filter(|line| line.to_lowercase().contains(text.saving)).count();
                assert_eq!(times, 1, "{id} in {tag}\n{screen}");
            }
        }
    }

    #[test]
    fn closing_needs_a_yes_and_reports_the_end() {
        let mut ui = Ui::new(ME, english());
        let now = Instant::now();
        let all = [proc(10, 1, 60), proc(11, 10, 40)];
        ui.update(with_procs(&all), now);
        ui.labels.insert(
            "program:web".into(),
            Label { name: "Web Thing".into(), on_close: "Abas abertas fecham.".into(), ..Default::default() },
        );
        for not_yes in [KeyCode::Esc, KeyCode::Char('n')] {
            press(&mut ui, KeyCode::Char('k'), now);
            let text = screen(&mut ui, 100, 30);
            for wanted in ["Close Web Thing?", "2 processes", "100 MB", "Abas abertas fecham."] {
                assert!(text.contains(wanted), "{wanted:?} missing in\n{text}");
            }
            assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::None, "Enter is too easy to hit by accident");
            assert_eq!(press(&mut ui, not_yes, now), Action::None);
            assert_eq!(ui.view, View::List);
        }
        press(&mut ui, KeyCode::Char('k'), now);
        assert_eq!(press(&mut ui, KeyCode::Char('y'), now), Action::Signal { targets: vec![t(10)], force: false });
        ui.signalled(Ok(1), now);
        assert!(screen(&mut ui, 100, 30).contains("Closing Web Thing"));
        ui.update(with_procs(&[]), now + Duration::from_secs(1));
        assert_eq!(ui.view, View::List);
        assert!(screen(&mut ui, 100, 30).contains("Closed Web Thing"));
        ui.update(with_procs(&[]), now + Duration::from_secs(30));
        assert_eq!(ui.notice(), None, "news does not stay forever");
    }

    #[test]
    fn force_is_offered_only_after_waiting_and_only_for_what_is_left() {
        let mut ui = Ui::new(ME, english());
        let now = Instant::now();
        let all = [proc(10, 1, 60), proc(11, 10, 40)];
        ui.update(with_procs(&all), now);
        press(&mut ui, KeyCode::Char('k'), now);
        press(&mut ui, KeyCode::Char('y'), now);
        ui.signalled(Ok(1), now);
        ui.update(with_procs(&all[1..]), now + Duration::from_secs(2));
        assert_eq!(press(&mut ui, KeyCode::Char('f'), now), Action::None, "too early");
        // Same PID, another process: the one we asked is gone.
        let reused = Proc { start: 8, ..proc(10, 1, 5) };
        ui.update(with_procs(&[reused, proc(11, 10, 40)]), now + Duration::from_secs(6));
        assert!(screen(&mut ui, 100, 30).contains("1 process is still running"));
        assert_eq!(press(&mut ui, KeyCode::Char('f'), now), Action::Signal { targets: vec![t(11)], force: true });
    }

    #[test]
    fn a_refused_signal_is_explained() {
        let mut ui = Ui::new(ME, english());
        let now = Instant::now();
        ui.update(with_procs(&[proc(10, 1, 60)]), now);
        press(&mut ui, KeyCode::Char('k'), now);
        press(&mut ui, KeyCode::Char('y'), now);
        ui.signalled(Err("not allowed to close process 10".into()), now);
        assert!(screen(&mut ui, 100, 30).contains("not allowed to close process 10"));
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.view, View::List);
    }

    #[test]
    fn protected_programs_and_services_never_send_a_signal() {
        let mut ui = Ui::new(Me { pid: 10, uid: 1000 }, english());
        let now = Instant::now();
        ui.update(with_procs(&[proc(10, 1, 60)]), now);
        press(&mut ui, KeyCode::Char('k'), now);
        assert!(screen(&mut ui, 100, 30).contains("telltop is running inside it."));
        assert_eq!(press(&mut ui, KeyCode::Char('y'), now), Action::None);
        press(&mut ui, KeyCode::Esc, now);
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Char('k'), now);
        assert!(screen(&mut ui, 100, 30).contains("sudo systemctl stop nginx"));
        assert_eq!(press(&mut ui, KeyCode::Char('y'), now), Action::None);
        assert_eq!(press(&mut ui, KeyCode::Char('f'), now), Action::None);
    }

    #[test]
    fn a_single_process_can_be_picked_and_closed_in_the_detail() {
        let mut ui = Ui::new(ME, english());
        let now = Instant::now();
        let all = [proc(10, 1, 40), proc(11, 10, 60), proc(12, 10, 50)];
        ui.update(with_procs(&all), now);
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(ui.detail_pid, None);
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(ui.detail_pid, Some(12), "heaviest first");
        // It gets lighter and moves down the list, but stays picked.
        ui.update(with_procs(&[proc(10, 1, 40), proc(11, 10, 60), proc(12, 10, 5)]), now);
        press(&mut ui, KeyCode::Char('k'), now);
        assert!(screen(&mut ui, 100, 30).contains("Close process 12"));
        assert_eq!(press(&mut ui, KeyCode::Char('y'), now), Action::Signal { targets: vec![t(12)], force: false });
        ui.signalled(Ok(1), now);
        ui.update(with_procs(&all[..2]), now);
        assert_eq!((&ui.view, ui.detail_pid), (&View::Detail, None), "back where it started");
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Up, now);
        assert_eq!(ui.detail_pid, None, "up from the first process is the program again");
    }

    fn tip(id: &str, advice: Advice, why: &str) -> Suggestion {
        Suggestion { app_id: id.into(), advice, why: why.into() }
    }
    fn diagnosed(apps: Vec<App>, tips: Vec<Suggestion>) -> (Ui, Instant) {
        let (mut ui, now) = started(apps);
        ui.config.ai.provider = Provider::ClaudeCli;
        let Action::Diagnose(id) = press(&mut ui, KeyCode::Char('a'), now) else { panic!("no question") };
        ui.diagnosed(id, Ok(Diagnosis { summary: "All is well.".into(), suggestions: tips }));
        (ui, now)
    }

    #[test]
    fn a_suggestion_only_opens_the_close_dialog() {
        let apps = || vec![app("program:a", 300, 0.0), app("program:b", 200, 0.0)];
        let (mut ui, now) =
            diagnosed(apps(), vec![tip("program:a", Advice::Keep, "x"), tip("program:b", Advice::Close, "y")]);
        ui.filter = "zzz".into();
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(press(&mut ui, KeyCode::Char('k'), now), Action::None, "nothing is closed without the dialog");
        let View::Close(closing) = &ui.view else { panic!("{:?}", ui.view) };
        assert_eq!(closing.name, "b");
        press(&mut ui, KeyCode::Esc, now);
        assert!(matches!(ui.view, View::Diagnosis(_)), "back to the other suggestions");
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!((&ui.view, ui.selected.as_deref()), (&View::Detail, Some("program:b")));
        ui.update(reading(apps()), now);
        assert_eq!((&ui.view, ui.selected.as_deref()), (&View::Detail, Some("program:b")), "a filter does not hide it");
    }

    #[test]
    fn a_suggestion_can_point_at_a_light_program() {
        let (mut ui, now) = diagnosed(mixed(), vec![tip("program:a", Advice::Close, "y")]);
        press(&mut ui, KeyCode::Enter, now);
        ui.update(reading(mixed()), now + HOLD * 2);
        assert_eq!((&ui.view, ui.selected.as_deref()), (&View::Detail, Some("program:a")));
    }

    #[test]
    fn a_suggestion_for_a_program_that_ended_does_nothing() {
        let (mut ui, now) = diagnosed(
            vec![app("program:a", 300, 0.0), app("program:b", 9, 0.0)],
            vec![tip("program:b", Advice::Close, "y")],
        );
        ui.update(reading(vec![app("program:a", 300, 0.0)]), now);
        press(&mut ui, KeyCode::Char('k'), now);
        press(&mut ui, KeyCode::Enter, now);
        assert!(matches!(ui.view, View::Diagnosis(_)));
        assert!(screen(&mut ui, 80, 24).contains("already closed"));
    }

    #[test]
    fn an_answer_that_arrives_after_leaving_is_dropped() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        ui.config.ai.provider = Provider::ClaudeCli;
        let Action::Diagnose(first) = press(&mut ui, KeyCode::Char('a'), now) else { panic!() };
        assert_eq!(press(&mut ui, KeyCode::Char('a'), now), Action::None, "one question at a time");
        press(&mut ui, KeyCode::Esc, now);
        ui.diagnosed(first, Err("late".into()));
        assert_eq!(ui.view, View::List);
        let Action::Diagnose(second) = press(&mut ui, KeyCode::Char('a'), now) else { panic!() };
        ui.diagnosed(first, Err("late".into()));
        assert!(!screen(&mut ui, 80, 24).contains("late"));
        ui.diagnosed(second, Err("Limit reached.".into()));
        let text = screen(&mut ui, 80, 24);
        assert!(text.contains("Limit reached.") && !text.contains("reached.."), "{text}");
        assert!(matches!(press(&mut ui, KeyCode::Char('a'), now), Action::Diagnose(_)), "can try again");
    }

    #[test]
    fn without_ai_the_key_says_how_to_turn_it_on() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        assert_eq!(press(&mut ui, KeyCode::Char('a'), now), Action::None);
        let text = screen(&mut ui, 80, 24);
        assert!(text.contains("AI is off") && text.contains("Enter options"), "{text}");
        press(&mut ui, KeyCode::Enter, now);
        assert!(matches!(&ui.view, View::Options(choosing) if choosing.row == menu::PROVIDER));
    }

    #[test]
    fn a_long_diagnosis_keeps_the_picked_suggestion_on_screen() {
        let ids = ["program:a", "program:b", "program:c"];
        let tips = ids.iter().map(|id| tip(id, Advice::Close, &format!("{} END{id}", "word ".repeat(30)))).collect();
        let (mut ui, now) = diagnosed(ids.iter().map(|id| app(id, 300, 0.0)).collect(), tips);
        ui.view = match ui.view {
            View::Diagnosis(mut d) => {
                let Answer::Ready(ready) = &mut d.answer else { panic!() };
                ready.summary = "sentence ".repeat(45);
                View::Diagnosis(d)
            }
            other => other,
        };
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Down, now);
        let text = screen(&mut ui, 60, 16);
        assert!(text.contains("ENDprogram:c") && text.contains("▸"), "{text}");
    }

    #[test]
    fn hostile_text_does_not_reach_the_screen() {
        let mut evil = app("program:a", 300, 0.0);
        evil.id = "program:a\u{1b}[2J\u{202e}b".into();
        let (mut ui, now) = started(vec![evil]);
        let mut r = Snapshot {
            procs: vec![Proc { pid: 1, args: vec!["x\u{1b}]0;t\u{202e}".into()], ..Default::default() }],
            ..Default::default()
        };
        r.mem_total = 32 * GB;
        ui.update(Arc::new(Reading { snapshot: r, apps: ui.reading.apps.clone() }), now);
        press(&mut ui, KeyCode::Enter, now);
        let text = screen(&mut ui, 80, 24);
        assert!(!text.contains('\u{1b}') && !text.contains('\u{202e}'), "{text:?}");
    }

    #[test]
    fn the_most_useful_keys_fit_every_width_and_news_takes_the_room_left() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        for width in [60, 80, 120] {
            let text = screen(&mut ui, width, 24);
            let last = text.trim_end().lines().last().unwrap().to_string();
            let help = if width >= 80 { "? help" } else { "Esc menu" };
            for key in ["Enter details", "a diagnose", "k close", "Esc menu", help] {
                assert!(last.contains(key), "{key} at {width}: {last}");
            }
        }
        ui.notify("AI: the weekly limit was reached".into(), now);
        assert!(screen(&mut ui, 80, 24).contains("AI: the weekly limit was reached"));
    }

    #[test]
    fn closing_a_program_from_its_detail_ends_on_the_list() {
        let mut a = app("program:a", 300, 0.0);
        (a.pids, a.roots) = (vec![50], vec![50]);
        let (mut ui, now) = started(vec![a, app("program:b", 200, 0.0)]);
        let mut r = Snapshot {
            procs: vec![Proc { pid: 50, start: 7, uid: 1000, comm: "a".into(), ..Default::default() }],
            ..Default::default()
        };
        r.mem_total = 32 * GB;
        ui.update(Arc::new(Reading { snapshot: r, apps: ui.reading.apps.clone() }), now);
        press(&mut ui, KeyCode::Enter, now);
        press(&mut ui, KeyCode::Char('k'), now);
        let Action::Signal { .. } = press(&mut ui, KeyCode::Char('y'), now) else { panic!("{:?}", ui.view) };
        ui.signalled(Ok(1), now);
        ui.update(reading(vec![app("program:b", 200, 0.0)]), now);
        assert_eq!(ui.view, View::List, "not on the detail of a neighbour");
        assert_eq!(ui.notice(), Some("Closed a"));
    }

    #[test]
    fn an_explained_part_says_what_it_is() {
        let mut a = app("program:a", 300, 0.0);
        let part = |key: &str| part(key, vec![1], 9);
        a.parts = vec![part("extension:x.pylance"), part("main")];
        let (mut ui, now) = started(vec![a]);
        let label =
            Label { name: "Pylance".into(), what: "Python support in the editor.".into(), ..Default::default() };
        ui.labels.insert("program:a/extension:x.pylance".into(), label);
        press(&mut ui, KeyCode::Enter, now);
        assert!(screen(&mut ui, 80, 24).contains("Python support in the editor."));
    }

    const ABOVE: [char; 2] = ['╭', '╮'];
    const BELOW: [char; 2] = ['╰', '╯'];
    /// What the cards say on their upper or lower border, from left to right.
    fn borders(text: &str, [left, right]: [char; 2]) -> Vec<String> {
        let line = text.lines().find(|line| line.contains(left)).expect(text);
        let cards = line.split(left).skip(1).map(|card| card.split(right).next().unwrap());
        cards.map(|card| card.trim_matches('─').to_string()).collect()
    }
    const MB: f64 = 1048576.0;

    #[test]
    fn the_memory_says_how_much_there_is_in_any_width_and_language() {
        for (language, wanted) in [("en", " 12 of 32 GB "), ("pt-BR", " 12 de 32 GB "), ("es", " 12 de 32 GB ")] {
            let (mut ui, now) = started(vec![]);
            ui.text = Text::of(language);
            let snapshot = Snapshot { mem_used: 116 * GB / 10, ..reading(vec![]).snapshot.clone() };
            ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
            for width in [60, 80, 120, 200] {
                assert_eq!(borders(&screen(&mut ui, width, 16), BELOW)[1], wanted, "{width}");
            }
        }
    }

    #[test]
    fn a_calm_machine_says_nothing_but_its_numbers() {
        let (mut ui, _) = started(vec![app("program:a", 4000, 12.0)]);
        let text = screen(&mut ui, 100, 24);
        assert!(text.starts_with("\"╭ CPU  58°C ─"), "the cards open the screen:\n{text}");
        assert_eq!(borders(&text, BELOW), ["", " 11 of 32 GB ", " Net ↓0.0 ↑0.0 MB/s "]);
    }

    #[test]
    fn a_problem_is_written_on_the_card_it_is_about() {
        let calm = || reading(vec![]).snapshot.clone();
        for text in Text::ALL {
            let (mut ui, now) = started(vec![]);
            ui.text = text;
            for (card, problem, snapshot) in [
                (0, text.cpu_full, Snapshot { cpu: 97.0, cpu_pressure: 60.0, heat: 60.0, ..calm() }),
                (0, text.cpu_hot, Snapshot { heat: 60.0, ..calm() }),
                (1, text.memory_short, Snapshot { mem_used: 32 * GB, ..calm() }),
                (2, text.disk_slow, Snapshot { io_pressure: 60.0, ..calm() }),
            ] {
                ui.update(Arc::new(Reading { snapshot, apps: vec![app("program:Web Browser", 4300, 80.0)] }), now);
                for width in [60, 80, 100, 160, 200] {
                    let drawn = screen(&mut ui, width, 16);
                    let below = borders(&drawn, BELOW);
                    for (i, said) in below.iter().enumerate() {
                        assert_eq!(said.starts_with(&format!(" {problem} ")), i == card, "{width}: {below:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_problem_stands_out_and_names_who_uses_the_most() {
        let (mut ui, now) = started(vec![]);
        let snapshot = Snapshot { mem_used: 32 * GB, ..reading(vec![]).snapshot.clone() };
        let apps = vec![app("program:Web Browser", 4300, 2.0)];
        ui.update(Arc::new(Reading { snapshot, apps }), now);
        let mut memory = |width| borders(&screen(&mut ui, width, 16), BELOW)[1].clone();
        assert_eq!(memory(160), " Low on memory  Web Browser 4.2 GB ");
        assert_eq!(memory(100), " Low on memory ", "a name shows whole or not at all");
        assert!(memory(240).starts_with(" Low on memory  Web Browser 4.2 GB ─"), "{}", memory(240));
        assert!(memory(240).ends_with("─ 32 of 32 GB "), "the total only takes what the others leave");

        let mut terminal = Terminal::new(TestBackend::new(160, 16)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui, &Theme::exact("telltop"))).unwrap();
        let buffer = terminal.backend().buffer();
        let row: Vec<&str> = (0..160).map(|x| buffer[(x, 5)].symbol()).collect();
        let look = |what: &str| {
            let at = (0..160).find(|x| row[*x..].concat().starts_with(what)).unwrap();
            let cell = &buffer[(at as u16, 5)];
            (cell.fg, cell.modifier)
        };
        assert_ne!(look("Low on memory"), look("Web Browser"));
        let corners = [0, 80, 120].map(|x| buffer[(x, 0)].fg);
        let usual = [Tone::Cpu, Tone::Memory, Tone::Disk].map(|tone| Theme::exact("telltop").border(tone).fg.unwrap());
        assert_eq!([corners[0], corners[2]], [usual[0], usual[2]]);
        assert_ne!(corners[1], usual[1], "the whole card lights up");
    }

    #[test]
    fn a_card_names_who_keeps_its_resource_busy() {
        let (mut ui, now) = started(vec![]);
        let calm = || reading(vec![]).snapshot.clone();
        let who = |name: &str, cpu: f64, uses: Uses| App { uses, ..app(&format!("program:{name}"), 9, cpu) };
        let apps = |share: f64| {
            vec![
                who("Compiler", 30.0 * share, Uses::default()),
                who("Game", 0.0, Uses { gpu: 60.0 * share, ..Uses::default() }),
                who("Backup tool", 0.0, Uses { disk: 50.0 * MB * share, ..Uses::default() }),
                who("Browser", 0.0, Uses { net: 4.0 * MB * share, ..Uses::default() }),
            ]
        };
        let busy = || Snapshot {
            cpu: 40.0,
            gpu: Some(80.0),
            disk: 60.0 * MB,
            disk_read: 10.0 * MB,
            disk_write: 50.0 * MB,
            net: 5.0 * MB,
            net_in: 4.0 * MB,
            net_out: 1.0 * MB,
            ..calm()
        };
        let mut show = |snapshot: Snapshot, apps: Vec<App>, width: u16| {
            ui.update(Arc::new(Reading { snapshot, apps }), now);
            screen(&mut ui, width, 24)
        };
        let speeds = |text: &str| {
            let line = text.lines().find(|line| line.contains("↓") && !line.contains('╯')).expect(text);
            line.trim_end_matches(['"', '│', ' ']).rsplit_once("│ ").unwrap().1.to_string()
        };

        let text = show(busy(), apps(1.0), 100);
        assert_eq!(borders(&text, BELOW), [" Compiler 30%  GPU: Game 60% ", " 11 of 32 GB ", " Net ↓4 ↑1  Browser "]);
        assert_eq!(speeds(&text), "↑10 ↓50  Backup tool", "the name says more than the decimals");
        let text = show(busy(), apps(1.0), 60);
        assert_eq!(
            borders(&text, BELOW),
            [" Compiler 30% ", " 11 of 32 GB ", " Net ↓4.0 ↑1.0 "],
            "only what fits whole"
        );
        assert_eq!(speeds(&text), "↑10.0 ↓50.0");
        let text = show(busy(), apps(0.4), 100);
        assert_eq!(borders(&text, BELOW), ["", " 11 of 32 GB ", " Net ↓4.0 ↑1.0 MB/s "], "none of them is half of it");
        assert_eq!(speeds(&text), "↑ 10.0  ↓ 50.0 MB/s");
        let text = show(calm(), apps(1.0), 100);
        assert_eq!(borders(&text, BELOW), ["", " 11 of 32 GB ", " Net ↓0.0 ↑0.0 MB/s "], "nothing is busy");
    }

    #[test]
    fn titles_and_keys_stand_out_from_the_border() {
        let (mut ui, _) = started(vec![app("program:a", 300, 0.0)]);
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut ui, &Theme::plain())).unwrap();
        let buffer = terminal.backend().buffer();
        let dim = |x, y| buffer[(x, y)].modifier.contains(Modifier::DIM);
        assert!(dim(0, 0), "the border");
        for (x, letter) in [(2, "C"), (52, "M"), (77, "D")] {
            assert_eq!((buffer[(x, 0)].symbol(), dim(x, 0)), (letter, false), "CPU, memory and disk");
        }
        assert_eq!((buffer[(2, 23)].symbol(), dim(2, 23)), ("E", false), "Enter");
    }

    /// Colours of the text `what` in the rows and columns of `area`, top to bottom, without repeats in a row.
    fn colours(ui: &mut Ui, theme: &Theme, area: Rect, what: impl Fn(&str) -> bool) -> Vec<Color> {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        terminal.draw(|frame| draw(frame, ui, theme)).unwrap();
        let buffer = terminal.backend().buffer();
        let cells = area.positions().map(|at| &buffer[at]).filter(|cell| what(cell.symbol()));
        let mut colours: Vec<Color> = cells.map(|cell| cell.fg).collect();
        colours.dedup();
        colours
    }
    fn is_dots(symbol: &str) -> bool {
        symbol.chars().all(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
    }

    #[test]
    fn graphs_and_meters_climb_in_four_flat_steps() {
        let (mut ui, now) = started(vec![app("program:a", 10, 1.0)]);
        let mut full =
            Snapshot { mem_total: 100, mem_used: 100, cpu: 100.0, cores: vec![0.0; 16], ..Default::default() };
        full.disks = vec![crate::collect::Disk { mount: "/".into(), total: 100, used: 100 }];
        ui.update(Arc::new(Reading { snapshot: full, apps: vec![] }), now);
        let theme = Theme::exact("telltop");
        let newest_column = Rect::new(26, 1, 1, 8);
        assert_eq!(colours(&mut ui, &theme, newest_column, is_dots).len(), 4, "CPU graph");
        let first_disk = Rect::new(107, 1, 30, 1);
        assert_eq!(colours(&mut ui, &theme, first_disk, |s| s == "■").len(), 4, "disk meter");

        let busy = Snapshot { gpu: Some(100.0), ..ui.reading.snapshot.clone() };
        ui.update(Arc::new(Reading { snapshot: busy, apps: vec![] }), now);
        let newest_column = Rect::new(73, 1, 1, 8);
        assert_eq!(colours(&mut ui, &theme, newest_column, is_dots).len(), 4, "GPU graph");
    }

    #[test]
    fn without_colour_the_empty_part_of_a_meter_has_its_own_sign() {
        let (mut ui, _) = started(vec![]);
        let text = screen(&mut ui, 140, 40);
        assert!(text.contains("■·"), "{text}");
    }

    #[test]
    fn reads_grow_up_and_writes_grow_down_from_the_same_line() {
        let (mut ui, now) = started(vec![]);
        let disk = |read: f64, write: f64| {
            let snapshot = Snapshot { disk_read: read, disk_write: write, ..Default::default() };
            Arc::new(Reading { snapshot, apps: vec![] })
        };
        ui.update(disk(8e6, 0.0), now);
        let text = screen(&mut ui, 140, 40);
        let middle = text.lines().position(|line| line.contains("↑ read 7.6  ↓ write 0.0 MB/s")).expect(&text);
        let disk_side =
            |line: usize| text.lines().nth(line).unwrap().chars().skip(107).any(|c| is_dots(&c.to_string()));
        assert!(disk_side(middle - 1) && !disk_side(middle + 1), "{text}");

        ui.update(disk(0.0, 8e6), now);
        let text = screen(&mut ui, 140, 40);
        let disk_side =
            |line: usize| text.lines().nth(line).unwrap().chars().skip(107).any(|c| is_dots(&c.to_string()));
        assert!(disk_side(middle + 1), "{text}");
    }

    #[test]
    fn the_border_of_the_disk_says_how_much_goes_through_the_network() {
        let (mut ui, now) = started(vec![]);
        let mut border = |received: f64, sent: f64, width: u16| {
            let mut snapshot = reading(vec![]).snapshot.clone();
            (snapshot.net_in, snapshot.net_out) = (received * 1048576.0, sent * 1048576.0);
            ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
            let text = screen(&mut ui, width, 24);
            let line = text.lines().find(|line| line.contains("↓") && line.contains("╯")).expect(&text).to_string();
            line.rsplit_once('╰').unwrap().1.trim_matches(['─', '╯', '"']).to_string()
        };
        assert_eq!(border(0.1, 2.6, 100), " Net ↓0.1 ↑2.6 MB/s ");
        assert_eq!(border(112.4, 2.6, 100), " Net ↓112 ↑2.6 MB/s ");
        assert_eq!(border(0.1, 2.6, 60), " Net ↓0.1 ↑2.6 ", "the disk above has the unit");
        assert_eq!(border(112.4, 12.6, 60), " Net ↓112 ↑12.6 ");
        assert_eq!(border(98.7, 1012.6, 60), " Net ↓99 ↑1013 ");
        let title = |ui: &mut Ui, width| screen(ui, width, 24).lines().next().unwrap().to_string();
        assert!(title(&mut ui, 100).contains("╭ Disk and network ─"), "{}", title(&mut ui, 100));
        assert!(title(&mut ui, 60).contains("╭ Disk ─"), "not cut: {}", title(&mut ui, 60));
    }

    #[test]
    fn the_temperature_of_the_disk_stands_beside_its_name() {
        let (mut ui, now) = started(vec![]);
        let snapshot = Snapshot { disk_temp: Some(45.85), ..reading(vec![]).snapshot.clone() };
        ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
        for (width, title) in [(160, " Disk and network  46°C "), (100, " Disk  46°C "), (60, " Disk  46°C ")] {
            assert_eq!(borders(&screen(&mut ui, width, 16), ABOVE)[2], title, "{width}");
        }
        for text in Text::ALL {
            ui.text = text;
            let title = borders(&screen(&mut ui, 60, 16), ABOVE)[2].clone();
            assert_eq!(title, format!(" {}  46°C ", text.disk), "the network has its name on the lower border");
        }
    }

    #[test]
    fn the_speed_of_the_disk_is_never_cut() {
        let (mut ui, now) = started(vec![]);
        for (read, write, narrow) in
            [(0.0, 0.4, "↑0.0 ↓0.4 MB/s"), (12.3, 0.4, "↑12.3 ↓0.4"), (98.7, 1012.6, "↑98.7 ↓1013")]
        {
            let mut snapshot = reading(vec![]).snapshot.clone();
            (snapshot.disk_read, snapshot.disk_write) = (read * 1048576.0, write * 1048576.0);
            ui.update(Arc::new(Reading { snapshot, apps: vec![] }), now);
            for width in [60, 80, 100, 160] {
                let text = screen(&mut ui, width, 24);
                let line = text.lines().find(|line| line.contains("↑") && !line.contains('╯')).expect(&text);
                let speeds = line.trim_end_matches(['"', '│', ' ']).rsplit_once("│ ").unwrap().1;
                assert!(speeds.ends_with(" MB/s") || !speeds.contains('M'), "{width}: {speeds}");
                assert!(width > 60 || speeds == narrow, "{speeds}");
            }
        }
    }

    #[test]
    fn a_program_keeps_its_cpu_history_only_while_it_runs() {
        let (mut ui, now) = started(vec![app("program:a", 10, 1.0), app("program:b", 9, 2.0)]);
        ui.update(reading(vec![app("program:a", 10, 3.0)]), now);
        assert!(!ui.history.apps.contains_key("program:b"));
        assert_eq!(ui.history.apps["program:a"], [1.0, 3.0]);
    }

    /// What opens each dialog from the list.
    const DIALOGS: [KeyCode; 4] = [KeyCode::Char('?'), KeyCode::Char('k'), KeyCode::Char('a'), KeyCode::Esc];

    fn drawn(ui: &mut Ui, theme: &Theme, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, ui, theme)).unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn what_is_behind_a_dialog_stays_in_place_and_fades() {
        let far = |cell: &Cell, theme: &Theme| match (cell.fg, theme.base().bg) {
            (Color::Rgb(r, g, b), Some(Color::Rgb(x, y, z))) => r.abs_diff(x).max(g.abs_diff(y)).max(b.abs_diff(z)),
            other => panic!("{other:?}"),
        };
        for name in Theme::NAMES {
            let theme = Theme::exact(name);
            for key in DIALOGS {
                let (mut ui, now) = started(vec![app("program:a", 4000, 0.0)]);
                let before = drawn(&mut ui, &theme, 120, 40);
                press(&mut ui, key, now);
                let after = drawn(&mut ui, &theme, 120, 40);
                let (title, border, picked) =
                    ((2, 0), (0, 5), (0..40).map(|y| (2, y)).find(|at| before[*at].symbol() == "▸").unwrap());
                for at in [title, border, picked] {
                    assert_eq!(before[at].symbol(), after[at].symbol(), "{name} {key:?}");
                    assert!(!after[at].modifier.intersects(Modifier::BOLD | Modifier::REVERSED), "{name} {key:?}");
                }
                if theme.base().bg.is_some() {
                    assert!(far(&after[title], &theme) * 4 < far(&before[title], &theme), "{name} {key:?}");
                    assert!(far(&after[border], &theme) * 4 <= far(&before[border], &theme) + 4, "{name} {key:?}");
                } else {
                    assert_ne!(before[title].fg, after[title].fg, "with the colours of the terminal");
                }
            }
        }
    }

    #[test]
    fn the_cards_do_not_fade_while_the_options_show_the_theme_on_them() {
        let theme = Theme::exact("nord");
        let (mut ui, _) = started(vec![app("program:a", 4000, 0.0)]);
        let before = drawn(&mut ui, &theme, 120, 40);
        ui.open_options(menu::THEME);
        let after = drawn(&mut ui, &theme, 120, 40);
        for y in 0..10 {
            for x in 0..120 {
                assert_eq!(before[(x, y)], after[(x, y)], "{x}, {y}");
            }
        }
        assert_ne!(before[(2, 10)].fg, after[(2, 10)].fg, "the title of the list");
    }

    /// The lines between the borders of the dialog with this title.
    fn inside(text: &str, title: &str) -> Vec<String> {
        let lines: Vec<Vec<char>> = text.lines().map(|line| line.chars().collect()).collect();
        let wanted: Vec<char> = format!("╭{title}").chars().collect();
        let start = |line: &Vec<char>| line.windows(wanted.len()).position(|part| part == wanted);
        let (y, x) = lines.iter().enumerate().find_map(|(y, line)| Some((y, start(line)?))).expect(text);
        let end = x + lines[y][x..].iter().position(|c| *c == '╮').unwrap();
        let rows = lines[y + 1..].iter().take_while(|line| line[x] != '╰');
        rows.map(|line| line[x + 1..end].iter().collect()).collect()
    }

    #[test]
    fn a_dialog_has_room_around_its_text_when_the_screen_has_it() {
        for key in &DIALOGS[..3] {
            let (mut ui, now) = started(vec![app("program:a", 4000, 0.0)]);
            press(&mut ui, *key, now);
            let titles = [" Help ", " Close a? ", " How the machine is doing "];
            let inside = |ui: &mut Ui, width: u16, height: u16| {
                let text = screen(ui, width, height);
                inside(&text, titles.into_iter().find(|title| text.contains(&format!("╭{title}─"))).expect(&text))
            };
            let roomy = inside(&mut ui, 100, 30);
            assert_eq!((roomy[0].trim(), roomy.last().unwrap().trim()), ("", ""), "above and below:\n{roomy:#?}");
            assert!(roomy[1].starts_with("   ") && !roomy[1].starts_with("    "), "{roomy:#?}");
            assert!(roomy.iter().all(|line| line.ends_with("   ")), "{roomy:#?}");
            let small = inside(&mut ui, 60, 16);
            let words = |lines: &[String]| lines.join(" ").split_whitespace().map(String::from).collect::<Vec<_>>();
            assert_eq!(words(&small), words(&roomy), "nothing goes to make room");
        }
    }

    fn picked(ui: &Ui) -> usize {
        if let View::Options(choosing) = &ui.view { choosing.row } else { panic!("{:?}", ui.view) }
    }

    #[test]
    fn esc_opens_the_menu_and_each_item_leads_somewhere() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        press(&mut ui, KeyCode::Esc, now);
        assert!(screen(&mut ui, 80, 24).contains("████████╗"), "the logo");
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(picked(&ui), menu::THEME);
        press(&mut ui, KeyCode::Esc, now);
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Enter, now);
        assert!(screen(&mut ui, 80, 24).contains("filter by name"), "help");
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.view, View::Menu(1), "back where it came from");
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::Quit);
        press(&mut ui, KeyCode::Down, now);
        assert_eq!(ui.view, View::Menu(0), "goes around");
    }

    #[test]
    fn help_goes_back_to_where_it_was_asked() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        press(&mut ui, KeyCode::Enter, now);
        for leave in [KeyCode::Esc, KeyCode::Char('?')] {
            press(&mut ui, KeyCode::Char('?'), now);
            press(&mut ui, leave, now);
            assert_eq!(ui.view, View::Detail);
        }
    }

    #[test]
    fn enter_saves_the_options_and_closes_them() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        ui.open_options(menu::THEME);
        press(&mut ui, KeyCode::Right, now);
        assert_eq!(ui.config.theme, "dracula", "shows before it is saved");
        let Action::Save(before) = press(&mut ui, KeyCode::Enter, now) else { panic!("{:?}", ui.view) };
        assert_eq!((before.theme.as_str(), ui.config.theme.as_str()), ("telltop", "dracula"));
        assert_eq!(ui.view, View::List);
        ui.saved(Ok(()), now);
        assert!(screen(&mut ui, 100, 30).contains("Options saved"));

        ui.open_options(menu::THEME);
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::None, "nothing to write");
        assert_eq!(ui.view, View::List);
    }

    #[test]
    fn esc_brings_the_old_options_back() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        ui.open_options(menu::LANGUAGE);
        press(&mut ui, KeyCode::Right, now);
        assert!(screen(&mut ui, 100, 30).contains("Ajustes"), "already in the new language");
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!((&ui.config, &ui.view), (&english(), &View::Menu(0)));
        assert_eq!(ui.text.tag, "en");
    }

    #[test]
    fn every_option_goes_around_and_comes_back() {
        let (mut ui, now) = started(vec![]);
        ui.config.ai.provider = Provider::ClaudeCli;
        ui.config.ai.model = Some("claude-haiku-5-5".into());
        let start = ui.config.clone();
        for (row, values) in
            [(menu::THEME, 8), (menu::LANGUAGE, 3), (menu::REFRESH, 6), (menu::MODEL, 4), (menu::VERSION, 3)]
        {
            ui.open_options(row);
            let mut seen = vec![ui.config.clone()];
            for _ in 1..values {
                press(&mut ui, KeyCode::Right, now);
                assert!(!seen.contains(&ui.config), "{row}: {:?} again", ui.config);
                seen.push(ui.config.clone());
            }
            press(&mut ui, KeyCode::Right, now);
            assert_eq!(ui.config, start, "row {row}");
            press(&mut ui, KeyCode::Left, now);
            assert_eq!(Some(&ui.config), seen.last());
            press(&mut ui, KeyCode::Esc, now);
        }
    }

    #[test]
    fn a_provider_brings_its_own_models_and_the_old_one_keeps_what_it_had() {
        let (mut ui, now) = started(vec![]);
        ui.config.ai.provider = Provider::ClaudeCli;
        ui.config.ai.model = Some("written-by-hand".into());
        ui.open_options(menu::PROVIDER);
        press(&mut ui, KeyCode::Right, now);
        assert_eq!((ui.config.ai.provider, ui.config.ai.model.as_deref()), (Provider::CodexCli, Some("gpt-6-luna")));
        press(&mut ui, KeyCode::Left, now);
        assert_eq!(ui.config.ai.model.as_deref(), Some("written-by-hand"));
        press(&mut ui, KeyCode::Down, now);
        press(&mut ui, KeyCode::Right, now);
        assert_eq!(ui.config.ai.model.as_deref(), Some("claude-haiku-5-5"));
        press(&mut ui, KeyCode::Left, now);
        assert_eq!(ui.config.ai.model.as_deref(), Some("written-by-hand"), "still a choice");
    }

    #[test]
    fn a_server_without_an_address_is_not_offered() {
        let offered = |config: Config| {
            let (mut ui, now) = started(vec![]);
            ui.config = config;
            ui.open_options(menu::PROVIDER);
            (0..8).any(|_| {
                press(&mut ui, KeyCode::Right, now);
                ui.config.ai.provider == Provider::Custom
            })
        };
        assert!(!offered(english()));
        let source = crate::config::Source {
            models: vec!["m".into()],
            base_url: Some("https://ai.example.org/v1".into()),
            api_key_env: None,
        };
        assert!(offered(Config { providers: HashMap::from([(Provider::Custom, source)]), ..english() }));
    }

    #[test]
    fn the_mouse_works_on_the_menu_and_the_options() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        let click = |ui: &mut Ui, column: u16, row: u16| {
            let kind = MouseEventKind::Down(MouseButton::Left);
            ui.mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }, now)
        };
        ui.view = View::Menu(2);
        screen(&mut ui, 100, 30);
        let item = ui.spots[0];
        assert_eq!(click(&mut ui, 0, 0), Action::None, "outside");
        assert_eq!(ui.view, View::Menu(2));
        click(&mut ui, item.x + 4, item.y + 1);
        assert_eq!(picked(&ui), menu::THEME);

        screen(&mut ui, 100, 30);
        let refresh = ui.spots[menu::REFRESH];
        click(&mut ui, refresh.x + 3, refresh.y);
        assert_eq!((picked(&ui), ui.config.refresh_ms), (menu::REFRESH, 2000), "the name only picks");
        click(&mut ui, refresh.x + menu::VALUE_AT, refresh.y);
        assert_eq!(ui.config.refresh_ms, 1000, "the left arrow goes back");
        click(&mut ui, refresh.x + menu::VALUE_AT + 3, refresh.y);
        assert_eq!(ui.config.refresh_ms, 2000);

        ui.view = View::Menu(0);
        screen(&mut ui, 100, 30);
        let quit = ui.spots[2];
        assert_eq!(click(&mut ui, quit.x + 4, quit.y), Action::Quit);
    }

    /// A list, a version that is not out yet, and a telltop that may replace its own file.
    fn outdated() -> (Ui, Instant, Version) {
        let (mut ui, now) = started(vec![app("program:a", 4000, 0.0), app("program:b", 3000, 0.0)]);
        ui.way = Way::Itself("/home/ana/bin".into());
        (ui, now, Version::parse("900.0.0").unwrap())
    }
    const LATER: Duration = Duration::from_secs(1);

    #[test]
    fn a_new_version_asks_in_front_of_the_list() {
        let (mut ui, now, new) = outdated();
        ui.news(News::Out(new), now);
        let text = screen(&mut ui, 80, 24);
        let this = env!("CARGO_PKG_VERSION");
        let out = format!("Version 900.0.0 is out. You have {this}.");
        for wanted in ["╭ New version ─", &out, crate::update::PAGE, "Enter update", "Esc not now"] {
            assert!(text.contains(wanted), "{wanted:?} missing in\n{text}");
        }
        let theme = Theme::named("telltop");
        let cells = drawn(&mut ui, &theme, 80, 24);
        let bold = cells.content().iter().filter(|cell| cell.modifier.contains(Modifier::BOLD));
        let bold: String = bold.map(|cell| cell.symbol()).collect();
        assert!(bold.contains("900.0.0") && !bold.contains(this), "the new number stands out: {bold}");
        let soon = now + Duration::from_millis(200);
        assert_eq!(press(&mut ui, KeyCode::Enter, soon), Action::None, "meant for the list, which was there just now");
        let now = now + LATER;
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::Install(new, "/home/ana/bin".into()));
        assert!(screen(&mut ui, 80, 24).contains("Installing version 900.0.0…"));
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::None, "once is enough");
        ui.news(News::Installed(new), now);
        let text = screen(&mut ui, 80, 24);
        assert!(text.contains("Version 900.0.0 is installed.") && text.contains("Enter reopen now"), "{text}");
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::Reopen("/home/ana/bin/telltop".into()));
    }

    #[test]
    fn not_now_says_where_to_find_it_later() {
        let (mut ui, now, new) = outdated();
        ui.news(News::Out(new), now);
        assert_eq!(press(&mut ui, KeyCode::Esc, now + LATER), Action::None);
        assert_eq!((&ui.view, ui.notice()), (&View::List, Some("To update later: options, New version")));
    }

    #[test]
    fn a_new_version_does_not_interrupt() {
        for keys in ["j/", "/a"] {
            let (mut ui, now, new) = outdated();
            keys.chars().for_each(|key| _ = press(&mut ui, KeyCode::Char(key), now));
            let before = ui.view.clone();
            ui.news(News::Out(new), now);
            assert_eq!(ui.view, before, "{keys}");
            let this = env!("CARGO_PKG_VERSION");
            assert_eq!(ui.notice(), Some(format!("Version 900.0.0 is out. You have {this}.").as_str()));
        }
        for key in [KeyCode::Down, KeyCode::Enter, KeyCode::Esc, KeyCode::Char('?'), KeyCode::Char('k')] {
            let (mut ui, now, new) = outdated();
            press(&mut ui, key, now);
            let before = ui.view.clone();
            ui.news(News::Out(new), now);
            assert_eq!(ui.view, before, "{key:?}");
        }
    }

    #[test]
    fn cargo_and_packages_keep_their_own_way_to_update() {
        for (way, wanted) in
            [(Way::Cargo, "cargo install --locked telltop"), (Way::Package, "installed for the whole system")]
        {
            let (mut ui, now, new) = outdated();
            ui.way = way;
            ui.news(News::Out(new), now);
            for (width, height) in [(60, 16), (100, 30)] {
                let text = screen(&mut ui, width, height);
                assert!(text.contains(wanted), "{text}");
                assert_eq!(text.matches(crate::update::PAGE).count(), 1, "{text}");
                assert!(!text.contains("Enter update"), "{text}");
            }
            assert_eq!(press(&mut ui, KeyCode::Enter, now + LATER), Action::None);
            press(&mut ui, KeyCode::Esc, now + LATER);
            assert_eq!((&ui.view, ui.notice()), (&View::List, None), "the options could not do it either");
        }
    }

    #[test]
    fn the_options_look_for_a_new_version_at_once() {
        let (mut ui, now, new) = outdated();
        for row in 0..ui.text.option_names.len() {
            ui.open_options(row);
            let text = screen(&mut ui, 60, 16);
            let line = text.lines().find(|line| line.contains("New version")).unwrap();
            assert!(line.contains("‹ tell me ›") && line.contains("u look now"), "{text}");
            assert_eq!(press(&mut ui, KeyCode::Char('u'), now), Action::AskGithub);
            press(&mut ui, KeyCode::Esc, now);
            press(&mut ui, KeyCode::Esc, now);
        }
        ui.open_options(menu::VERSION);
        press(&mut ui, KeyCode::Right, now);
        let options = ui.view.clone();
        press(&mut ui, KeyCode::Char('u'), now);
        assert!(screen(&mut ui, 80, 24).contains("Asking GitHub which version is the newest…"));
        ui.news(News::Newest, now);
        assert!(screen(&mut ui, 80, 24).contains("You have the newest version, "));
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!((&ui.view, ui.config.update), (&options, Update::Install), "with what was not saved yet");

        press(&mut ui, KeyCode::Char('u'), now);
        ui.news(News::Failed("could not connect to github.com".into()), now);
        assert!(screen(&mut ui, 80, 24).contains("The update failed: could not connect to github.com."));
        press(&mut ui, KeyCode::Esc, now);
        press(&mut ui, KeyCode::Char('u'), now);
        ui.news(News::Out(new), now);
        assert_eq!(
            press(&mut ui, KeyCode::Enter, now),
            Action::Install(new, "/home/ana/bin".into()),
            "no need to wait"
        );
    }

    #[test]
    fn a_click_tells_the_value_from_the_key_beside_it() {
        let (mut ui, now, _) = outdated();
        ui.open_options(menu::THEME);
        let text = screen(&mut ui, 80, 24);
        let (y, line) = text.lines().enumerate().find(|(_, line)| line.contains("New version")).unwrap();
        let at = |part: &str| line[..line.find(part).unwrap()].chars().count() as u16;
        let click = |ui: &mut Ui, column| {
            let kind = MouseEventKind::Down(MouseButton::Left);
            ui.mouse(MouseEvent { kind, column, row: y as u16, modifiers: KeyModifiers::NONE }, now)
        };
        assert_eq!(click(&mut ui, at("tell me")), Action::None);
        assert_eq!(ui.config.update, Update::Install);
        assert_eq!(click(&mut ui, at("look now")), Action::AskGithub);
        assert_eq!(ui.config.update, Update::Install, "that was not about the value");
    }

    #[test]
    fn what_was_installed_does_not_install_again() {
        let (mut ui, now, new) = outdated();
        // By itself, or after the user left the dialog.
        ui.news(News::Installed(new), now);
        ui.open_options(menu::VERSION);
        assert_eq!(press(&mut ui, KeyCode::Char('u'), now), Action::None);
        assert!(screen(&mut ui, 80, 24).contains("Version 900.0.0 is installed."));
        assert_eq!(press(&mut ui, KeyCode::Enter, now), Action::Reopen("/home/ana/bin/telltop".into()));
    }

    #[test]
    fn what_comes_after_the_user_left_is_only_a_notice() {
        let this = env!("CARGO_PKG_VERSION");
        for (news, wanted) in [
            (
                News::Installed(Version::parse("900.0.0").unwrap()),
                "Version 900.0.0 is installed. Reopen telltop to use it.",
            ),
            (
                News::Failed("the download is damaged, try again".into()),
                "The update failed: the download is damaged, try again.",
            ),
        ] {
            let (mut ui, now, new) = outdated();
            ui.news(News::Out(new), now);
            press(&mut ui, KeyCode::Enter, now + LATER);
            press(&mut ui, KeyCode::Esc, now + LATER);
            assert_eq!(ui.view, View::List);
            ui.news(news, now + LATER);
            assert_eq!((&ui.view, ui.notice()), (&View::List, Some(wanted)));
        }
        let (mut ui, now, _) = outdated();
        ui.news(News::Newest, now);
        assert_eq!((&ui.view, ui.notice()), (&View::List, None), "{this} is no news");
    }

    #[test]
    fn news_about_a_version_is_not_cut_in_any_language() {
        for text in Text::ALL {
            let (mut ui, now, new) = outdated();
            ui.config.language = text.tag.into();
            ui.text = text;
            press(&mut ui, KeyCode::Down, now);
            let title = |ui: &mut Ui, width, height| {
                let text = screen(ui, width, height);
                text.lines().find(|line| line.contains(&format!("╭ {} ", ui.text.apps))).unwrap().to_string()
            };
            for news in [News::Out(new), News::Installed(new)] {
                ui.news(news.clone(), now);
                let words = news.words(text);
                assert!(title(&mut ui, 80, 24).contains(&words), "{words}");
                let first = &words[..=words.find(". ").unwrap()];
                let small = title(&mut ui, 60, 16);
                assert!(small.contains(first) && !small.contains('…'), "{small}");
            }
            ui.notify(text.update_later.into(), now);
            assert!(title(&mut ui, 60, 16).contains(text.update_later), "{}", text.tag);
            assert!(!title(&mut ui, 60, 16).contains('…'));
        }
    }

    #[test]
    fn news_leaves_the_filter_in_place() {
        let (mut ui, now) = started(vec![app("program:a", 4000, 0.0), app("program:b", 3000, 0.0)]);
        "/a".chars().for_each(|key| _ = press(&mut ui, KeyCode::Char(key), now));
        ui.notify("A text that is much longer than the room that is left beside the filter".into(), now);
        let text = screen(&mut ui, 60, 16);
        assert!(text.contains("2 of 2 match “a▏”") && text.contains("A text"), "{text}");
    }

    #[test]
    fn a_late_answer_does_not_take_the_place_of_a_newer_one() {
        let (mut ui, now, new) = outdated();
        ui.news(News::Out(new), now);
        press(&mut ui, KeyCode::Enter, now + LATER);
        ui.news(News::Out(new), now + LATER);
        assert!(screen(&mut ui, 80, 24).contains("Installing version 900.0.0…"));
        ui.news(News::Installed(new), now + LATER);
        ui.news(News::Newest, now + LATER);
        assert_eq!(press(&mut ui, KeyCode::Enter, now + LATER), Action::Reopen("/home/ana/bin/telltop".into()));
    }

    #[test]
    fn no_hint_of_the_options_is_cut() {
        for text in Text::ALL {
            let (mut ui, now, _) = outdated();
            ui.config.language = text.tag.into();
            ui.text = text;
            for way in [Way::Itself("/home/ana/bin".into()), Way::Cargo] {
                ui.way = way;
                for row in 0..text.option_names.len() {
                    ui.open_options(row);
                    for _ in 0..8 {
                        press(&mut ui, KeyCode::Right, now);
                        // The language is the one under test, whatever the row is about.
                        ui.text = text;
                        let shown = |ui: &mut Ui, width, height| {
                            let lines = inside(&screen(ui, width, height), &format!(" {} ", text.options));
                            lines.join(" ").split_whitespace().map(String::from).collect::<Vec<_>>()
                        };
                        let small = shown(&mut ui, 60, 16);
                        assert_eq!(small, shown(&mut ui, 120, 60), "{} {row}", text.tag);
                    }
                    press(&mut ui, KeyCode::Esc, now);
                }
            }
        }
    }

    /// The smallest screen has room for every word that matters, in every language.
    #[test]
    fn nothing_is_cut_in_any_language() {
        for text in Text::ALL {
            for row in text.help_rows {
                assert!(row.chars().count() <= 48, "{}: {row}", text.tag);
            }
            let (mut ui, now) = started(vec![app("program:a", 4000, 0.0)]);
            ui.config.language = text.tag.into();
            ui.text = text;
            let list = screen(&mut ui, 60, 16);
            for key in [text.key_details, text.key_diagnose, text.key_close, text.key_menu] {
                assert!(list.contains(key), "{}: {key} missing in\n{list}", text.tag);
            }
            for title in [text.what, text.weight, text.high, text.net] {
                assert!(list.contains(title), "{}: {title} missing in\n{list}", text.tag);
            }
            for row in 0..text.option_names.len() {
                ui.open_options(row);
                let options = screen(&mut ui, 60, 16);
                for wanted in text.option_names.iter().chain(&[text.key_save, text.key_cancel, text.key_change]) {
                    assert!(options.contains(wanted), "{}: {wanted} missing in\n{options}", text.tag);
                }
                press(&mut ui, KeyCode::Esc, now);
            }
        }
    }

    #[test]
    fn the_menu_can_write_its_words() {
        for (text, word) in Text::ALL.iter().flat_map(|text| text.menu.map(|word| (text, word))) {
            for c in word.chars() {
                assert!(!menu::letter(c)[0].is_empty(), "{}: no letter {c}", text.tag);
            }
        }
    }
}
