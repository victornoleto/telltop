//! Draws the state in `mod.rs`. Layout rules are in DESIGN.md.

use super::format::{clean, fit, graph, hanging, lasted, lasts, listed, roughly, size, speed};
use super::headline::{Resource, State, state, who};
use super::{Answer, Closing, Diagnosing, LIGHT, Sort, Stage, Theme, Tone, Ui, View, menu, processes};
use crate::actions::{Reason, Verdict};
use crate::ai::Advice;
use crate::group::{App, HIGH_CPU, Kind, Part, Weight};
use crate::sensors::Battery;
use crate::text::{Text, fill};
use crate::update::{News, PAGE, Way};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Wrap};
use std::collections::VecDeque;
use std::ops::Range;

const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 16;
/// From this width on, the detail fits beside the list.
const WIDE: u16 = 150;
/// From this width on, there is room for a fourth card.
const FOUR_CARDS: u16 = 110;

pub fn draw(frame: &mut Frame, ui: &mut Ui, theme: &Theme) {
    let area = frame.area();
    frame.buffer_mut().set_style(area, theme.base());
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
    // Without room for its own card, the graphics card is a guest of the CPU and of the memory.
    let guest = area.width < FOUR_CARDS || ui.reading.snapshot.gpu.is_none();
    let widths = if guest {
        let half = if area.width >= 100 { 50 } else { 40 };
        [Constraint::Percentage(half), Constraint::Length(0), Constraint::Fill(1), Constraint::Fill(1)]
    } else {
        // The disk has the most to say.
        [Constraint::Percentage(34), Constraint::Percentage(20), Constraint::Percentage(20), Constraint::Fill(1)]
    };
    let [cpu, gpu, mem, disk] = Layout::horizontal(widths).areas(top);
    cpu_card(frame, cpu, ui, theme, guest);
    if !guest {
        gpu_card(frame, gpu, ui, theme);
    }
    memory_card(frame, mem, ui, theme, guest);
    disk_card(frame, disk, ui, theme);

    let in_detail = match &ui.view {
        View::Close(closing) => *closing.back == View::Detail,
        View::Help(back) => **back == View::Detail,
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
    // The options leave the cards alone when there is room below them, because they already show the theme.
    let place = if matches!(ui.view, View::Options(_)) && main.height >= 16 { main } else { area };
    if !matches!(ui.view, View::List | View::Detail) {
        place.positions().for_each(|at| theme.fade(&mut frame.buffer_mut()[at]));
    }
    match &ui.view {
        View::Help(_) => help(frame, place, ui.text, theme),
        View::Menu(picked) => ui.spots = menu::menu(frame, place, *picked, ui.text, theme),
        View::Options(choosing) => ui.spots = menu::options(frame, place, choosing.row, ui, theme),
        View::Close(closing) => close_dialog(frame, place, closing, ui.text, theme),
        View::Diagnosis(diagnosing) => diagnosis(frame, place, diagnosing, ui, theme),
        View::Update(updating) => update(frame, place, &updating.news, ui, theme),
        View::List | View::Detail => {}
    }
}

fn card<'a>(title: impl Into<Line<'a>>, border: Style) -> Block<'a> {
    Block::bordered().border_type(BorderType::Rounded).border_style(border).title(title)
}

/// These parts in one line, this far from each other.
fn joined(parts: impl IntoIterator<Item = Span<'static>>, gap: &'static str) -> Line<'static> {
    Line::from_iter(parts.into_iter().flat_map(|part| [Span::raw(gap), part]).skip(1))
}

/// All of these parts, then without the last one, and so on.
fn fewer_and_fewer(parts: Vec<Span<'static>>) -> impl Iterator<Item = Line<'static>> {
    (1..=parts.len()).rev().map(move |n| joined(parts[..n].to_vec(), "  "))
}

/// The first of these lines that shows whole. Nothing on a card is cut.
fn first_that_fits(ways: impl IntoIterator<Item = Line<'static>>, room: usize) -> Line<'static> {
    ways.into_iter().find(|line| line.width() <= room).unwrap_or_default()
}

/// The same for the border of a card, which goes on around the text.
fn on_border(ways: impl IntoIterator<Item = Line<'static>>, room: usize) -> Line<'static> {
    let mut line = first_that_fits(ways, room.saturating_sub(2));
    if !line.spans.is_empty() {
        line.spans.insert(0, " ".into());
        line.push_span(" ");
    }
    line
}

/// What the machine is short of. It stands out the way a heavy program does.
fn problem(what: State, says: &'static str, ui: &Ui, theme: &Theme) -> Option<Span<'static>> {
    (state(&ui.reading.snapshot) == what).then(|| Span::styled(says, theme.weight(Weight::High)))
}

/// A card with a problem lights up.
fn border(problem: &Option<Span>, tone: Tone, theme: &Theme) -> Style {
    if problem.is_some() { theme.number(tone, 1.0) } else { theme.border(tone) }
}

/// Who is behind it, as in `Google Chrome 40%`. The speed of a disk or the network already stands beside the name.
fn user(what: Resource, ui: &Ui, theme: &Theme) -> Option<Span<'static>> {
    let (app, number) = who(&ui.reading, what)?;
    let name = ui.label(app).name;
    let alone = matches!(what, Resource::Disk | Resource::Network);
    Some(Span::styled(if alone { name } else { format!("{name} {number}") }, theme.text()))
}

/// `■■■■······`: length says how much. Each block has the colour of its place on the scale.
fn meter(percent: f64, width: usize, tone: Tone, theme: &Theme) -> Vec<Span<'static>> {
    let filled = (percent / 100.0 * width as f64).round() as usize;
    // One block for anything that does not read as 0%.
    let filled = if percent >= 0.5 { filled.clamp(1.min(width), width) } else { 0 };
    let (empty, style) = theme.empty();
    let mut spans: Vec<Span> =
        (0..filled).map(|i| Span::styled("■", theme.step(tone, i as f64 / width as f64))).collect();
    spans.push(Span::styled(empty.repeat(width - filled), style));
    spans
}

/// `label ■■■■···· 35%` over the whole width.
fn meter_line(label: &str, label_width: usize, percent: f64, width: usize, tone: Tone, theme: &Theme) -> Line<'static> {
    let mut spans = vec![Span::raw(format!("{:<label_width$} ", fit(label, label_width)))];
    spans.extend(meter(percent, width.saturating_sub(label_width + 6), tone, theme));
    spans.push(Span::styled(format!(" {percent:>3.0}%"), theme.number(tone, percent / 100.0)));
    Line::from(spans)
}

fn percent(used: u64, total: u64) -> f64 {
    100.0 * used as f64 / total.max(1) as f64
}

/// A meter for each of these, and in whatever height is left the history of the first.
fn meters(frame: &mut Frame, area: Rect, shares: &[(&str, f64)], history: &VecDeque<f64>, tone: Tone, theme: &Theme) {
    let label = shares.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
    let lines =
        shares.iter().map(|(name, percent)| meter_line(name, label, *percent, area.width as usize, tone, theme));
    let lines: Vec<Line> = lines.collect();
    let [top, bottom] = Layout::vertical([Constraint::Length(lines.len() as u16), Constraint::Fill(1)]).areas(area);
    frame.render_widget(Paragraph::new(lines), top);
    frame.render_widget(Paragraph::new(plot(history.iter(), 100.0, bottom, tone, theme)), bottom);
}

/// Each row has the colour of its height.
fn plot<'a>(
    values: impl DoubleEndedIterator<Item = &'a f64>,
    max: f64,
    area: Rect,
    tone: Tone,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let rows = graph(values, max, area.width as usize, area.height as usize);
    let height = rows.len() as f64;
    let colour = |i: usize| theme.step(tone, 1.0 - (i as f64 + 0.5) / height);
    rows.into_iter().enumerate().map(|(i, row)| Line::styled(row, colour(i))).collect()
}

/// One row of CPU history. Too low to show a height in colour, so each column has the colour of its value.
fn spark(values: &VecDeque<f64>, max: f64, width: usize, theme: &Theme) -> Vec<Span<'static>> {
    let row = graph(values.iter(), max, width, 1).remove(0);
    let newest = values.iter().rev().copied().chain(std::iter::repeat(0.0)).take(width * 2).collect::<Vec<_>>();
    row.chars()
        .zip(newest.rchunks(2))
        .map(|(dots, pair)| {
            // A baseline where nothing happened, so that the graph has a place before it has a shape.
            if dots == '\u{2800}' {
                return Span::styled("⣀", theme.empty().1);
            }
            Span::styled(dots.to_string(), theme.step(Tone::Cpu, pair[0].max(pair[1]) / max))
        })
        .collect()
}

/// `CPU  58°C`: the name of a card, and how hot it is.
fn title(name: &'static str, temp: Option<f64>, tone: Tone, theme: &Theme) -> Vec<Span<'static>> {
    let temp = temp.map(|temp| degrees(temp, tone, theme));
    Vec::from_iter([Span::styled(name, theme.title())].into_iter().chain(temp))
}

/// From a cool idle to where processors slow themselves down.
fn degrees(temp: f64, tone: Tone, theme: &Theme) -> Span<'static> {
    Span::styled(format!("{temp:.0}°C"), theme.number(tone, (temp - 30.0) / 70.0))
}

/// How full it is and how long it lasts, while the machine runs on it. One that is almost empty stands out.
fn battery(ui: &Ui, theme: &Theme) -> Vec<Span<'static>> {
    let Some(Battery { percent, left }) = ui.reading.snapshot.battery else { return Vec::new() };
    let look = if percent <= 15.0 { theme.weight(Weight::High) } else { theme.text() };
    let full = Span::styled(format!("{} {percent:.0}%", ui.text.battery), look);
    let left = left.map(|left| Span::styled(lasts(left), theme.text()));
    Vec::from_iter([full].into_iter().chain(left))
}

fn cpu_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme, with_gpu: bool) {
    let s = &ui.reading.snapshot;
    let room = area.width as usize - 2;
    let guest = s.gpu.filter(|_| with_gpu);
    // A guest is named with its heat. Without one, its meter has the name.
    let heat = guest.and(s.gpu_temp).map(|temp| title("GPU", Some(temp), Tone::Cpu, theme));
    let own = title("CPU", s.temp, Tone::Cpu, theme);
    let all: Vec<Span> = own.iter().cloned().chain(heat.into_iter().flatten()).collect();
    let titles = [joined(all.clone(), "  "), joined(all, " "), joined(own, "  ")];
    let gpu = user(Resource::Gpu, ui, theme).filter(|_| with_gpu);
    let gpu = gpu.map(|user| Span::styled(format!("GPU: {}", user.content), user.style));
    let full = problem(State::Cpu, ui.text.cpu_full, ui, theme);
    let problem = full.or(problem(State::Heat, ui.text.cpu_hot, ui, theme));
    let border = border(&problem, Tone::Cpu, theme);
    // The battery gives way to a problem, and a name to the battery.
    let taken = problem.as_ref().map_or(0, |problem| problem.width() + 2);
    let battery = on_border(fewer_and_fewer(battery(ui, theme)), room.saturating_sub(taken)).right_aligned();
    let below = [problem, user(Resource::Cpu, ui, theme), gpu].into_iter().flatten().collect();
    let below = on_border(fewer_and_fewer(below), room - battery.width());
    let block = card(on_border(titles, room), border).title_bottom(below).title_bottom(battery);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);

    let shares = match guest {
        Some(gpu) => vec![("CPU", s.cpu), ("GPU", gpu)],
        None => vec![(ui.text.used, s.cpu)],
    };
    let rows = inner.height as usize;
    // Numbered histories when they fit beside the graph, bars below it otherwise.
    let columns = s.cores.len().div_ceil(rows.max(1));
    let cell = [20, 18, 15].into_iter().find(|cell| columns * cell <= inner.width as usize * 65 / 100);
    if let Some(cell) = cell {
        let [left, right] = Layout::horizontal([Constraint::Fill(1), Constraint::Length((columns * cell) as u16)])
            .spacing(1)
            .areas(inner);
        let lines: Vec<Line> = (0..rows)
            .map(|row| {
                let cells = s.cores.iter().zip(&ui.history.cores).enumerate().skip(row).step_by(rows);
                Line::from_iter(cells.flat_map(|(i, (percent, history))| {
                    let mut spans = vec![Span::styled(format!("{i:>3} "), theme.dim())];
                    spans.extend(spark(history, 100.0, cell - 10, theme));
                    spans.push(Span::styled(format!(" {percent:>3.0}% "), theme.number(Tone::Cpu, percent / 100.0)));
                    spans
                }))
            })
            .collect();
        meters(frame, left, &shares, &ui.history.cpu, Tone::Cpu, theme);
        frame.render_widget(Paragraph::new(lines), right);
    } else {
        let bar = |percent: f64| {
            let bar = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][(percent / 12.6) as usize % 8];
            Span::styled(bar, theme.number(Tone::Cpu, percent / 100.0))
        };
        let label = ui.text.threads;
        let width = (inner.width as usize).saturating_sub(8).max(1);
        // The graph keeps a row. With more threads than places, neighbours share a bar, and the busiest one shows.
        let most = (rows / 2).min(rows.saturating_sub(shares.len() + 1)).max(1);
        let together = s.cores.len().div_ceil(width * most).max(1);
        let bars: Vec<f64> = s.cores.chunks(together).map(|cores| cores.iter().copied().fold(0.0, f64::max)).collect();
        let lines: Vec<Line> = bars
            .chunks(width)
            .enumerate()
            .map(|(i, bars)| {
                let label = Span::raw(format!("{:8}", if i == 0 { label } else { "" }));
                Line::from_iter(std::iter::once(label).chain(bars.iter().copied().map(bar)))
            })
            .collect();
        let [top, bottom] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(lines.len() as u16)]).areas(inner);
        meters(frame, top, &shares, &ui.history.cpu, Tone::Cpu, theme);
        frame.render_widget(Paragraph::new(lines), bottom);
    }
}

fn gpu_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme) {
    let s = &ui.reading.snapshot;
    let room = area.width as usize - 2;
    let title = joined(title("GPU", s.gpu_temp, Tone::Cpu, theme), "  ");
    let below = user(Resource::Gpu, ui, theme).map(Line::from);
    let block = card(on_border([title], room), theme.border(Tone::Cpu)).title_bottom(on_border(below, room));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let mut shares = vec![(ui.text.used, s.gpu.unwrap_or(0.0))];
    shares.extend(s.gpu_mem.map(|(used, total)| (ui.text.memory, percent(used, total))));
    meters(frame, inner, &shares, &ui.history.gpu, Tone::Cpu, theme);
}

fn memory_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme, with_gpu: bool) {
    let s = &ui.reading.snapshot;
    let t = ui.text;
    let room = area.width as usize - 2;
    let title = joined(title(t.memory, None, Tone::Memory, theme), "  ");
    let short = problem(State::Memory, t.memory_short, ui, theme);
    let border = border(&short, Tone::Memory, theme);
    let below = [short, user(Resource::Memory, ui, theme)].into_iter().flatten().collect();
    let below = on_border(fewer_and_fewer(below), room);
    let gb = |bytes: u64| format!("{:.0}", bytes as f64 / (1u64 << 30) as f64);
    let amount = Line::styled(fill(t.of_gb, &[&gb(s.mem_used), &gb(s.mem_total)]), theme.text());
    // In what the others leave.
    let amount = on_border([amount], room - below.width()).right_aligned();
    let block = card(on_border([title], room), border).title_bottom(below).title_bottom(amount);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let mut shares = vec![(t.used, percent(s.mem_used, s.mem_total))];
    if s.swap_total > 0 {
        shares.push((t.swap, percent(s.swap_used, s.swap_total)));
    }
    shares.extend(s.gpu_mem.filter(|_| with_gpu).map(|(used, total)| ("GPU", percent(used, total))));
    meters(frame, inner, &shares, &ui.history.mem, Tone::Memory, theme);
}

/// Two speeds in less and less room: `2.8` with `0.2 MB/s`, then without the unit, then without decimals.
fn speeds(one: f64, other: f64) -> [[String; 2]; 3] {
    let without_unit = |speed: &str| speed.trim_end_matches(" MB/s").to_string();
    let whole = |bytes: f64| format!("{:.0}", bytes / (1 << 20) as f64);
    let (first, second) = (without_unit(&speed(one)), speed(other));
    let bare = [first.clone(), without_unit(&second)];
    [[first, second], bare, [whole(one), whole(other)]]
}

/// A problem, a speed and who is behind it, in less and less room. Give the longest way to say the speed first.
fn moving(
    problem: Option<Span<'static>>,
    ways: Vec<String>,
    name: Option<Span<'static>>,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let ways: Vec<Span> = ways.into_iter().map(|way| Span::styled(way, theme.dim())).collect();
    let line = |way: Option<&Span<'static>>, name: Option<&Span<'static>>| {
        joined([problem.as_ref(), way, name].into_iter().flatten().cloned(), "  ")
    };
    let named = ways.iter().map(|way| line(Some(way), name.as_ref()));
    let alone = ways.iter().map(|way| line(Some(way), None));
    named.chain(alone).chain([line(None, None)]).collect()
}

fn disk_card(frame: &mut Frame, area: Rect, ui: &Ui, theme: &Theme) {
    let t = ui.text;
    let s = &ui.reading.snapshot;
    let room = area.width as usize - 2;
    let titles = [t.disk_and_net, t.disk].map(|name| joined(title(name, s.disk_temp, Tone::Disk, theme), "  "));
    let net = speeds(s.net_in, s.net_out).map(|[received, sent]| format!("{} ↓{received} ↑{sent}", t.net));
    let slow = problem(State::Disk, t.disk_slow, ui, theme);
    let border = border(&slow, Tone::Disk, theme);
    let below = moving(slow, net.into(), user(Resource::Network, ui, theme), theme);
    let block = card(on_border(titles, room), border).title_bottom(on_border(below, room));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let width = inner.width as usize;
    // Room for the speeds, with a row of graph above and below.
    let shown = s.disks.iter().take((inner.height as usize).saturating_sub(3).max(1));
    let label = shown.clone().map(|d| d.mount.len()).max().unwrap_or(1).min(width / 3);
    let mut lines: Vec<Line> =
        shown.map(|d| meter_line(&d.mount, label, percent(d.used, d.total), width, Tone::Disk, theme)).collect();

    // Reads grow up and writes grow down from the line that says how fast they are.
    let rows = (inner.height as usize).saturating_sub(lines.len() + 1);
    let (up, down) = (rows.div_ceil(2), rows / 2);
    let peak = ui.history.read.iter().chain(&ui.history.write).copied().fold(1048576.0, f64::max);
    let above = Rect { height: up as u16, ..inner };
    lines.extend(plot(ui.history.read.iter(), peak, above, Tone::Disk, theme));
    let moved = speeds(s.disk_read, s.disk_write);
    let [read, write] = &moved[0];
    let mut ways = vec![fill(t.read_write, &[read, write]), format!("↑ {read}  ↓ {write}")];
    ways.extend(moved.iter().map(|[read, write]| format!("↑{read} ↓{write}")));
    lines.push(first_that_fits(moving(None, ways, user(Resource::Disk, ui, theme), theme), width));
    for (i, row) in hanging(ui.history.write.iter(), peak, width, down).into_iter().enumerate() {
        lines.push(Line::styled(row, theme.step(Tone::Disk, (i as f64 + 0.5) / down as f64)));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn keys(pairs: &[(&'static str, &'static str)], theme: &Theme) -> Line<'static> {
    let mut spans = vec![Span::raw(" ")];
    for (i, (key, what)) in pairs.iter().enumerate() {
        spans.push(Span::styled(*key, theme.key()));
        spans.push(Span::styled(format!(" {what}{}", if i + 1 < pairs.len() { "  " } else { " " }), theme.dim()));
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
    /// CPU history, 0 when the explanation needs the room more.
    spark: usize,
    /// Only the word on a narrow screen, with a bar before it otherwise.
    weight: usize,
}

const MEM: usize = 8;
const CPU: usize = 6;
const GAP: usize = 2;

impl Columns {
    fn for_width(width: usize) -> Self {
        let spark = if width >= 90 { 6 } else { 0 };
        let weight = if width >= 70 { 10 } else { 6 };
        let free = width.saturating_sub(2 + MEM + spark + CPU + weight + 4 * GAP);
        let name = (free * 3 / 10).clamp(if width >= 70 { 18 } else { 14 }, 30).min(free);
        Self { name, what: free - name, spark, weight }
    }
}

/// As many whole sentences as there is room for, or the start of the first one.
fn sentences(text: &str, room: usize) -> String {
    let ends = text.match_indices(". ").map(|(at, _)| at + 1).chain([text.len()]);
    let whole = ends.filter(|end| text[..*end].chars().count() <= room).last();
    whole.map_or_else(|| fit(text, room), |end| text[..end].into())
}

fn app_list(frame: &mut Frame, area: Rect, ui: &mut Ui, theme: &Theme) {
    let total = ui.reading.apps.len();
    let t = ui.text;
    let by = match ui.sort {
        Sort::Name => t.by_name,
        Sort::What => t.by_what,
        Sort::Memory => t.by_memory,
        Sort::Cpu => t.by_cpu,
        Sort::Weight => t.by_weight,
    };
    let mut title = vec![Span::styled(format!(" {} ", t.apps), theme.title())];
    if ui.typing || !ui.filter.is_empty() {
        let cursor = if ui.typing { "▏" } else { "" };
        let filter = format!("{}{cursor}", ui.filter);
        let matches = fill(t.matches, &[&ui.rows.len().to_string(), &total.to_string(), &filter]);
        title.push(Span::raw(format!(" {matches} ")));
    } else {
        title.push(Span::styled(format!(" {} ", fill(by, &[&total.to_string()])), theme.dim()));
    }
    let room = area.width as usize - 2;
    let hints = if ui.typing {
        keys(&[("Enter", t.key_keep), ("Esc", t.key_clear)], theme)
    } else {
        let light = ui.selected.as_deref() == Some(LIGHT);
        let enter = match (light, ui.unfolded) {
            (false, _) => t.key_details,
            (true, false) => t.key_show,
            (true, true) => t.key_hide,
        };
        let all = [
            ("Enter", enter),
            ("a", t.key_diagnose),
            ("k", t.key_close),
            ("Esc", t.key_menu),
            ("/", t.key_filter),
            ("m/c", t.key_sort),
            ("?", t.key_help),
            ("q", t.key_quit),
        ];
        let useful: Vec<_> = all.into_iter().filter(|(key, _)| !(light && *key == "k")).collect();
        keys_within(room, &useful, theme)
    };
    let mut title = Line::from(title);
    let beside = |title: &Line| room.saturating_sub(title.width() + 3);
    let notice = ui.notice().map(|notice| {
        // It is there for a few seconds, so how many programs there are can wait.
        if !ui.typing && ui.filter.is_empty() && notice.chars().count() > beside(&title) {
            title.spans.truncate(1);
        }
        Line::from(format!(" {} ", sentences(notice, beside(&title)))).right_aligned()
    });
    let mut block = card(title, theme.frame()).title_bottom(hints);
    if let Some(notice) = notice {
        block = block.title(notice);
    }
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);

    let columns = Columns::for_width(inner.width as usize);
    let [header, list] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    let mark = |sort| match ui.ascending {
        _ if ui.sort != sort => "",
        true => "▴",
        false => "▾",
    };
    let gap = " ".repeat(GAP);
    let mut weight = format!("{gap}{}{}", t.weight, mark(Sort::Weight));
    if Span::raw(&weight).width() > GAP + columns.weight {
        // The arrow goes into the gap, or it would be cut.
        weight = format!("{:>GAP$}{}", mark(Sort::Weight), t.weight);
    }
    let text = format!(
        "  {:<name$}{gap}{:<what$}{gap}{:>MEM$}{gap}{:>cpu$}{weight}",
        format!("{}{}", t.app, mark(Sort::Name)),
        format!("{}{}", t.what, mark(Sort::What)),
        format!("{}{}", t.memory, mark(Sort::Memory)),
        format!("CPU{}", mark(Sort::Cpu)),
        name = columns.name,
        what = columns.what,
        cpu = columns.spark + CPU,
    );
    frame.render_widget(Paragraph::new(text).style(theme.dim()), header);
    // Each with the gap before it, so that a click between two of them is not lost.
    let widths = [columns.name, columns.what, MEM, columns.spark + CPU, columns.weight].map(|width| GAP + width);
    let mut x = 0;
    for ((sort, head), (column, width)) in ui.heads.iter_mut().zip(Sort::ALL.into_iter().zip(widths)) {
        *sort = column;
        *head = Rect { x: header.x + x, width: width as u16, ..header }.intersection(header);
        x += width as u16;
    }

    let height = list.height as usize;
    let at = ui.selected.as_ref().and_then(|id| ui.rows.iter().position(|row| row == id)).unwrap_or(0);
    ui.scroll = ui.scroll.min(ui.rows.len().saturating_sub(height)).clamp((at + 1).saturating_sub(height), at);
    ui.list_area = list;

    if ui.rows.is_empty() {
        let text = if ui.filter.is_empty() { t.reading } else { t.no_match };
        frame.render_widget(Paragraph::new(text), list);
        return;
    }
    let lines: Vec<Line> = ui.rows[ui.scroll..]
        .iter()
        .take(height)
        .filter_map(|id| ui.row(id))
        .map(|app| app_row(app, ui, &columns, theme))
        .collect();
    frame.render_widget(Paragraph::new(lines), list);
}

fn app_row(app: &App, ui: &Ui, columns: &Columns, theme: &Theme) -> Line<'static> {
    let label = ui.label(app);
    let selected = ui.selected.as_deref() == Some(&app.id);
    let weight = app.weight(ui.reading.snapshot.mem_total);
    let gap = " ".repeat(GAP);

    let what = ui.what(app);
    let width = |text: &str| Span::raw(text).width();
    // How much of the explanation a remark has to leave. That nobody uses it matters more than the explanation.
    let (what, least) = match ui.wanted_ports(app) {
        // The port is what the user looks for, so it stays whole and the explanation gets what is left.
        Some(ports) => {
            let port = port_text(&ports, ui.text);
            let left = columns.what.saturating_sub(width(&port) + GAP);
            (if left < 8 { port } else { port + &gap + &fit(&what, left) }, columns.what)
        }
        None if app.unused.is_some() => (what, 12),
        None if columns.what >= 40 => (what, columns.what / 2),
        None => (what, columns.what),
    };
    let room = columns.what.saturating_sub(width(&what).min(least));
    let remark = remark(app, ui)
        .map(|remark| gap.clone() + &remark)
        .filter(|remark| width(remark) <= room || room >= 20)
        .map(|remark| fit(&remark, room))
        .unwrap_or_default();
    let what_width = columns.what.saturating_sub(width(&remark));
    let what = fit(&what, what_width);
    let pad = |text: &str, room: usize| " ".repeat(room.saturating_sub(width(text)));
    let name = fit(&label.name, columns.name);
    let (name_pad, what_pad) = (pad(&name, columns.name), pad(&what, what_width));

    let mut spans = vec![
        Span::raw(if selected { "▸ " } else { "  " }),
        Span::styled(name, theme.title()),
        Span::raw(name_pad + &gap),
        Span::raw(what),
        Span::styled(remark, theme.dim()),
        Span::raw(what_pad),
    ];
    spans.push(Span::raw(format!("{gap}{:>MEM$}{gap}", size(app.mem))));
    if let Some(history) = ui.history.apps.get(&app.id).filter(|_| columns.spark > 0) {
        // Full where the weight becomes high.
        spans.extend(spark(history, HIGH_CPU, columns.spark, theme));
    }
    spans.push(Span::raw(format!("{:>CPU$}{gap}", format!("{:.1}%", app.cpu))));
    let (bar, word) = weight_text(weight, ui.text);
    let text = if columns.weight >= 10 { format!("{bar} {word}") } else { word.into() };
    spans.push(Span::styled(format!("{text:<width$}", width = columns.weight), theme.weight(weight)));
    let line = Line::from(spans);
    if selected {
        // One flat highlight: mixed colours would turn into mixed backgrounds.
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        return Line::styled(text, theme.selected());
    }
    line
}

fn weight_text(weight: Weight, text: &Text) -> (&'static str, &'static str) {
    match weight {
        Weight::Low => ("■··", text.low),
        Weight::Medium => ("■■·", text.medium),
        Weight::High => ("■■■", text.high),
    }
}

pub fn kind_text(app: &App, text: &Text) -> String {
    let kind = match app.kind {
        Kind::Kernel => text.kind_system,
        Kind::Container => text.kind_container,
        Kind::Service => text.kind_service,
        Kind::Desktop => text.kind_desktop,
        Kind::Program => text.kind_program,
    };
    format!("{kind}, {}", processes(app.pids.len(), text))
}

/// What to know about a program in a few words. First that it was left alone, because that alone decides what to do with
/// it. Then swap, which is not memory in use.
fn remark(app: &App, ui: &Ui) -> Option<String> {
    if let Some(ago) = app.unused {
        return Some(fill(ui.text.unused, &[&roughly(ago)]));
    }
    let share = app.swap_share();
    if share >= 40.0 && app.swap >= 50 << 20 {
        return Some(fill(ui.text.in_swap, &[&format!("{share:.0}")]));
    }
    main_part(app, ui)
}

/// `52% vscode-pylance`, or `88% in my-project`, when one part explains most of the memory.
fn main_part(app: &App, ui: &Ui) -> Option<String> {
    let part = app.parts.first().filter(|p| p.key != "main" && app.parts.len() > 1)?;
    let share = 100.0 * part.mem as f64 / app.parts.iter().map(|p| p.mem).sum::<u64>().max(1) as f64;
    let name = part_name(app, part, ui);
    let text = if part.folder().is_some() { ui.text.in_folder } else { "{}% {}" };
    (share >= 40.0 && name != ui.label(app).name).then(|| fill(text, &[&format!("{share:.0}"), &name]))
}

fn part_name(app: &App, part: &Part, ui: &Ui) -> String {
    if app.id == LIGHT {
        return ui.app(&part.key).map(|app| ui.label(app).name).unwrap_or_default();
    }
    if let Some(label) = ui.labels.get(&format!("{}/{}", app.id, part.key)) {
        return label.name.clone();
    }
    if let Some(folder) = part.folder() {
        return clean(folder.rsplit('/').find(|name| !name.is_empty()).unwrap_or("/"));
    }
    let name = match part.key.as_str() {
        "main" => ui.text.part_main,
        "window" => ui.text.part_window,
        "extension" => ui.text.part_extension,
        "graphics" => ui.text.part_graphics,
        "network" => ui.text.part_network,
        "background" => ui.text.part_background,
        "helper" => ui.text.part_helper,
        other => other.strip_prefix("extension:").map_or(other, |name| name.rsplit('.').next().unwrap_or(name)),
    };
    clean(name)
}

/// Breaks at spaces, so that the number of lines is known before drawing.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut words = text.split_whitespace().peekable();
    while let Some(word) = words.next() {
        // A number means nothing without its unit.
        let is_unit = |next: &&str| ["MB", "GB", "TB"].iter().any(|unit| next.starts_with(unit));
        let unit = words.next_if(|next| word.ends_with(|c: char| c.is_ascii_digit()) && is_unit(next));
        let word = unit.map_or(word.into(), |unit| format!("{word} {unit}"));
        let line = lines.last_mut().unwrap();
        if line.is_empty() {
            *line = fit(&word, width);
        } else if Span::raw(format!("{line} {word}")).width() <= width {
            *line += " ";
            *line += &word;
        } else {
            lines.push(fit(&word, width));
        }
    }
    lines
}

fn detail(frame: &mut Frame, area: Rect, ui: &mut Ui, theme: &Theme, focused: bool) {
    let shown = |ui: &Ui| ui.row(ui.selected.as_deref()?).cloned();
    let title = shown(ui).map(|app| ui.label(&app).name).unwrap_or_default();
    let title = format!(" {} ", fit(&title, area.width.saturating_sub(4) as usize));
    let mut block = card(Span::styled(title, theme.title()), theme.frame());
    if focused {
        let t = ui.text;
        let all =
            [("Esc", t.key_back), ("↑↓", t.key_process), ("k", t.key_close), ("?", t.key_help), ("q", t.key_quit)];
        block = block.title_bottom(keys_within(area.width as usize - 2, &all, theme));
    }
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    let Some(app) = shown(ui) else { return };
    let (lines, picked) = detail_lines(&app, ui, inner.width as usize, theme);
    let height = inner.height as usize;
    // Keep the picked process in view. Without one, show the top.
    ui.detail_scroll = match picked.filter(|_| focused) {
        Some(at) => ui.detail_scroll.min(lines.len().saturating_sub(height)).clamp((at + 1).saturating_sub(height), at),
        None => 0,
    };
    frame.render_widget(Paragraph::new(lines).scroll((ui.detail_scroll as u16, 0)), inner);
}

/// `Running for 6h 12min. Unused for 5h. Opened by Visual Studio Code.`
fn origin(app: &App, ui: &Ui) -> String {
    let mut sentences = vec![fill(ui.text.running, &[&lasted(app.age)])];
    if let Some(ago) = app.unused {
        sentences.push(fill(ui.text.unused_note, &[&roughly(ago)]));
    }
    let openers: Vec<String> = app.openers.iter().filter_map(|id| Some(ui.label(ui.app(id)?).name)).collect();
    if !openers.is_empty() {
        sentences.push(fill(ui.text.opened_by, &[&listed(&openers, ui.text)]));
    }
    sentences.join(" ")
}

/// `Port 5432` or `Ports 80 and 443`
fn port_text(ports: &[u16], t: &Text) -> String {
    let ports: Vec<String> = ports.iter().map(u16::to_string).collect();
    fill(if ports.len() == 1 { t.port } else { t.ports }, &[&listed(&ports, t)])
}

/// `Also uses: network 2.6 MB/s.` What would read as zero is left out.
fn also_uses(app: &App, t: &Text) -> Option<String> {
    let mut uses = Vec::new();
    let gpu = format!("GPU {:.0}%", app.uses.gpu);
    if gpu != "GPU 0%" {
        uses.push(gpu);
    }
    if app.uses.gpu_mem >= 1 << 20 {
        uses.push(fill(t.uses_gpu_mem, &[&size(app.uses.gpu_mem)]));
    }
    for (moved, words) in [(app.uses.disk, t.uses_disk), (app.uses.net, t.uses_net)] {
        let moved = speed(moved);
        if moved != speed(0.0) {
            uses.push(fill(words, &[&moved]));
        }
    }
    (!uses.is_empty()).then(|| fill(t.also_uses, &[&uses.join(", ")]))
}

/// Also says which line holds the picked process.
fn detail_lines(app: &App, ui: &Ui, width: usize, theme: &Theme) -> (Vec<Line<'static>>, Option<usize>) {
    let (label, t) = (ui.label(app), ui.text);
    let mut lines: Vec<Line> = Vec::new();
    if !label.what.is_empty() {
        lines.extend(wrap(&label.what, width).into_iter().map(Line::from));
        lines.push(Line::default());
    }
    if !label.on_close.is_empty() {
        lines.push(Line::styled(t.if_closed, theme.title()));
        lines.extend(wrap(&label.on_close, width).into_iter().map(Line::from));
        lines.push(Line::default());
    }
    let (bar, word) = weight_text(app.weight(ui.reading.snapshot.mem_total), t);
    lines.push(Line::from(vec![
        Span::styled(format!("{bar} {word}"), theme.weight(app.weight(ui.reading.snapshot.mem_total))),
        Span::raw("  "),
        Span::raw(fill(t.totals, &[&size(app.mem), &format!("{:.1}", app.cpu), &processes(app.pids.len(), t)])),
    ]));
    if app.swap_share() >= 10.0 {
        lines.extend(wrap(&fill(t.swap_note, &[&size(app.swap)]), width).into_iter().map(Line::from));
    }
    // The light programs share a row, not a start.
    if app.id != LIGHT {
        lines.extend(wrap(&origin(app, ui), width).into_iter().map(Line::from));
    }
    let ports = ui.ports.get(&app.id).filter(|ports| !ports.is_empty()).map(|ports| port_text(ports, t) + ".");
    let more: Vec<String> = ports.into_iter().chain(also_uses(app, t)).collect();
    if !more.is_empty() {
        lines.extend(wrap(&more.join(" "), width).into_iter().map(Line::from));
    }

    let numbers = |mem: u64, cpu: f64| format!("{:>MEM$}  {:>CPU$}", size(mem), format!("{cpu:.1}%"));
    let numbers_width = MEM + 2 + CPU;
    if app.parts.len() > 1 {
        lines.push(Line::default());
        lines.push(Line::styled(t.inside, theme.title()));
        let total = app.parts.iter().map(|p| p.mem).sum::<u64>().max(1);
        let bar = (width / 5).min(20);
        let name = width.saturating_sub(bar + numbers_width + 4);
        for part in &app.parts {
            let text = part_name(app, part, ui);
            let text = if part.pids.len() > 1 { format!("{text} ({})", part.pids.len()) } else { text };
            let text = fit(&text, name);
            let pad = " ".repeat(name - Span::raw(&text).width() + 2);
            let share = 100.0 * part.mem as f64 / total as f64;
            let mut spans = vec![Span::raw(text + &pad)];
            spans.extend(meter(share, bar, Tone::Memory, theme));
            spans.push(Span::raw(format!("  {}", numbers(part.mem, part.cpu))));
            lines.push(Line::from(spans));
            let what = ui.labels.get(&format!("{}/{}", app.id, part.key)).map(|label| label.what.clone());
            let unused = part.unused.map(|ago| fill(t.unused, &[&roughly(ago)]));
            if let Some(note) = what.or(unused) {
                lines.push(Line::styled(fit(&format!("  {note}"), width), theme.dim()));
            }
        }
    }

    lines.push(Line::default());
    lines.push(Line::styled(t.process_list, theme.title()));
    let mut picked = None;
    // Only worth a column when there are parts to tell apart.
    let part_width = if app.parts.len() > 1 { (width / 4).min(24) } else { 0 };
    for p in ui.processes(app) {
        let command = clean(&if p.args.is_empty() { p.comm.clone() } else { p.args.join(" ") });
        let mut spans = vec![Span::raw(format!("{:>7}  {}  ", p.pid, numbers(p.mem, p.cpu)))];
        let mut used = numbers_width + 11;
        if let Some(part) = app.parts.iter().find(|part| part_width > 0 && part.pids.contains(&p.pid)) {
            let name = fit(&part_name(app, part, ui), part_width);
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

/// `keep` is a range of lines that has to be on screen when not everything fits. Returns where the lines are.
pub fn popup(
    frame: &mut Frame,
    area: Rect,
    title: impl Into<String>,
    lines: Vec<Line<'static>>,
    hints: &[(&'static str, &'static str)],
    keep: Range<usize>,
    theme: &Theme,
) -> Rect {
    let hints = keys_within(area.width as usize - 2, hints, theme);
    let title = title.into();
    let content = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
    // Room around the text, as much of it as the screen has.
    let free = |whole: u16, content: usize| whole.saturating_sub(content as u16 + 2) / 2;
    let margin = Margin::new(free(area.width, content.into()).clamp(1, 3), free(area.height, lines.len()).min(1));
    let width = (content + 2 * margin.horizontal).max(hints.width().max(Span::raw(&title).width()) as u16 + 2) + 2;
    let height = lines.len() as u16 + 2 * margin.vertical + 2;
    let area = area.centered(Constraint::Length(width.min(area.width)), Constraint::Length(height.min(area.height)));
    let block = card(Span::styled(title, theme.title()), theme.accent()).title_bottom(hints);
    let inner = block.inner(area).inner(margin);
    let scroll = keep.end.saturating_sub(inner.height as usize).min(keep.start);
    frame.render_widget(Clear, area);
    frame.buffer_mut().set_style(area, theme.base());
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), inner);
    inner
}

fn close_dialog(frame: &mut Frame, area: Rect, closing: &Closing, t: &Text, theme: &Theme) {
    let width = (area.width as usize).saturating_sub(8).min(64);
    let text = |text: &str| wrap(text, width).into_iter().map(Line::from).collect::<Vec<_>>();
    let mut lines = text(&closing.size);
    let hints: &[_] = match (&closing.stage, &closing.verdict) {
        (Stage::Ask, Verdict::Allowed { .. }) => {
            if !closing.on_close.is_empty() {
                lines.extend(text(&closing.on_close));
            }
            // The explanation may have said it already, or that everything is saved.
            if !closing.on_close.to_lowercase().contains(t.saving) {
                lines.push(Line::default());
                lines.extend(text(t.unsaved));
            }
            &[("y", t.key_yes), ("Esc", t.key_cancel)]
        }
        (Stage::Ask, Verdict::Protected(why)) => {
            lines.push(Line::default());
            let why = match why {
                Reason::System => t.part_of_system,
                Reason::Session => t.part_of_session,
                Reason::RunsTelltop => t.runs_telltop,
            };
            lines.extend(text(&fill(t.will_not_close, &[why])));
            &[("Esc", t.key_back)]
        }
        (Stage::Ask, Verdict::Commands(commands)) => {
            lines.push(Line::default());
            lines.extend(text(t.run_yourself));
            // Never wrapped: a broken command cannot be copied.
            lines.extend(commands.iter().map(|c| Line::styled(format!("  {c}"), theme.title())));
            &[("Esc", t.key_back)]
        }
        (Stage::Waiting(_), _) => {
            lines = text(&fill(t.closing, &[&closing.name]));
            &[("Esc", t.key_no_wait)]
        }
        (Stage::Stubborn(left), _) => {
            let count = left.len().to_string();
            lines = text(&fill(if left.len() == 1 { t.one_left } else { t.many_left }, &[&count]));
            lines.extend(text(t.forcing));
            &[("f", t.key_force), ("Esc", t.key_leave)]
        }
        (Stage::Failed(why), _) => {
            lines = text(&fill(t.could_not_close, &[why.trim_end_matches('.')]));
            &[("Esc", t.key_back)]
        }
    };
    let title = fill(t.close_title, &[&fit(&closing.name, width.saturating_sub(10))]);
    popup(frame, area, format!(" {title} "), lines, hints, 0..0, theme);
}

fn diagnosis(frame: &mut Frame, area: Rect, diagnosing: &Diagnosing, ui: &Ui, theme: &Theme) {
    let width = (area.width as usize).saturating_sub(8).min(72);
    let text = |text: &str| wrap(text, width).into_iter().map(Line::from).collect::<Vec<_>>();
    let t = ui.text;
    let mut keep = 0..0;
    let (lines, hints) = match &diagnosing.answer {
        Answer::Off => (text(t.diagnosis_off), vec![("Enter", t.key_options), ("Esc", t.key_back)]),
        Answer::Waiting => (text(t.diagnosis_waiting), vec![("Esc", t.key_cancel)]),
        Answer::Failed(why) => (
            text(&fill(t.diagnosis_failed, &[why.trim_end_matches('.')])),
            vec![("a", t.key_again), ("Esc", t.key_back)],
        ),
        Answer::Ready(ready) => {
            let mut lines = text(&ready.summary);
            for (i, tip) in ready.suggestions.iter().enumerate() {
                lines.push(Line::default());
                let start = lines.len();
                let picked = i == diagnosing.picked;
                let advice = match tip.advice {
                    Advice::Close => t.advice_close,
                    Advice::Restart => t.advice_restart,
                    Advice::Keep => t.advice_keep,
                };
                let app = ui.app(&tip.app_id);
                let name = app.map_or_else(
                    || t.already_closed.into(),
                    |app| format!("{}  {}", ui.label(app).name, size(app.mem)),
                );
                let head = fit(&format!("{} {advice:<9} {name}", if picked { "▸" } else { " " }), width);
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
            let hints = if ready.suggestions.is_empty() {
                vec![("Esc", t.key_back), ("a", t.key_ask_again)]
            } else {
                vec![
                    ("Esc", t.key_back),
                    ("↑↓", t.key_pick),
                    ("Enter", t.key_details),
                    ("k", t.key_close_it),
                    ("a", t.key_ask_again),
                ]
            };
            (lines, hints)
        }
    };
    popup(frame, area, format!(" {} ", t.diagnosis), lines, &hints, keep, theme);
}

fn update(frame: &mut Frame, area: Rect, news: &News, ui: &Ui, theme: &Theme) {
    let width = (area.width as usize).saturating_sub(8).min(60);
    let text = |text: &str| wrap(text, width).into_iter().map(Line::from).collect::<Vec<_>>();
    let t = ui.text;
    let words = news.words(t);
    let mut lines = text(&words);
    let hints: &[_] = match (news, ui.way.advice(t)) {
        (News::Looking | News::Installing(_), _) => &[("Esc", t.key_no_wait)],
        (News::Newest | News::Failed(_), _) => &[("Esc", t.key_back)],
        (News::Installed(_), _) => &[("Enter", t.key_reopen), ("Esc", t.key_later)],
        (News::Out(version), advice) => {
            let version = version.to_string();
            if let Some((before, after)) = words.split_once(&version) {
                let parts = [before.to_string().into(), Span::styled(version, theme.title()), after.to_string().into()];
                lines = vec![Line::from_iter(parts)];
            }
            if let Some((sentence, what)) = advice {
                lines.push(Line::default());
                lines.extend(text(sentence));
                // Never wrapped: a broken command cannot be copied.
                lines.push(Line::styled(format!("  {what}"), theme.title()));
            }
            // A package is on that page too.
            if ui.way != Way::Package {
                lines.extend([Line::default(), Line::styled(t.what_changed, theme.dim()), Line::from(PAGE)]);
            }
            if advice.is_none() { &[("Enter", t.key_update), ("Esc", t.key_later)] } else { &[("Esc", t.key_back)] }
        }
    };
    popup(frame, area, format!(" {} ", t.option_names[menu::VERSION]), lines, hints, 0..0, theme);
}

fn help(frame: &mut Frame, area: Rect, t: &Text, theme: &Theme) {
    let names = ["↑ ↓", "Enter", "a", "k", "/", "m  c", "Esc", "q", t.memory, "CPU", t.weight, ""];
    let mut lines: Vec<Line> = names
        .iter()
        .zip(t.help_rows)
        .map(|(key, what)| Line::from(vec![Span::styled(format!("{key:<8}"), theme.key()), Span::raw(what)]))
        .collect();
    // Keys first, then what the columns mean.
    lines.insert(8, Line::default());
    popup(frame, area, format!(" {} ", t.help), lines, &[("Esc", t.key_back)], 0..0, theme);
}
