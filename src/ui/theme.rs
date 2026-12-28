//! Colours repeat what words and bar lengths already say. See DESIGN.md.

use crate::group::Weight;
use ratatui::style::{Color, Modifier, Style};
use std::env;

pub struct Theme {
    accent: Color,
    medium: Color,
    high: Color,
}

impl Theme {
    pub fn detect() -> Self {
        if env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
            return Self::plain();
        }
        if env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit") {
            return Self {
                accent: Color::Rgb(0x6c, 0x9b, 0xd2),
                medium: Color::Rgb(0xd9, 0xa4, 0x41),
                high: Color::Rgb(0xf2, 0xc9, 0x4c),
            };
        }
        Self { accent: Color::Cyan, medium: Color::Yellow, high: Color::Yellow }
    }

    pub fn plain() -> Self {
        Self { accent: Color::Reset, medium: Color::Reset, high: Color::Reset }
    }

    pub fn accent(&self) -> Style {
        Style::new().fg(self.accent)
    }
    // Titles and keys are drawn over a dim border, and would stay dim.
    pub fn title(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD).remove_modifier(Modifier::DIM)
    }
    pub fn dim(&self) -> Style {
        Style::new().add_modifier(Modifier::DIM)
    }
    pub fn key(&self) -> Style {
        self.title().fg(self.accent)
    }
    pub fn selected(&self) -> Style {
        Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED)
    }
    pub fn weight(&self, weight: Weight) -> Style {
        match weight {
            Weight::Low => Style::new().fg(self.accent),
            Weight::Medium => Style::new().fg(self.medium),
            Weight::High => Style::new().fg(self.high).add_modifier(Modifier::BOLD),
        }
    }
    /// For a meter that is `percent` full.
    pub fn level(&self, percent: f64) -> Style {
        self.weight(if percent >= 85.0 {
            Weight::High
        } else if percent >= 60.0 {
            Weight::Medium
        } else {
            Weight::Low
        })
    }
}
