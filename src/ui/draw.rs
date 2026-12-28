//! Draws the state in `mod.rs`. Layout rules are in DESIGN.md.

use super::format::{clean, fit, graph, size, speed};
use super::{Answer, Closing, Diagnosing, Sort, Stage, Theme, Ui, View};
use crate::actions::Verdict;
use crate::ai::Advice;
use crate::group::{App, Kind, Weight};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use std::ops::Range;

const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;
/// From this width on, the detail fits beside the list.
const WIDE: u16 = 150;

pub fn draw(frame: &mut Frame, ui: &mut Ui, theme: &Theme) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!("telltop needs {MIN_WIDTH}x{MIN_HEIGHT}.\nThis terminal is {}x{}.", area.width, area.height);
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
        return;
    }
    let cards = match area.height {
        40.. => 10,
        30.. => 8,
        _ => 6,
    };
    let [top, main] = Layout::vertical([Constraint::Length(cards), Constraint::Fill(1)]).areas(area);
    let half = if area.width >= 100 { 50 } else { 40 };
    let [cpu, mem, disk] =
        Layout::horizontal([Constraint::Percentage(half), Constraint::Fill(1), Constraint::Fill(1)]).areas(top);
    cpu_card(frame, cpu, ui, theme);
    memory_card(frame, mem, ui, theme);
    disk_card(frame, disk, ui, theme);

    let in_detail = match &ui.view {
        View::Close(closing) => *closing.back == View::Detail,
        view => *view == View::Detail,
    };
    if in_detail && ui.selected_app().is_some() {
        detail(frame, main, ui, theme, true);
    } else if area.width >= WIDE {
        let [list, side] = Layout::horizontal([Constraint::Fill(3), Constraint::Fill(2)]).areas(main);
        app_list(frame, list, ui, theme);
        detail(frame, side, ui, theme, false);
    } else {
        app_list(frame, main, ui, theme);
    }
    match &ui.view {
        View::Help => help(frame, area, theme),
        View::Close(closing) => close_dialog(frame, area, closing, theme),
        View::Diagnosis(diagnosing) => diagnosis(frame, area, diagnosing, ui, theme),
        View::List | View::Detail => {}
    }
}

fn card<'a>(title: impl Into<Line<'a>>, theme: &Theme) -> Block<'a> {
    Block::bordered().border_type(BorderType::Rounded).border_style(theme.dim()).title(title)
}

/// `■■■■······`: length says how much, with or without colour.
fn meter(percent: f64, width: usize, style: Style, theme: &Theme) -> [Span<'static>; 2] {
    let filled = (percent / 100.0 * width as f64).round() as usize;
    // One block for anything that does not read as 0%.
    let filled = if percent >= 0.5 { filled.clamp(1.min(width), width) } else { 0 };
    [Span::styled("■".repeat(filled), style), Span::styled("·".repeat(width - filled), theme.dim())]
}

/// `label ■■■■···· 35%` over the whole width.
fn meter_line(label: &str, label_width: usize, percent: f64, width: usize, theme: &Theme) -> Line<'static> {
    let mut spans = vec![Span::raw(format!("{:<label_width$} ", fit(label, label_width)))];
    spans.extend(meter(percent, width.saturating_sub(label_width + 6), theme.level(percent), theme));
    spans.push(Span::raw(format!(" {percent:>3.0}%")));
    Line::from(spans)
}

fn plot<'a>(
    values: impl DoubleEndedIterator<Item = &'a f64>,
    max: f64,
    area: Rect,
    theme: &Theme,
) -> Paragraph<'static> {
    let rows = graph(values, max, area.width as usize, area.height as usize);
    Paragraph::new(rows.into_iter().map(Line::from).collect::<Vec<_>>()).style(theme.accent())
}

fn cpu_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme) {
    let s = &ui.reading.snapshot;
    let mut title = vec![Span::styled(format!(" CPU {:.0}% ", s.cpu), theme.title())];
    if let Some(temp) = s.temp {
        title.push(Span::raw(format!(" {temp:.0}°C ")));
    }
    let mut block = card(title, theme);
    if s.cpu_pressure >= 10.0 {
        block = block.title_bottom(format!(" programs waited for CPU {:.0}% of the time ", s.cpu_pressure));
    }
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);

    // Numbered meters when they fit in half of the card, one bar per thread otherwise.
    const CELL: usize = 14;
    let rows = inner.height as usize;
    let columns = s.cores.len().div_ceil(rows.max(1));
    if columns * CELL <= inner.width as usize * 6 / 10 {
        let [left, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Length((columns * CELL) as u16)])
            .spacing(1)
            .areas(inner);
        let lines: Vec<Line> = (0..rows)
            .map(|row| {
                let cells = s.cores.iter().enumerate().skip(row).step_by(rows);
                Line::from_iter(cells.flat_map(|(i, percent)| {
                    let [on, off] = meter(*percent, 4, theme.level(*percent), theme);
                    [Span::styled(format!("{i:>3} "), theme.dim()), on, off, Span::raw(format!(" {percent:>3.0}% "))]
                }))
            })
            .collect();
        frame.render_widget(plot(ui.history.cpu.iter(), 100.0, left, theme), left);
        frame.render_widget(Paragraph::new(lines), right);
    } else {
        let bars: Vec<char> =
            s.cores.iter().map(|p| ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][(p / 12.6) as usize % 8]).collect();
        let label = "Threads ";
        let width = (inner.width as usize).saturating_sub(label.len()).max(1);
        let lines: Vec<Line> = bars
            .chunks(width)
            .take(rows / 2)
            .enumerate()
            .map(|(i, bars)| {
                Line::from(format!("{:8}{}", if i == 0 { label } else { "" }, bars.iter().collect::<String>()))
            })
            .collect();
        let [top, bottom] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(lines.len() as u16)]).areas(inner);
        frame.render_widget(plot(ui.history.cpu.iter(), 100.0, top, theme), top);
        frame.render_widget(Paragraph::new(lines), bottom);
    }
}

/// Fixed lines on top, history in whatever height is left.
fn lines_and_plot<'a>(
    frame: &mut Frame,
    area: Rect,
    lines: Vec<Line<'static>>,
    values: impl DoubleEndedIterator<Item = &'a f64>,
    max: f64,
    theme: &Theme,
) {
    let [top, bottom] = Layout::vertical([Constraint::Length(lines.len() as u16), Constraint::Fill(1)]).areas(area);
    frame.render_widget(Paragraph::new(lines), top);
    frame.render_widget(plot(values, max, bottom, theme), bottom);
}

fn memory_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme) {
    let s = &ui.reading.snapshot;
    let gb = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
    let mut title = format!(" Memory {:.1} of {:.1} GB ", gb(s.mem_used), gb(s.mem_total));
    if title.len() + 2 > area.width as usize {
        title = format!(" Memory {:.0} of {:.0} GB ", gb(s.mem_used), gb(s.mem_total));
    }
    let mut block = card(Span::styled(title, theme.title()), theme);
    if s.mem_pressure >= 1.0 {
        block = block.title_bottom(format!(" waited {:.0}% ", s.mem_pressure));
    }
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let percent = |used: u64, total: u64| 100.0 * used as f64 / total.max(1) as f64;
    let width = inner.width as usize;
    let mut lines = vec![meter_line("Used", 4, percent(s.mem_used, s.mem_total), width, theme)];
    if s.swap_total > 0 {
        lines.push(meter_line("Swap", 4, percent(s.swap_used, s.swap_total), width, theme));
    }
    lines_and_plot(frame, inner, lines, ui.history.mem.iter(), 100.0, theme);
}

fn disk_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme) {
    let s = &ui.reading.snapshot;
    let block = card(Span::styled(" Disk ", theme.title()), theme);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let width = inner.width as usize;
    let shown = s.disks.iter().take((inner.height as usize).saturating_sub(2).max(1));
    let label = shown.clone().map(|d| d.mount.len()).max().unwrap_or(1).min(width / 3);
    let mut lines: Vec<Line> = shown
        .map(|d| meter_line(&d.mount, label, 100.0 * d.used as f64 / d.total.max(1) as f64, width, theme))
        .collect();
    let (read, write) = (speed(s.disk_read), speed(s.disk_write));
    let long = format!("Read {read}  Write {write}");
    lines.push(Line::from(if long.len() <= width {
        long
    } else {
        format!("R {}  W {write}", read.trim_end_matches(" MB/s"))
    }));
    let peak = ui.history.disk.iter().copied().fold(1048576.0, f64::max);
    lines_and_plot(frame, inner, lines, ui.history.disk.iter(), peak, theme);
}

fn keys(pairs: &[(&'static str, &'static str)], theme: &Theme) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, (key, what)) in pairs.iter().enumerate() {
        spans.push(Span::styled(*key, theme.key()));
        spans.push(Span::raw(format!(" {what}{}", if i + 1 < pairs.len() { "  " } else { " " })));
    }
    Line::from(spans)
}

/// As many as fit, so put the ones people need most first.
fn keys_within(width: usize, pairs: &[(&'static str, &'static str)], theme: &Theme) -> Line<'static> {
    let fit = (1..=pairs.len()).rev().find(|n| keys(&pairs[..*n], theme).width() <= width).unwrap_or(0);
    keys(&pairs[..fit], theme)
}

struct Columns {
    name: usize,
    what: usize,
}

const MEM: usize = 8;
const CPU: usize = 6;
const WEIGHT: usize = 10;
const GAP: usize = 2;

impl Columns {
    fn for_width(width: usize) -> Self {
        let free = width.saturating_sub(2 + MEM + CPU + WEIGHT + 4 * GAP);
        let name = (free * 3 / 10).clamp(18, 30).min(free);
        Self { name, what: free - name }
    }
}

fn app_list(frame: &mut Frame, area: Rect, ui: &mut Ui, theme: &Theme) {
    let total = ui.reading.apps.len();
    let by = if ui.sort == Sort::Memory { "memory" } else { "CPU" };
    let mut title = vec![Span::styled(" Apps ", theme.title())];
    if ui.typing || !ui.filter.is_empty() {
        let cursor = if ui.typing { "▏" } else { "" };
        title.push(Span::raw(format!(" {} of {total} match “{}{cursor}” ", ui.rows.len(), ui.filter)));
    } else {
        title.push(Span::raw(format!(" {total} programs by {by} ")));
    }
    let room = area.width as usize - 2;
    let hints = if ui.typing {
        keys(&[("Enter", "keep"), ("Esc", "clear")], theme)
    } else {
        let all = [
            ("Enter", "details"),
            ("a", "diagnose"),
            ("k", "close"),
            ("?", "help"),
            ("/", "filter"),
            ("m/c", "sort"),
            ("q", "quit"),
        ];
        keys_within(room, &all, theme)
    };
    let title = Line::from(title);
    let room = room.saturating_sub(title.width() + 3);
    let mut block = card(title, theme).title_bottom(hints);
    if let Some(notice) = ui.notice() {
        block = block.title(Line::from(format!(" {} ", fit(notice, room))).right_aligned());
    }
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);

    let columns = Columns::for_width(inner.width as usize);
    let [header, list] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    let mark = |sort| if ui.sort == sort { "▾" } else { "" };
    let gap = " ".repeat(GAP);
    let text = format!(
        "  {:<name$}{gap}{:<what$}{gap}{:>MEM$}{gap}{:>CPU$}{gap}{:<WEIGHT$}",
        "App",
        "What it is",
        format!("Memory{}", mark(Sort::Memory)),
        format!("CPU{}", mark(Sort::Cpu)),
        "Weight",
        name = columns.name,
        what = columns.what,
    );
    frame.render_widget(Paragraph::new(text).style(theme.dim()), header);

    let height = list.height as usize;
    let at = ui.selected.as_ref().and_then(|id| ui.rows.iter().position(|row| row == id)).unwrap_or(0);
    ui.scroll = ui.scroll.min(ui.rows.len().saturating_sub(height)).clamp((at + 1).saturating_sub(height), at);
    ui.list_area = list;

    if ui.rows.is_empty() {
        let text = if ui.filter.is_empty() {
            "Reading processes…"
        } else {
            "No program matches. Press Esc to clear the filter."
        };
        frame.render_widget(Paragraph::new(text), list);
        return;
    }
    let lines: Vec<Line> = ui.rows[ui.scroll..]
        .iter()
        .take(height)
        .filter_map(|id| ui.app(id))
        .map(|app| app_row(app, ui, &columns, theme))
        .collect();
    frame.render_widget(Paragraph::new(lines), list);
}

fn app_row(app: &App, ui: &Ui, columns: &Columns, theme: &Theme) -> Line<'static> {
    let label = ui.label(app);
    let selected = ui.selected.as_deref() == Some(&app.id);
    let weight = app.weight(ui.reading.snapshot.mem_total);
    let gap = " ".repeat(GAP);

    let what = if label.what.is_empty() { kind_text(app) } else { label.what };
    let heavy = main_part(app, ui).filter(|_| columns.what >= 40).unwrap_or_default();
    let heavy_width = if heavy.is_empty() { 0 } else { Span::raw(&heavy).width() + GAP };
    let what = fit(&what, columns.what - heavy_width.min(columns.what));
    let pad = |text: &str, width: usize| " ".repeat(width.saturating_sub(Span::raw(text).width()));
    let name = fit(&label.name, columns.name);
    let (name_pad, what_pad) = (pad(&name, columns.name), pad(&what, columns.what - heavy_width.min(columns.what)));

    let mut spans = vec![
        Span::raw(if selected { "▸ " } else { "  " }),
        Span::styled(name, theme.title()),
        Span::raw(name_pad + &gap),
        Span::raw(what),
    ];
    if heavy.is_empty() {
        spans.push(Span::raw(what_pad));
    } else {
        spans.push(Span::styled(format!("{gap}{heavy}"), theme.dim()));
        spans.push(Span::raw(what_pad));
    }
    spans.push(Span::raw(format!("{gap}{:>MEM$}{gap}{:>CPU$}{gap}", size(app.mem), format!("{:.1}%", app.cpu))));
    let (bar, word) = weight_text(weight);
    spans.push(Span::styled(format!("{:<WEIGHT$}", format!("{bar} {word}")), theme.weight(weight)));
    let line = Line::from(spans);
    if selected {
        // One flat highlight: mixed colours would turn into mixed backgrounds.
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        return Line::styled(text, theme.selected());
    }
    line
}

fn weight_text(weight: Weight) -> (&'static str, &'static str) {
    match weight {
        Weight::Low => ("■··", "low"),
        Weight::Medium => ("■■·", "medium"),
        Weight::High => ("■■■", "high"),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn kind_text(app: &App) -> String {
    let kind = match app.kind {
        Kind::Kernel => "System",
        Kind::Container => "Container",
        Kind::Service => "Background service",
        Kind::Desktop => "Desktop app",
        Kind::Program => "Program",
    };
    format!("{kind}, {}", plural(app.pids.len(), "process", "processes"))
}

/// `52% vscode-pylance` when one part explains most of the memory.
fn main_part(app: &App, ui: &Ui) -> Option<String> {
    let part = app.parts.first().filter(|p| p.key != "main" && app.parts.len() > 1)?;
    let share = 100.0 * part.mem as f64 / app.parts.iter().map(|p| p.mem).sum::<u64>().max(1) as f64;
    let name = part_name(app, &part.key, ui);
    (share >= 40.0 && name != ui.label(app).name).then(|| format!("{share:.0}% {name}"))
}

fn part_name(app: &App, key: &str, ui: &Ui) -> String {
    if let Some(label) = ui.labels.get(&format!("{}/{key}", app.id)) {
        return label.name.clone();
    }
    match key {
        "main" => "main process",
        "window" => "windows and tabs",
        "extension" => "extensions",
        "graphics" => "graphics",
        "network" => "network",
        "background" => "background work",
        "helper" => "helpers",
        other => other.strip_prefix("extension:").map_or(other, |name| name.rsplit('.').next().unwrap_or(name)),
    }
    .to_string()
}

/// Breaks at spaces, so that the number of lines is known before drawing.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().unwrap();
        if line.is_empty() {
            *line = fit(word, width);
        } else if Span::raw(format!("{line} {word}")).width() <= width {
            *line += " ";
            *line += word;
        } else {
            lines.push(fit(word, width));
        }
    }
    lines
}

fn detail(frame: &mut Frame, area: Rect, ui: &mut Ui, theme: &Theme, focused: bool) {
    let title = ui.selected_app().map(|app| ui.label(app).name).unwrap_or_default();
    let mut block =
        card(Span::styled(format!(" {} ", fit(&title, area.width.saturating_sub(4) as usize)), theme.title()), theme);
    if focused {
        block = block.title_bottom(keys(
            &[("Esc", "back"), ("↑↓", "pick a process"), ("k", "close"), ("?", "help"), ("q", "quit")],
            theme,
        ));
    }
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let Some(app) = ui.selected_app() else { return };
    let (lines, picked) = detail_lines(app, ui, inner.width as usize, theme);
    let height = inner.height as usize;
    // Keep the picked process in view. Without one, show the top.
    ui.detail_scroll = match picked.filter(|_| focused) {
        Some(at) => ui.detail_scroll.min(lines.len().saturating_sub(height)).clamp((at + 1).saturating_sub(height), at),
        None => 0,
    };
    frame.render_widget(Paragraph::new(lines).scroll((ui.detail_scroll as u16, 0)), inner);
}

/// Also says which line holds the picked process.
fn detail_lines(app: &App, ui: &Ui, width: usize, theme: &Theme) -> (Vec<Line<'static>>, Option<usize>) {
    let label = ui.label(app);
    let mut lines: Vec<Line> = Vec::new();
    if !label.what.is_empty() {
        lines.extend(wrap(&label.what, width).into_iter().map(Line::from));
        lines.push(Line::default());
    }
    if !label.on_close.is_empty() {
        lines.push(Line::styled("If you close it", theme.title()));
        lines.extend(wrap(&label.on_close, width).into_iter().map(Line::from));
        lines.push(Line::default());
    }
    let (bar, word) = weight_text(app.weight(ui.reading.snapshot.mem_total));
    lines.push(Line::from(vec![
        Span::styled(format!("{bar} {word}"), theme.weight(app.weight(ui.reading.snapshot.mem_total))),
        Span::raw(format!(
            "  {} memory  {:.1}% CPU  {}",
            size(app.mem),
            app.cpu,
            plural(app.pids.len(), "process", "processes")
        )),
    ]));

    let numbers = |mem: u64, cpu: f64| format!("{:>MEM$}  {:>CPU$}", size(mem), format!("{cpu:.1}%"));
    let numbers_width = MEM + 2 + CPU;
    if app.parts.len() > 1 {
        lines.push(Line::default());
        lines.push(Line::styled("What is inside", theme.title()));
        let total = app.parts.iter().map(|p| p.mem).sum::<u64>().max(1);
        let bar = (width / 5).min(20);
        let name = width.saturating_sub(bar + numbers_width + 4);
        for part in &app.parts {
            let text = part_name(app, &part.key, ui);
            let text = if part.pids.len() > 1 { format!("{text} ({})", part.pids.len()) } else { text };
            let text = fit(&text, name);
            let pad = " ".repeat(name - Span::raw(&text).width() + 2);
            let share = 100.0 * part.mem as f64 / total as f64;
            let [on, off] = meter(share, bar, theme.accent(), theme);
            lines.push(Line::from(vec![
                Span::raw(text + &pad),
                on,
                off,
                Span::raw(format!("  {}", numbers(part.mem, part.cpu))),
            ]));
            if let Some(label) = ui.labels.get(&format!("{}/{}", app.id, part.key)) {
                lines.push(Line::styled(fit(&format!("  {}", label.what), width), theme.dim()));
            }
        }
    }

    lines.push(Line::default());
    lines.push(Line::styled("Processes", theme.title()));
    let mut picked = None;
    // Only worth a column when there are parts to tell apart.
    let part_width = if app.parts.len() > 1 { (width / 4).min(24) } else { 0 };
    for p in ui.processes(app) {
        let command = clean(&if p.args.is_empty() { p.comm.clone() } else { p.args.join(" ") });
        let mut spans = vec![Span::raw(format!("{:>7}  {}  ", p.pid, numbers(p.mem, p.cpu)))];
        let mut used = numbers_width + 11;
        if let Some(part) = app.parts.iter().find(|part| part_width > 0 && part.pids.contains(&p.pid)) {
            let name = fit(&part_name(app, &part.key, ui), part_width);
            let pad = part_width - Span::raw(&name).width() + 2;
            spans.push(Span::raw(name + &" ".repeat(pad)));
            used += part_width + 2;
        }
        spans.push(Span::styled(fit(&command, width.saturating_sub(used)), theme.dim()));
        if ui.detail_pid == Some(p.pid) {
            picked = Some(lines.len());
            let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
            lines.push(Line::styled(format!("{text:<width$}"), theme.selected()));
        } else {
            lines.push(Line::from(spans));
        }
    }
    (lines, picked)
}

/// `keep` is a range of lines that has to be on screen when not everything fits.
fn popup(
    frame: &mut Frame,
    area: Rect,
    title: impl Into<String>,
    lines: Vec<Line<'static>>,
    hints: Line<'static>,
    keep: Range<usize>,
    theme: &Theme,
) {
    let title = title.into();
    let width =
        lines.iter().map(Line::width).chain([hints.width(), Span::raw(&title).width()]).max().unwrap_or(0) as u16 + 4;
    let height = lines.len() as u16 + 2;
    let area = area.centered(Constraint::Length(width.min(area.width)), Constraint::Length(height.min(area.height)));
    let block = card(Span::styled(title, theme.title()), theme).border_style(theme.accent()).title_bottom(hints);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    let scroll = keep.end.saturating_sub(inner.height as usize).min(keep.start);
    frame.render_widget(Clear, area);
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), inner);
}

fn close_dialog(frame: &mut Frame, area: Rect, closing: &Closing, theme: &Theme) {
    let width = (area.width as usize).saturating_sub(8).min(64);
    let text = |text: &str| wrap(text, width).into_iter().map(Line::from).collect::<Vec<_>>();
    let mut lines = text(&closing.size);
    let hints = match (&closing.stage, &closing.verdict) {
        (Stage::Ask, Verdict::Allowed { .. }) => {
            if !closing.on_close.is_empty() {
                lines.extend(text(&closing.on_close));
            }
            lines.push(Line::default());
            lines.extend(text("Unsaved work in it may be lost."));
            keys(&[("y", "yes, close it"), ("Esc", "cancel")], theme)
        }
        (Stage::Ask, Verdict::Protected(why)) => {
            lines.push(Line::default());
            lines.extend(text(&format!("telltop will not close this. {why}")));
            keys(&[("Esc", "back")], theme)
        }
        (Stage::Ask, Verdict::Commands(commands)) => {
            lines.push(Line::default());
            lines.extend(text("telltop does not run this for you. In a terminal:"));
            // Never wrapped: a broken command cannot be copied.
            lines.extend(commands.iter().map(|c| Line::styled(format!("  {c}"), theme.title())));
            keys(&[("Esc", "back")], theme)
        }
        (Stage::Waiting(_), _) => {
            lines = text(&format!("Closing {}…", closing.name));
            keys(&[("Esc", "do not wait")], theme)
        }
        (Stage::Stubborn(left), _) => {
            let running = if left.len() == 1 {
                "1 process is still running."
            } else {
                &format!("{} processes are still running.", left.len())
            };
            lines = text(running);
            lines.extend(text("Forcing ends it at once, without saving anything."));
            keys(&[("f", "force"), ("Esc", "leave it")], theme)
        }
        (Stage::Failed(why), _) => {
            lines = text(&format!("Could not close it: {why}."));
            keys(&[("Esc", "back")], theme)
        }
    };
    popup(frame, area, format!(" Close {}? ", fit(&closing.name, width.saturating_sub(10))), lines, hints, 0..0, theme);
}

fn diagnosis(frame: &mut Frame, area: Rect, diagnosing: &Diagnosing, ui: &Ui, theme: &Theme) {
    let width = (area.width as usize).saturating_sub(8).min(72);
    let text = |text: &str| wrap(text, width).into_iter().map(Line::from).collect::<Vec<_>>();
    let mut keep = 0..0;
    let (lines, hints) = match &diagnosing.answer {
        Answer::Off => {
            let mut lines = text("AI is off. To turn it on, choose a provider in this file and start telltop again:");
            lines.push(Line::styled("  ~/.config/telltop/config.toml", theme.title()));
            (lines, keys(&[("Esc", "back")], theme))
        }
        Answer::Waiting => (text("Looking at the heaviest programs…"), keys(&[("Esc", "cancel")], theme)),
        Answer::Failed(why) => {
            (text(&format!("No answer: {why}.")), keys(&[("a", "try again"), ("Esc", "back")], theme))
        }
        Answer::Ready(ready) => {
            let mut lines = text(&ready.summary);
            for (i, tip) in ready.suggestions.iter().enumerate() {
                lines.push(Line::default());
                let start = lines.len();
                let picked = i == diagnosing.picked;
                let advice = match tip.advice {
                    Advice::Close => "Close",
                    Advice::Restart => "Restart",
                    Advice::Keep => "Keep",
                };
                let app = ui.app(&tip.app_id);
                let name = app.map_or_else(
                    || "already closed".into(),
                    |app| format!("{}  {}", ui.label(app).name, size(app.mem)),
                );
                let head = fit(&format!("{} {advice:<8} {name}", if picked { "▸" } else { " " }), width);
                let head = if picked {
                    Line::styled(format!("{head}{}", " ".repeat(width - Span::raw(&head).width())), theme.selected())
                } else {
                    Line::styled(head, theme.title())
                };
                lines.push(head);
                lines.extend(wrap(&tip.why, width - 2).into_iter().map(|l| Line::from(format!("  {l}"))));
                if picked {
                    keep = start..lines.len();
                }
            }
            let hints: &[_] = if ready.suggestions.is_empty() {
                &[("a", "ask again"), ("Esc", "back")]
            } else {
                &[("↑↓", "pick"), ("Enter", "details"), ("k", "close it"), ("a", "ask again"), ("Esc", "back")]
            };
            (lines, keys(hints, theme))
        }
    };
    popup(frame, area, " How the machine is doing ", lines, hints, keep, theme);
}

fn help(frame: &mut Frame, area: Rect, theme: &Theme) {
    let rows = [
        ("↑ ↓", "move, also PgUp PgDn Home End and the wheel"),
        ("Enter", "open the program: what is inside, and its processes"),
        ("a", "ask the AI how the machine is doing"),
        ("k", "close the program, or the process picked in the detail"),
        ("/", "filter by name or explanation"),
        ("m  c", "sort by memory or by CPU"),
        ("Esc", "go back, or clear the filter"),
        ("q", "quit"),
        ("", ""),
        ("Memory", "what closing the program would give back"),
        ("CPU", "share of the whole machine, averaged over 5 s"),
        ("Weight", "high from 10% of memory or 15% of CPU"),
        ("", "medium from 3% of memory or 5% of CPU"),
    ];
    let lines = rows
        .iter()
        .map(|(key, what)| Line::from(vec![Span::styled(format!("{key:<8}"), theme.key()), Span::raw(*what)]))
        .collect();
    popup(frame, area, " Help ", lines, keys(&[("Esc", "close")], theme), 0..0, theme);
}
