//! Numbers as people read them.

use crate::text::{Text, fill};

pub fn size(bytes: u64) -> String {
    let mb = bytes as f64 / (1 << 20) as f64;
    // Switch at 1000 so that the text never grows past four digits.
    if mb >= 1000.0 * 1024.0 {
        format!("{:.1} TB", mb / 1024.0 / 1024.0)
    } else if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

pub fn speed(bytes_per_second: f64) -> String {
    let mb = bytes_per_second / (1 << 20) as f64;
    if mb >= 100.0 { format!("{mb:.0} MB/s") } else { format!("{mb:.1} MB/s") }
}

/// `6h 12min`: at most two units, because nobody needs the seconds of a day.
pub fn lasted(seconds: u64) -> String {
    let two = |big: u64, unit: &str, small: u64, rest: &str| match small {
        0 => format!("{big}{unit}"),
        _ => format!("{big}{unit} {small}{rest}"),
    };
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86_400);
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{minutes}min"),
        3600..86_400 => two(hours, "h", minutes % 60, "min"),
        _ => two(days, "d", hours % 24, "h"),
    }
}

/// How long a battery lasts. Nobody can tell to the minute, so it is in steps, which also lets the number rest.
pub fn lasts(seconds: f64) -> String {
    let step = if seconds < 3600.0 { 300.0 } else { 600.0 };
    lasted(((seconds / step).round().max(1.0) * step) as u64)
}

/// `5h` or `3d`, for a text that rests while the minutes go by.
pub fn roughly(seconds: u64) -> String {
    let unit = if seconds < 86_400 { 3600 } else { 86_400 };
    lasted(seconds - seconds % unit)
}

/// `80, 443 and 8080`, or the first two and how many more there are.
pub fn listed(items: &[String], t: &Text) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [first, second, _, _, ..] => fill(t.and_more, &[&format!("{first}, {second}"), &(items.len() - 2).to_string()]),
        [most @ .., last] => fill(t.and, &[&most.join(", "), last]),
    }
}

/// For sorting as a person would: `Área` is next to `Arquivo`, and capitals do not come first.
pub fn alphabetical(text: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    };
    text.to_lowercase().chars().map(plain).collect()
}

/// Removes what a hostile process name or AI answer could use to drive the terminal or reorder the text around it.
pub fn clean(text: &str) -> String {
    let harmless = |c: &char| {
        !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(harmless).collect()
}

/// Cuts to `width` columns, with an ellipsis when something was lost.
pub fn fit(text: &str, width: usize) -> String {
    use ratatui::text::Span;
    if Span::raw(text).width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    for c in text.chars() {
        if Span::raw(format!("{out}{c}…")).width() > width {
            break;
        }
        out.push(c);
    }
    if width == 0 { out } else { out.trim_end().to_string() + "…" }
}

/// Plots 0 to `max` as filled braille, newest value on the right. Two values per column, four steps per row.
pub fn graph<'a>(
    values: impl DoubleEndedIterator<Item = &'a f64>,
    max: f64,
    width: usize,
    height: usize,
) -> Vec<String> {
    const LEFT: [u32; 5] = [0, 0x40, 0x44, 0x46, 0x47];
    const RIGHT: [u32; 5] = [0, 0x80, 0xa0, 0xb0, 0xb8];
    let mut newest: Vec<f64> = values.rev().take(width * 2).copied().collect();
    newest.resize(width * 2, 0.0);
    newest.reverse();
    let steps: Vec<usize> = newest
        .iter()
        .map(|v| {
            let filled = (v / max.max(f64::MIN_POSITIVE) * (height * 4) as f64).round() as usize;
            // Any activity at all leaves a mark.
            if *v > 0.0 { filled.clamp(1, height * 4) } else { 0 }
        })
        .collect();
    (0..height)
        .rev()
        .map(|row| {
            let dots = |step: usize| step.saturating_sub(row * 4).min(4);
            steps
                .chunks(2)
                .map(|pair| char::from_u32(0x2800 + LEFT[dots(pair[0])] + RIGHT[dots(pair[1])]).unwrap())
                .collect()
        })
        .collect()
}

/// The same graph hanging from the top, for the lower half of a mirrored pair.
pub fn hanging<'a>(
    values: impl DoubleEndedIterator<Item = &'a f64>,
    max: f64,
    width: usize,
    height: usize,
) -> Vec<String> {
    // Bits of each column of dots, from top to bottom.
    const COLUMNS: [[u32; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
    let flip = |c: char| {
        let mut dots = 0;
        for column in COLUMNS {
            for (from, to) in column.iter().zip(column.iter().rev()) {
                dots |= if c as u32 & from == 0 { 0 } else { *to };
            }
        }
        char::from_u32(0x2800 + dots).unwrap()
    };
    graph(values, max, width, height).iter().rev().map(|row| row.chars().map(flip).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_switch_unit_before_they_get_long() {
        for (mb, want) in [(0, "0 MB"), (999, "999 MB"), (1024, "1.0 GB"), (3686, "3.6 GB"), (2 << 20, "2.0 TB")] {
            assert_eq!(size(mb << 20), want);
        }
        assert_eq!(speed(1.25 * 1048576.0), "1.2 MB/s");
    }

    #[test]
    fn a_time_has_two_units_at_most() {
        for (seconds, want) in [
            (0, "0s"),
            (59, "59s"),
            (60, "1min"),
            (3599, "59min"),
            (3600, "1h"),
            (22_320, "6h 12min"),
            (86_399, "23h 59min"),
            (86_400, "1d"),
            (273_600, "3d 4h"),
        ] {
            assert_eq!(lasted(seconds), want);
        }
    }

    #[test]
    fn a_time_that_rests_has_one_unit() {
        for (seconds, want) in [(3600, "1h"), (18_600, "5h"), (86_399, "23h"), (86_400, "1d"), (273_600, "3d")] {
            assert_eq!(roughly(seconds), want);
        }
        for (minutes, want) in [
            (0.0, "5min"),
            (7.4, "5min"),
            (7.6, "10min"),
            (57.6, "1h"),
            (62.0, "1h"),
            (184.9, "3h"),
            (185.1, "3h 10min"),
            (1500.0, "1d 1h"),
        ] {
            assert_eq!(lasts(minutes * 60.0), want, "{minutes}");
        }
    }

    #[test]
    fn a_long_list_says_how_many_it_leaves_out() {
        let said = |n: usize, tag| listed(&["a", "b", "c", "d", "e"].map(String::from)[..n], Text::of(tag));
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(|n| said(n, "en")),
            ["", "a", "a and b", "a, b and c", "a, b and 2 more", "a, b and 3 more"]
        );
        assert_eq!((said(3, "pt"), said(5, "pt")), ("a, b e c".into(), "a, b e mais 3".into()));
        assert_eq!((said(3, "es"), said(5, "es")), ("a, b y c".into(), "a, b y 3 más".into()));
    }

    #[test]
    fn escape_sequences_and_direction_marks_are_removed() {
        assert_eq!(clean("ok\x1b]0;title\x07\x1b[2Jend"), "ok]0;title[2Jend");
        assert_eq!(clean("a\u{202e}b\nc"), "ab c");
        assert_eq!(clean("código ção"), "código ção");
    }

    #[test]
    fn long_text_is_cut_by_screen_width() {
        assert_eq!(fit("abcdef", 6), "abcdef");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("日本語", 4), "日…");
        assert_eq!(fit("abc", 0), "");
    }

    #[test]
    fn graph_fills_from_the_bottom_with_the_newest_on_the_right() {
        assert_eq!(graph([100.0, 100.0].iter(), 100.0, 1, 1), ["⣿"]);
        assert_eq!(graph([50.0].iter(), 100.0, 2, 1), ["⠀⢠"]);
        assert_eq!(graph([100.0, 50.0].iter(), 100.0, 1, 2), ["⡇", "⣿"]);
        assert_eq!(graph([0.1].iter(), 100.0, 1, 1), ["⢀"], "small but not zero");
        assert_eq!(graph([].iter(), 0.0, 2, 1), ["⠀⠀"]);
    }

    #[test]
    fn a_hanging_graph_is_the_same_graph_upside_down() {
        assert_eq!(hanging([50.0].iter(), 100.0, 2, 1), ["⠀⠘"]);
        assert_eq!(hanging([100.0, 50.0].iter(), 100.0, 1, 2), ["⣿", "⡇"]);
        assert_eq!(hanging([0.1].iter(), 100.0, 1, 1), ["⠈"], "small but not zero");
    }
}
