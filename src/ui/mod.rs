//! What the screen shows and how it reacts to input. Drawing lives in `draw.rs`.

mod draw;
mod format;
mod theme;

pub use draw::draw;
pub use format::{clean, fit, size};
pub use theme::Theme;

use crate::collect::Snapshot;
use crate::group::{App, Kind};
use crate::names::Label;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the order holds after the user last moved.
const HOLD: Duration = Duration::from_secs(5);
const HISTORY: usize = 600;

/// One reading of the machine, already grouped.
pub struct Reading {
    pub snapshot: Snapshot,
    pub apps: Vec<App>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Memory,
    Cpu,
}

#[derive(Debug, Clone, PartialEq)]
pub enum View {
    List,
    Detail,
    Help,
}

/// What the main loop has to do after an input.
#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    Quit,
}

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f64>,
    pub mem: VecDeque<f64>,
    /// Bytes per second, read plus written.
    pub disk: VecDeque<f64>,
}

pub struct Ui {
    pub reading: Arc<Reading>,
    pub labels: HashMap<String, Label>,
    pub view: View,
    pub sort: Sort,
    pub filter: String,
    /// True while the filter is being typed.
    pub typing: bool,
    pub history: History,
    /// App ids in the order they are shown.
    pub rows: Vec<String>,
    pub selected: Option<String>,
    pub scroll: usize,
    /// Where the rows were last drawn, to match mouse clicks.
    pub list_area: Rect,
    pub detail_scroll: usize,
    held_until: Option<Instant>,
    /// True once the user picked a row.
    moved: bool,
}

impl Ui {
    pub fn new() -> Self {
        Self {
            reading: Arc::new(Reading { snapshot: Snapshot::default(), apps: Vec::new() }),
            labels: HashMap::new(),
            view: View::List,
            sort: Sort::Memory,
            filter: String::new(),
            typing: false,
            history: History::default(),
            rows: Vec::new(),
            selected: None,
            scroll: 0,
            list_area: Rect::default(),
            detail_scroll: 0,
            held_until: None,
            moved: false,
        }
    }

    pub fn update(&mut self, reading: Arc<Reading>, now: Instant) {
        let snapshot = &reading.snapshot;
        let mem = 100.0 * snapshot.mem_used as f64 / snapshot.mem_total.max(1) as f64;
        for (series, value) in [
            (&mut self.history.cpu, snapshot.cpu),
            (&mut self.history.mem, mem),
            (&mut self.history.disk, snapshot.disk_read + snapshot.disk_write),
        ] {
            series.push_back(value);
            if series.len() > HISTORY {
                series.pop_front();
            }
        }
        self.reading = reading;
        self.arrange(now);
    }

    /// Decides which apps are listed, in which order, and keeps the selection on something that exists.
    fn arrange(&mut self, now: Instant) {
        let mut apps: Vec<&App> = self.reading.apps.iter().filter(|a| self.matches(a)).collect();
        apps.sort_by(|a, b| {
            let by_value = match self.sort {
                Sort::Memory => b.mem.cmp(&a.mem),
                Sort::Cpu => b.cpu.total_cmp(&a.cpu),
            };
            by_value.then_with(|| a.id.cmp(&b.id))
        });
        let mut rows: Vec<String> = apps.into_iter().map(|a| a.id.clone()).collect();
        if self.held_until.is_some_and(|until| now < until) {
            let place: HashMap<&str, usize> = self.rows.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
            // Stable sort: rows that are new here keep their order and go last.
            rows.sort_by_key(|id| place.get(id.as_str()).copied().unwrap_or(usize::MAX));
        }
        let before = std::mem::replace(&mut self.rows, rows);

        // Until the user moves, the selection rests on the heaviest app rather than following the first one seen.
        let current = self.selected.take().filter(|_| self.moved);
        let place = current.and_then(|id| before.iter().position(|row| *row == id));
        self.selected = place
            .and_then(|at| before[at..].iter().chain(before[..at].iter().rev()).find(|id| self.rows.contains(id)).cloned())
            .or_else(|| self.rows.first().cloned());
    }

    fn matches(&self, app: &App) -> bool {
        let wanted = self.filter.to_lowercase();
        let label = self.label(app);
        wanted.is_empty() || [&label.name, &label.what, &app.id].iter().any(|text| text.to_lowercase().contains(&wanted))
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
            return Action::None;
        }
        let page = self.list_area.height.max(2) as isize - 1;
        match key.code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Char('?') => self.view = if self.view == View::Help { View::List } else { View::Help },
            KeyCode::Esc if self.view != View::List => self.view = View::List,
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
            KeyCode::Enter if self.view == View::List && self.selected.is_some() => self.open(),
            KeyCode::Char('/') => {
                self.view = View::List;
                self.typing = true;
            }
            KeyCode::Char('m') => self.sort_by(Sort::Memory, now),
            KeyCode::Char('c') => self.sort_by(Sort::Cpu, now),
            _ => {}
        }
        Action::None
    }

    pub fn mouse(&mut self, mouse: MouseEvent, now: Instant) {
        match mouse.kind {
            MouseEventKind::ScrollUp => self.step(-3, now),
            MouseEventKind::ScrollDown => self.step(3, now),
            MouseEventKind::Down(MouseButton::Left) if self.view == View::List => {
                if !self.list_area.contains((mouse.column, mouse.row).into()) {
                    return;
                }
                let at = self.scroll + (mouse.row - self.list_area.y) as usize;
                let Some(id) = self.rows.get(at).cloned() else { return };
                if self.selected.as_ref() == Some(&id) && self.moved {
                    self.open();
                } else {
                    self.select(id, now);
                }
            }
            _ => {}
        }
    }

    fn open(&mut self) {
        self.detail_scroll = 0;
        self.view = View::Detail;
    }

    fn select(&mut self, id: String, now: Instant) {
        self.selected = Some(id);
        self.detail_scroll = 0;
        self.moved = true;
        self.held_until = Some(now + HOLD);
    }

    /// Moves the selection in the list, or the text in the detail.
    fn step(&mut self, by: isize, now: Instant) {
        if self.view == View::Detail {
            // Drawing knows the height of the text and limits this.
            self.detail_scroll = self.detail_scroll.saturating_add_signed(by);
            return;
        }
        let Some(last) = self.rows.len().checked_sub(1) else { return };
        let at = self.selected.as_ref().and_then(|id| self.rows.iter().position(|row| row == id)).unwrap_or(0);
        self.select(self.rows[at.saturating_add_signed(by).min(last)].clone(), now);
    }

    fn sort_by(&mut self, sort: Sort, now: Instant) {
        self.sort = sort;
        self.moved = false;
        self.rearrange(now);
    }

    fn clear_filter(&mut self) {
        self.filter.clear();
        self.typing = false;
    }

    /// The user asked for a different list, so the old order no longer holds.
    fn rearrange(&mut self, now: Instant) {
        self.held_until = None;
        self.arrange(now);
    }

    pub fn app(&self, id: &str) -> Option<&App> {
        self.reading.apps.iter().find(|a| a.id == id)
    }

    pub fn selected_app(&self) -> Option<&App> {
        self.app(self.selected.as_deref()?)
    }

    pub fn label(&self, app: &App) -> Label {
        self.labels.get(&app.id).cloned().unwrap_or_else(|| {
            // Shown for a moment at start-up, while names are being looked up.
            let name = app.id.split_once(':').map_or(app.id.as_str(), |(_, name)| name);
            Label { name: name.into(), what: String::new() }
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::group::Part;
    use ratatui::{Terminal, backend::TestBackend};

    pub const GB: u64 = 1 << 30;

    pub fn app(id: &str, mem_mb: u64, cpu: f64) -> App {
        let kind = if id.starts_with("desktop:") { Kind::Desktop } else { Kind::Program };
        App { id: id.into(), kind, pids: vec![1], roots: vec![1], cpu, mem: mem_mb << 20, parts: vec![] }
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
        let mut ui = Ui::new();
        let now = Instant::now();
        ui.update(reading(apps), now);
        (ui, now)
    }

    #[test]
    fn heaviest_first_and_c_sorts_by_cpu() {
        let (mut ui, now) = started(vec![app("program:a", 10, 9.0), app("program:b", 900, 0.0), app("program:c", 50, 3.0)]);
        assert_eq!(ui.rows, ["program:b", "program:c", "program:a"]);
        press(&mut ui, KeyCode::Char('c'), now);
        assert_eq!(ui.rows, ["program:a", "program:c", "program:b"]);
        press(&mut ui, KeyCode::Char('m'), now);
        assert_eq!(ui.rows, ["program:b", "program:c", "program:a"]);
    }

    #[test]
    fn order_holds_while_moving_and_catches_up_afterwards() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0), app("program:b", 200, 0.0), app("program:c", 100, 0.0)]);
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
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0), app("program:b", 200, 0.0), app("program:c", 100, 0.0)]);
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
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0), app("program:redis", 200, 0.0), app("program:c", 100, 0.0)]);
        ui.labels.insert("program:a".into(), Label { name: "Web Browser".into(), what: "Opens pages".into() });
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
    fn enter_opens_details_and_esc_goes_back() {
        let (mut ui, now) = started(vec![app("program:a", 300, 0.0)]);
        press(&mut ui, KeyCode::Enter, now);
        assert_eq!(ui.view, View::Detail);
        press(&mut ui, KeyCode::Esc, now);
        assert_eq!(ui.view, View::List);
        assert_eq!(press(&mut ui, KeyCode::Esc, now), Action::None, "Esc on the list does not quit by accident");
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
        editor.parts = vec![
            Part { key: "extension:ms-python.vscode-pylance".into(), pids: vec![2], cpu: 1.0, mem: 1900 << 20 },
            Part { key: "main".into(), pids: vec![1], cpu: 0.2, mem: 1786 << 20 },
        ];
        let (mut ui, _) = started(vec![editor, app("program:small", 20, 0.0)]);
        ui.labels.insert("desktop:editor".into(), Label { name: "VS Code".into(), what: "Editor de código".into() });
        let screen = screen(&mut ui, 120, 30);
        let row = screen.lines().find(|l| l.contains("VS Code")).expect("row is visible");
        for text in ["Editor de código", "52% vscode-pylance", "3.6 GB", "1.2%", "high"] {
            assert!(row.contains(text), "{text:?} missing in {row}");
        }
        assert!(screen.lines().any(|l| l.contains("small") && l.contains("20 MB") && l.contains("low")));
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
    fn any_terminal_size_draws_without_panicking() {
        let (mut ui, now) = started((0..40).map(|i| app(&format!("program:p{i}"), 1000 - i, 0.0)).collect());
        for view in [View::List, View::Detail, View::Help] {
            ui.view = view;
            for (w, h) in [(1, 1), (10, 3), (59, 40), (60, 16), (80, 24), (120, 40), (150, 40), (200, 50), (400, 100)] {
                let text = screen(&mut ui, w, h);
                if w == 59 {
                    assert!(text.contains("60x16"), "says which size it needs");
                }
            }
        }
        ui.update(reading(vec![]), now);
        ui.view = View::Detail;
        screen(&mut ui, 80, 24);
    }
}
