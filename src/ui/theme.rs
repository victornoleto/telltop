//! Colours repeat what words, heights and bar lengths already say. See DESIGN.md.

use crate::group::Weight;
use ratatui::style::{Color, Modifier, Style};
use std::env;

/// What a colour stands for. Each has its own card, border and steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Cpu,
    Memory,
    Disk,
}

struct Palette {
    /// From little to full, by `Tone`. Each step stands out more than the one before, whatever its hue.
    steps: [[Color; 4]; 3],
    borders: [Color; 3],
    /// Border of the list and the detail.
    frame: Color,
    /// The empty part of a meter. Drawn as dim dots when there is no colour for it.
    empty: Option<Color>,
    key: Color,
}

const DARK: Palette = Palette {
    steps: [
        [rgb(0x2f66d8), rgb(0x36a3f0), rgb(0x7fdcf5), rgb(0xf2fbff)],
        [rgb(0xb048a0), rgb(0xe66fa6), rgb(0xffaebc), rgb(0xffece6)],
        [rgb(0xb0601c), rgb(0xe8961e), rgb(0xffca4a), rgb(0xfff4c2)],
    ],
    borders: [rgb(0x355a94), rgb(0x863d6b), rgb(0x865a22)],
    frame: rgb(0x4a5260),
    empty: Some(rgb(0x363b46)),
    key: rgb(0x6c9bd2),
};

/// The terminal's own 16 colours.
const BASIC: Palette = Palette {
    steps: [
        [Color::Blue, Color::Cyan, Color::LightCyan, Color::Reset],
        [Color::Magenta, Color::Magenta, Color::LightMagenta, Color::Reset],
        [Color::Yellow, Color::Yellow, Color::LightYellow, Color::Reset],
    ],
    borders: [Color::Blue, Color::Magenta, Color::Yellow],
    frame: Color::DarkGray,
    empty: None,
    key: Color::Cyan,
};

const PLAIN: Palette = Palette {
    steps: [[Color::Reset; 4]; 3],
    borders: [Color::Reset; 3],
    frame: Color::Reset,
    empty: None,
    key: Color::Reset,
};

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub struct Theme {
    palette: &'static Palette,
}

impl Theme {
    pub fn detect() -> Self {
        if env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
            return Self::plain();
        }
        if env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit") {
            return Self::dark();
        }
        Self { palette: &BASIC }
    }

    pub fn plain() -> Self {
        Self { palette: &PLAIN }
    }
    pub fn dark() -> Self {
        Self { palette: &DARK }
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
    // Text on a border would take the look of the border.
    pub fn title(&self) -> Style {
        Style::new().fg(Color::Reset).add_modifier(Modifier::BOLD).remove_modifier(Modifier::DIM)
    }
    pub fn dim(&self) -> Style {
        Style::new().fg(Color::Reset).add_modifier(Modifier::DIM)
    }
    pub fn key(&self) -> Style {
        self.title().fg(self.palette.key)
    }
    pub fn selected(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED)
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

    /// Lightness (CIE L*) as seen with normal vision, protanopia, deuteranopia and tritanopia (Machado, 2009).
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

    #[test]
    fn steps_can_be_told_apart_by_lightness_alone() {
        for steps in DARK.steps {
            for pair in steps.windows(2) {
                let (low, high) = (lightness(pair[0]), lightness(pair[1]));
                for (low, high) in low.into_iter().zip(high) {
                    assert!(high - low >= 9.0, "{pair:?}: {low:.0} to {high:.0}");
                }
            }
        }
    }
}
