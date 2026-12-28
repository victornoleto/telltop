//! Numbers as people read them.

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
