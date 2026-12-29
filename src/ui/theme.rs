//! Colours repeat what words, heights and bar lengths already say. See DESIGN.md.

use crate::group::Weight;
use ratatui::buffer::Cell;
use ratatui::style::{Color, Modifier, Style};
use std::{env, mem};

/// What a colour stands for. Each has its own card, border and steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Cpu,
    Memory,
    Disk,
}

/// Themes that paint the screen. The others keep what the terminal has.
struct Paper {
    back: Color,
    text: Color,
    muted: Color,
}

struct Palette {
    name: &'static str,
    paper: Option<Paper>,
    /// From little to full, by `Tone`. Each step stands out more than the one before, whatever its hue.
    steps: [[Color; 4]; 3],
    borders: [Color; 3],
    /// Border of the list and the detail.
    frame: Color,
    /// The empty part of a meter. Drawn as dim dots when there is no colour for it.
    empty: Option<Color>,
    key: Color,
}

/// `paper` is back, text and muted text. `lines` is frame, empty and key.
const fn painted(
    name: &'static str,
    paper: [u32; 3],
    steps: [[u32; 4]; 3],
    borders: [u32; 3],
    lines: [u32; 3],
) -> Palette {
    const fn four(c: [u32; 4]) -> [Color; 4] {
        [rgb(c[0]), rgb(c[1]), rgb(c[2]), rgb(c[3])]
    }
    Palette {
        name,
        paper: Some(Paper { back: rgb(paper[0]), text: rgb(paper[1]), muted: rgb(paper[2]) }),
        steps: [four(steps[0]), four(steps[1]), four(steps[2])],
        borders: [rgb(borders[0]), rgb(borders[1]), rgb(borders[2])],
        frame: rgb(lines[0]),
        empty: Some(rgb(lines[1])),
        key: rgb(lines[2]),
    }
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// `part` of the way from one colour to the other, from 0 to 1.
fn mix(from: Color, to: Color, part: f64) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(x, y, z)) = (from, to) else { return from };
    let between = |from: u8, to: u8| (f64::from(from) + (f64::from(to) - f64::from(from)) * part).round() as u8;
    Color::Rgb(between(r, x), between(g, y), between(b, z))
}

/// The first one is the default.
static THEMES: [Palette; 8] = [
    painted(
        "telltop",
        [0x15171c, 0xd8dce4, 0x868d99],
        [
            [0x2f66d8, 0x36a3f0, 0x7fdcf5, 0xf2fbff],
            [0xb048a0, 0xe66fa6, 0xffaebc, 0xffece6],
            [0xb0601c, 0xe8961e, 0xffca4a, 0xfff4c2],
        ],
        [0x355a94, 0x863d6b, 0x865a22],
        [0x4a5260, 0x363b46, 0x6c9bd2],
    ),
    painted(
        "dracula",
        [0x282a36, 0xf8f8f2, 0x9aa5cf],
        [
            [0x8358d9, 0x7496ff, 0x87cbfd, 0xcdf5ff],
            [0xcd2e8b, 0xfe63a6, 0xfeadc1, 0xffe9eb],
            [0xb05b07, 0xd48c13, 0xe4c062, 0xf2f0c8],
        ],
        [0x705ca5, 0xa14a77, 0x925b34],
        [0x565a75, 0x44475a, 0xbd93f9],
    ),
    painted(
        "nord",
        [0x2e3440, 0xe5e9f0, 0x9aa8bf],
        [
            [0x4c759f, 0x67a2c5, 0x93ccdf, 0xd8f3f6],
            [0x93618e, 0xc389b3, 0xe9b5d3, 0xffe8f2],
            [0xa16336, 0xc79056, 0xe1bf89, 0xf7edd4],
        ],
        [0x586f88, 0x81647e, 0x8a654c],
        [0x4c566a, 0x434c5e, 0x88c0d0],
    ),
    painted(
        "gruvbox",
        [0x282828, 0xebdbb2, 0xa89984],
        [
            [0x0b7f84, 0x4aaaa4, 0x8cd1c3, 0xd9f4e9],
            [0xb25274, 0xe37c93, 0xffaeb6, 0xffe9e8],
            [0xb75609, 0xdf8609, 0xf0bb5c, 0xf9eec4],
        ],
        [0x3e7073, 0x905769, 0x965934],
        [0x504945, 0x45403d, 0xfabd2f],
    ),
    painted(
        "tokyo-night",
        [0x1a1b26, 0xc0caf5, 0x8089b3],
        [
            [0x456dd1, 0x3f9ff9, 0x76cdff, 0xd2f3ff],
            [0x855ec0, 0xb885e9, 0xe3b1fe, 0xfbe8ff],
            [0xb45815, 0xdb8833, 0xf1ba70, 0xfdecc9],
        ],
        [0x49629b, 0x6e5991, 0x8c5637],
        [0x414868, 0x343a55, 0x7aa2f7],
    ),
    painted(
        "mono",
        [0x16171a, 0xd8dade, 0x8d9096],
        [
            [0x727272, 0x9b9b9b, 0xc4c4c4, 0xeeeeee],
            [0x727272, 0x9b9b9b, 0xc4c4c4, 0xeeeeee],
            [0x727272, 0x9b9b9b, 0xc4c4c4, 0xeeeeee],
        ],
        [0x555555, 0x555555, 0x555555],
        [0x45484f, 0x34363b, 0xd8dade],
    ),
    // The only light one, so more is darker.
    painted(
        "paper",
        [0xf6f2e9, 0x2b2a27, 0x6b675e],
        [
            [0x4bafe4, 0x0084cd, 0x045aa6, 0x0c3077],
            [0xee84b8, 0xd04ba0, 0xa01f81, 0x650358],
            [0xd29b5a, 0xbc6b00, 0x8f4500, 0x5d2200],
        ],
        [0x6fb9e3, 0xec97bf, 0xd4a976],
        [0xc4bdae, 0xddd7ca, 0x1f5fa8],
    ),
    // The terminal's own 16 colours, on its own background.
    Palette {
        name: "terminal",
        paper: None,
        steps: [
            [Color::Blue, Color::Cyan, Color::LightCyan, Color::Reset],
            [Color::Magenta, Color::Magenta, Color::LightMagenta, Color::Reset],
            [Color::Yellow, Color::Yellow, Color::LightYellow, Color::Reset],
        ],
        borders: [Color::Blue, Color::Magenta, Color::Yellow],
        frame: Color::DarkGray,
        empty: None,
        key: Color::Cyan,
    },
];

static PLAIN: Palette = Palette {
    name: "",
    paper: None,
    steps: [[Color::Reset; 4]; 3],
    borders: [Color::Reset; 3],
    frame: Color::Reset,
    empty: None,
    key: Color::Reset,
};

#[derive(Clone, Copy)]
pub struct Theme {
    palette: &'static Palette,
}

impl Theme {
    pub const NAMES: [&str; 8] = {
        let mut names = [""; 8];
        let mut i = 0;
        while i < 8 {
            names[i] = THEMES[i].name;
            i += 1;
        }
        names
    };

    /// The theme with this name, or the closest thing that this terminal can show.
    pub fn named(name: &str) -> Self {
        if env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
            return Self::plain();
        }
        let exact = env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit");
        Self::exact(if exact { name } else { "terminal" })
    }
    pub fn exact(name: &str) -> Self {
        Self { palette: THEMES.iter().find(|p| p.name == name).unwrap_or(&THEMES[0]) }
    }
    pub fn plain() -> Self {
        Self { palette: &PLAIN }
    }
    /// Empty without colour.
    pub fn name(&self) -> &'static str {
        self.palette.name
    }

    /// Text on the background of the theme.
    pub fn base(&self) -> Style {
        self.palette.paper.as_ref().map_or(Style::new(), |paper| Style::new().fg(paper.text).bg(paper.back))
    }

    /// One of four flat colours for `at`, from 0 to 1. The jump between them is meant to show.
    pub fn step(&self, tone: Tone, at: f64) -> Style {
        Style::new().fg(self.palette.steps[tone as usize][((at * 4.0) as usize).min(3)])
    }
    /// Like `step`, without the first one, which is too faint to read.
    pub fn number(&self, tone: Tone, at: f64) -> Style {
        self.step(tone, at.max(0.25))
    }
    pub fn border(&self, tone: Tone) -> Style {
        self.line(self.palette.borders[tone as usize])
    }
    pub fn frame(&self) -> Style {
        self.line(self.palette.frame)
    }
    /// Lines stay behind the text, with or without colour.
    fn line(&self, colour: Color) -> Style {
        if colour == Color::Reset { self.dim() } else { Style::new().fg(colour) }
    }
    /// Sign and style for the empty part of a meter.
    pub fn empty(&self) -> (&'static str, Style) {
        self.palette.empty.map_or(("·", self.dim()), |colour| ("■", Style::new().fg(colour)))
    }
    pub fn accent(&self) -> Style {
        Style::new().fg(self.palette.key)
    }
    /// For text on a border, which would take the look of the border.
    pub fn text(&self) -> Style {
        let text = self.palette.paper.as_ref().map_or(Color::Reset, |paper| paper.text);
        Style::new().fg(text).remove_modifier(Modifier::DIM)
    }
    pub fn title(&self) -> Style {
        self.text().add_modifier(Modifier::BOLD)
    }
    pub fn dim(&self) -> Style {
        match &self.palette.paper {
            Some(paper) => Style::new().fg(paper.muted),
            None => Style::new().fg(Color::Reset).add_modifier(Modifier::DIM),
        }
    }
    pub fn key(&self) -> Style {
        self.title().fg(self.palette.key)
    }
    pub fn selected(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED)
    }
    /// For what is behind a dialog: still in place, but almost gone.
    pub fn fade(&self, cell: &mut Cell) {
        let Some(paper) = &self.palette.paper else {
            // Colours of the terminal cannot be mixed.
            cell.set_style(self.frame().remove_modifier(Modifier::BOLD | Modifier::REVERSED));
            return;
        };
        if cell.modifier.contains(Modifier::REVERSED) {
            mem::swap(&mut cell.fg, &mut cell.bg);
        }
        cell.modifier = Modifier::empty();
        cell.fg = mix(cell.fg, paper.back, 0.78);
        cell.bg = mix(cell.bg, paper.back, 0.88);
    }
    pub fn weight(&self, weight: Weight) -> Style {
        match weight {
            Weight::Low => self.number(Tone::Cpu, 0.0),
            Weight::Medium => self.number(Tone::Cpu, 0.5),
            Weight::High => self.number(Tone::Cpu, 1.0).add_modifier(Modifier::BOLD),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From 0 to 100: lightness (CIE L*) as seen with normal vision, protanopia, deuteranopia and tritanopia (Machado, 2009).
    fn lightness(colour: Color) -> [f64; 4] {
        const SIGHT: [[[f64; 3]; 3]; 4] = [
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
            [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
            [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
        ];
        let Color::Rgb(r, g, b) = colour else { panic!("{colour:?} is not an exact colour") };
        let light = [r, g, b].map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        });
        SIGHT.map(|sight| {
            let seen = sight.map(|row| (0..3).map(|i| row[i] * light[i]).sum::<f64>().clamp(0.0, 1.0));
            let y = 0.2126 * seen[0] + 0.7152 * seen[1] + 0.0722 * seen[2];
            if y > 0.008856 { 116.0 * y.cbrt() - 16.0 } else { 903.3 * y }
        })
    }

    /// Contrast ratio of the WCAG, from 1 to 21.
    fn contrast(a: Color, b: Color) -> f64 {
        let light = |colour| {
            let l = lightness(colour)[0];
            if l > 8.0 { ((l + 16.0) / 116.0).powi(3) } else { l / 903.3 }
        };
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn steps_can_be_told_apart_by_lightness_alone() {
        for theme in THEMES.iter().filter(|t| t.paper.is_some()) {
            let back = lightness(theme.paper.as_ref().unwrap().back)[0];
            for pair in theme.steps.iter().flat_map(|steps| steps.windows(2)) {
                for (one, next) in lightness(pair[0]).into_iter().zip(lightness(pair[1])) {
                    // Each step is further from the background.
                    let gap = if back < 50.0 { next - one } else { one - next };
                    assert!(gap >= 9.0, "{} {pair:?}: {one:.0} to {next:.0}", theme.name);
                }
            }
        }
    }

    #[test]
    fn text_can_be_read_on_every_background() {
        for theme in &THEMES {
            let Some(paper) = &theme.paper else { continue };
            for (what, colour, least) in
                [("text", paper.text, 7.0), ("muted", paper.muted, 4.5), ("key", theme.key, 4.5)]
            {
                let ratio = contrast(colour, paper.back);
                assert!(ratio >= least, "{} {what}: {ratio:.1}", theme.name);
            }
            for number in theme.steps.iter().flat_map(|steps| &steps[1..]) {
                let ratio = contrast(*number, paper.back);
                assert!(ratio >= 3.0, "{} {number:?}: {ratio:.1}", theme.name);
            }
        }
    }
}
