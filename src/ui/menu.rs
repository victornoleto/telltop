//! The menu behind Esc, and the options.

use super::draw::{popup, wrap};
use super::{Theme, Tone, Ui};
use crate::config::{self, Ai, Config, Provider, Update};
use crate::text::{Text, fill};
use crate::update::Way;
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Clear;

/// Rows of the options.
pub const THEME: usize = 0;
pub const LANGUAGE: usize = 1;
pub const REFRESH: usize = 2;
pub const PROVIDER: usize = 3;
pub const MODEL: usize = 4;
pub const VERSION: usize = 5;
/// Columns before the value of an option, to tell a click on `‹` from one on the value.
pub const VALUE_AT: u16 = 16;
/// Columns before the key that looks for a new version, after the longest value beside it.
pub const LOOK_AT: u16 = 39;

/// Moves one option to its next or previous value. What `before` had stays among the choices, even when it was
/// written by hand.
pub fn turn(config: &mut Config, before: &Config, row: usize, by: isize) {
    match row {
        THEME => config.theme = next(&Theme::NAMES.map(String::from), &config.theme, by),
        LANGUAGE => {
            let mut tags = Text::ALL.map(|text| text.tag.to_string()).to_vec();
            if !before.language.is_empty() && !tags.contains(&before.language) {
                tags.push(before.language.clone());
            }
            let mut now = config.language();
            if !tags.contains(&now) {
                now = Text::of(&now).tag.into();
            }
            config.language = next(&tags, &now, by);
        }
        REFRESH => {
            let mut times = vec![500, 1000, 2000, 3000, 5000, 10000, before.refresh_ms];
            times.sort();
            times.dedup();
            config.refresh_ms = next(&times, &config.refresh_ms, by);
        }
        PROVIDER => {
            let ready: Vec<Provider> = Provider::ALL.into_iter().filter(|p| config.offers(*p)).collect();
            let provider = next(&ready, &config.ai.provider, by);
            config.ai = if provider == before.ai.provider {
                before.ai.clone()
            } else {
                // Written down, so that a new default in a later version does not change what the user has.
                Ai { provider, model: config.models(provider).into_iter().next() }
            };
        }
        MODEL => {
            let mut models = config.models(config.ai.provider);
            if let Some(model) = before.ai.model.as_ref().filter(|_| before.ai.provider == config.ai.provider)
                && !models.contains(model)
            {
                models.push(model.clone());
            }
            if !models.is_empty() {
                config.ai.model = Some(next(&models, &config.connection().model, by));
            }
        }
        VERSION => config.update = next(&Update::ALL, &config.update, by),
        _ => {}
    }
}

fn next<T: Clone + PartialEq>(all: &[T], now: &T, by: isize) -> T {
    let at = all.iter().position(|one| one == now).unwrap_or(0) as isize;
    all[(at + by).rem_euclid(all.len() as isize) as usize].clone()
}

const LOGO: [&str; 6] = [
    "████████╗███████╗██╗     ██╗     ████████╗ ██████╗ ██████╗ ",
    "╚══██╔══╝██╔════╝██║     ██║     ╚══██╔══╝██╔═══██╗██╔══██╗",
    "   ██║   █████╗  ██║     ██║        ██║   ██║   ██║██████╔╝",
    "   ██║   ██╔══╝  ██║     ██║        ██║   ██║   ██║██╔═══╝ ",
    "   ██║   ███████╗███████╗███████╗   ██║   ╚██████╔╝██║     ",
    "   ╚═╝   ╚══════╝╚══════╝╚══════╝   ╚═╝    ╚═════╝ ╚═╝     ",
];
const LOGO_WIDTH: u16 = 59;

/// Three rows high. Only the letters that the menu needs, in every language.
pub fn letter(c: char) -> [&'static str; 3] {
    match c {
        'A' => ["╔═╗", "╠═╣", "╩ ╩"],
        'D' => ["╔╦╗", " ║║", "═╩╝"],
        'E' => ["╔═╗", "║╣ ", "╚═╝"],
        'H' => ["╦ ╦", "╠═╣", "╩ ╩"],
        'I' => ["╦", "║", "╩"],
        'J' => [" ╦", " ║", "╚╝"],
        'L' => ["╦  ", "║  ", "╩═╝"],
        'N' => ["╔╗╔", "║║║", "╝╚╝"],
        'O' => ["╔═╗", "║ ║", "╚═╝"],
        'P' => ["╔═╗", "╠═╝", "╩  "],
        'Q' => ["╔═╗ ", "║═╬╗", "╚═╝╚"],
        'R' => ["╦═╗", "╠╦╝", "╩╚═"],
        'S' => ["╔═╗", "╚═╗", "╚═╝"],
        'T' => ["╔╦╗", " ║ ", " ╩ "],
        'U' => ["╦ ╦", "║ ║", "╚═╝"],
        'Y' => ["╦ ╦", "╚╦╝", " ╩ "],
        _ => ["", "", ""],
    }
}

fn thin(c: char) -> char {
    let at = "╔╗╚╝═║╠╣╦╩╬".chars().position(|double| double == c);
    at.and_then(|at| "┌┐└┘─│├┤┬┴┼".chars().nth(at)).unwrap_or(c)
}

/// Leaves what is behind the spaces alone.
fn put(frame: &mut Frame, x: u16, y: u16, text: &str, style: impl Fn(char) -> Style) {
    let area = frame.area();
    for (i, c) in text.chars().enumerate().filter(|(_, c)| *c != ' ') {
        let at = (x + i as u16, y);
        if area.contains(at.into()) {
            frame.buffer_mut()[at].set_char(c).set_style(style(c));
        }
    }
}

/// Returns where each item is, for the mouse.
pub fn menu(frame: &mut Frame, area: Rect, picked: usize, text: &Text, theme: &Theme) -> Vec<Rect> {
    let big = area.height >= 21;
    let height = LOGO.len() as u16 + 2 + if big { 9 } else { 3 };
    let place = area.centered(Constraint::Length(LOGO_WIDTH), Constraint::Length(height));
    let room = Rect { x: place.x.saturating_sub(3), y: place.y.saturating_sub(1), width: 65, height: height + 2 };
    frame.render_widget(Clear, room.intersection(area));
    frame.buffer_mut().set_style(room.intersection(area), theme.base());

    let (x, mut y) = (place.x, place.y);
    for (i, line) in LOGO.iter().enumerate() {
        let block = theme.step(Tone::Cpu, 1.0 - (i as f64 + 0.5) / 5.0);
        put(frame, x, y, line, |c| if c == '█' { block } else { theme.frame() });
        y += 1;
    }
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    put(frame, x + LOGO_WIDTH - 3 - version.len() as u16, y, version, |_| theme.dim());
    y += 2;

    let mut spots = Vec::new();
    for (i, word) in text.menu.iter().enumerate() {
        let on = i == picked;
        let rows: Vec<String> = if big {
            (0..3).map(|row| word.chars().map(|c| letter(c)[row]).collect()).collect()
        } else {
            vec![word.to_string()]
        };
        let (width, height) = (rows[0].chars().count() as u16, rows.len() as u16);
        let x = area.x + area.width.saturating_sub(width) / 2;
        spots.push(Rect { x: x.saturating_sub(3), y, width: width + 6, height });
        for (row, line) in rows.iter().enumerate() {
            // Double lines and an arrow, so that the pick does not depend on colour.
            let line: String = if on { line.clone() } else { line.chars().map(thin).collect() };
            put(frame, x, y + row as u16, &line, |_| if on { theme.key() } else { theme.dim() });
        }
        if on {
            put(frame, x.saturating_sub(3), y + height / 2, "▸", |_| theme.key());
        }
        y += height;
    }
    spots
}

/// Returns where each option is, for the mouse.
pub fn options(frame: &mut Frame, area: Rect, picked: usize, ui: &Ui, theme: &Theme) -> Vec<Rect> {
    let (text, config) = (ui.text, &ui.config);
    let width = (area.width as usize).saturating_sub(4).min(66);
    let language = config.language();
    let language = Text::ALL.iter().find(|t| t.tag == language).map_or(language.clone(), |t| t.language.into());
    let model = config.connection().model;
    let values = [
        config.theme.clone(),
        language,
        format!("{} s", config.refresh_ms as f64 / 1000.0),
        provider_name(config.ai.provider, text).into(),
        if model.is_empty() { "–".into() } else { model.clone() },
        text.update_values[config.update as usize].into(),
    ];

    let mut hints: Vec<String> = hint(picked, ui, theme).iter().flat_map(|h| wrap(h, width)).collect();
    // Always the same height, or the panel would jump from option to option.
    hints.resize(if width < 60 { 4 } else { 3 }, String::new());
    // Three sections, with a line between them when there is room for it.
    let gap = if area.height as usize >= values.len() + hints.len() + 8 { vec![Line::default()] } else { Vec::new() };

    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for (i, (name, value)) in text.option_names.iter().zip(values).enumerate() {
        match i {
            THEME => lines.push(Line::styled(text.look, theme.dim())),
            PROVIDER | VERSION => {
                lines.extend(gap.clone());
                let title = if i == PROVIDER { text.ai } else { concat!("telltop ", env!("CARGO_PKG_VERSION")) };
                lines.push(Line::styled(title, theme.dim()));
            }
            _ => {}
        }
        let on = i == picked;
        let mark = if on { theme.key() } else { theme.dim() };
        let turns = i != MODEL || !model.is_empty();
        let (left, right) = if turns { ("‹ ", " ›") } else { ("  ", "") };
        let name_width = VALUE_AT as usize - 2;
        let mut line = Line::from(vec![
            Span::styled(format!("{} {name:<name_width$}", if on { "▸" } else { " " }), mark_name(on, theme)),
            Span::styled(left, mark),
            Span::styled(value, if on { theme.title() } else { Style::new() }),
            Span::styled(right, mark),
        ]);
        if i == THEME {
            line.push_span(" ".repeat(32_usize.saturating_sub(line.width())));
            for tone in [Tone::Cpu, Tone::Memory, Tone::Disk] {
                line.push_span(" ");
                (0..4).for_each(|step| line.push_span(Span::styled("■", theme.step(tone, f64::from(step) / 4.0))));
            }
            let at = Theme::NAMES.iter().position(|name| *name == config.theme).unwrap_or(0) + 1;
            let place = fill(text.place, &[&at.to_string(), &Theme::NAMES.len().to_string()]);
            line.push_span(Span::styled(format!("  {place}"), theme.dim()));
        }
        if i == VERSION {
            line.push_span(" ".repeat((LOOK_AT as usize).saturating_sub(line.width())));
            line.extend([Span::styled("u", theme.key()), Span::styled(format!(" {}", text.key_look), theme.dim())]);
        }
        rows.push(lines.len() as u16);
        lines.push(line);
    }

    lines.push(Line::default());
    lines.extend(hints.into_iter().map(|hint| Line::styled(format!("{hint:<width$}"), theme.dim())));

    let keys = [("Enter", text.key_save), ("Esc", text.key_cancel), ("←→", text.key_change), ("↑↓", text.key_pick)];
    let inner = popup(frame, area, format!(" {} ", text.options), lines, &keys, 0..0, theme);
    rows.into_iter().map(|row| Rect { y: inner.y + row, height: 1, ..inner }.intersection(inner)).collect()
}

fn mark_name(on: bool, theme: &Theme) -> Style {
    if on { theme.key() } else { Style::new() }
}

pub fn provider_name(provider: Provider, text: &Text) -> &'static str {
    match provider {
        Provider::Off => text.off,
        Provider::Custom => text.custom,
        other => other.title(),
    }
}

/// What the picked option means, and whether the provider is ready to be used.
fn hint(row: usize, ui: &Ui, theme: &Theme) -> Vec<String> {
    let (config, text) = (&ui.config, ui.text);
    match row {
        THEME if theme.name() != config.theme => vec![text.theme_limited.into()],
        THEME => vec![text.theme_hint.into()],
        LANGUAGE => vec![text.language_hint.into()],
        REFRESH => vec![text.refresh_hint.into()],
        MODEL => vec![fill(text.model_hint, &[config.ai.provider.id()])],
        VERSION => match (config.update, &ui.way) {
            (Update::Off, _) => vec![text.update_off_hint.into()],
            (Update::Install, Way::Cargo | Way::Package) => vec![text.update_only_tells.into()],
            _ => vec![text.update_hint.into()],
        },
        _ => {
            let to = config.connection();
            let ready = |ready: bool, yes: &str, no: &str, what: &str| {
                if ready { format!("✓ {}", fill(yes, &[what])) } else { format!("✗ {}", fill(no, &[what])) }
            };
            let how = match (to.provider, &to.api_key_env) {
                (Provider::Off, _) => return vec![text.off_hint.into()],
                (Provider::Anthropic, None) => text.anthropic_hint.into(),
                (_, Some(name)) => ready(std::env::var_os(name).is_some(), text.key_hint, text.variable_missing, name),
                (provider, None) => match provider.command() {
                    Some(tool) => ready(config::installed(tool), text.command_hint, text.not_found, tool),
                    None => fill(text.address_hint, &[&to.base_url.unwrap_or_default()]),
                },
            };
            vec![how, text.sent_hint.into()]
        }
    }
}
