//! Charts made of characters. Their shape says it all, the colour only helps.

use ldm_ipc::types::{Connection, format};

use crate::calendar::Day;
use crate::look::{Glyphs, Ink, Line, Look, push, span};

/// Room for the labels of the vertical axis: "500 kB/s ".
const GUTTER: usize = 9;

/// From nearly empty to full.
fn blocks(look: Look) -> &'static [&'static str] {
    match look.glyphs {
        Glyphs::Unicode => &["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"],
        Glyphs::Console => &["▄", "█"],
        Glyphs::Ascii => &[".", ":", "#"],
    }
}

/// `None` for nothing at all.
fn block(filled: f64, look: Look) -> Option<&'static str> {
    let blocks = blocks(look);
    let level = (filled.min(1.0) * blocks.len() as f64).round() as usize;
    level.checked_sub(1).map(|index| blocks[index])
}

/// The next round number whose half is one, too.
fn ceiling(value: u64) -> u64 {
    let mut step = 1_u64;
    loop {
        for factor in [1, 2, 3, 4, 5, 6, 8] {
            match step.checked_mul(factor) {
                Some(round) if round >= value => return round,
                Some(_) => {}
                None => return u64::MAX,
            }
        }
        step = step.saturating_mul(10);
    }
}

fn label(text: &str) -> String {
    format!("{:>1$} ", text.replace(".0 ", " "), GUTTER - 1)
}

/// The mean of whole seconds per column, the latest last. Aligned to the clock, so that the
/// curve moves by whole columns instead of changing its shape every second.
fn columns(samples: &[u64], width: usize, now: u64) -> (Vec<Option<f64>>, u64) {
    let seconds = samples.len().div_ceil(width.max(1)).max(1) as u64;
    let mut sums = vec![(0_u64, 0_u32); width];
    for (age, &sample) in samples.iter().rev().enumerate() {
        let column = now / seconds - now.saturating_sub(age as u64) / seconds;
        if let Some(index) = width.checked_sub(1 + column as usize) {
            sums[index].0 = sums[index].0.saturating_add(sample);
            sums[index].1 += 1;
        }
    }
    let mean = |(sum, count): (u64, u32)| (count > 0).then(|| sum as f64 / f64::from(count));
    (sums.into_iter().map(mean).collect(), seconds)
}

pub struct Graph<'a> {
    /// One per second, the latest last.
    pub samples: &'a [u64],
    /// `0` for none.
    pub limit: u64,
    /// Unix seconds.
    pub now: u64,
    pub ink: Ink,
}

/// `height` lines and one with the time.
pub fn graph(graph: &Graph<'_>, width: usize, height: usize, look: Look) -> Vec<Line> {
    let plot = width.saturating_sub(GUTTER);
    let (values, seconds) = columns(graph.samples, plot, graph.now);
    let peak = graph.samples.iter().copied().max().unwrap_or(0);
    // A limit far away would flatten the curve.
    let limit = Some(graph.limit).filter(|&limit| limit > 0 && limit / 3 <= peak);
    let top = ceiling(peak.max(limit.unwrap_or(0)).max(1000));
    let limit_row = limit.map(|limit| (limit as f64 / top as f64 * height as f64).ceil() as usize - 1);
    let grid = look.pick("▔", "─", "-");
    let line = look.pick("─", "─", "=");

    let mut lines = Vec::with_capacity(height + 1);
    for row in (0..height).rev() {
        let is_middle = height >= 4 && height.is_multiple_of(2) && row + 1 == height / 2;
        let text = match row {
            row if row + 1 == height => label(&format::speed(top)),
            _ if is_middle => label(&format::speed(top / 2)),
            _ => " ".repeat(GUTTER),
        };
        let mut cells = vec![span(text, Ink::Faint)];
        for (column, value) in values.iter().enumerate() {
            let value = value.unwrap_or(0.0);
            let filled = value / top as f64 * height as f64 - row as f64;
            // However slow, it is more than nothing.
            let filled = if row == 0 && value > 0.0 { filled.max(0.125) } else { filled };
            match block(filled.max(0.0), look) {
                Some(block) => push(&mut cells, block, graph.ink),
                None if limit_row == Some(row) => push(&mut cells, line, Ink::Warn),
                None if (row + 1 == height || is_middle) && column % 2 == 0 => {
                    push(&mut cells, grid, Ink::Faint);
                }
                None => push(&mut cells, " ", Ink::Plain),
            }
        }
        lines.push(cells);
    }
    let start = format!("{} ago", format::duration(plot as u64 * seconds));
    let gap = plot.saturating_sub(start.len() + 3);
    lines.push(vec![span(format!("{}{start}{}now", " ".repeat(GUTTER), " ".repeat(gap)), Ink::Faint)]);
    lines
}

/// One line with the last minute.
pub fn sparkline(samples: &[u64], width: usize, now: u64, look: Look) -> String {
    let recent = &samples[samples.len().saturating_sub(60)..];
    let (values, _) = columns(recent, width, now);
    let peak = values.iter().flatten().copied().fold(0.0, f64::max);
    let lowest = 1.0 / blocks(look).len() as f64;
    let glyph = |value: &Option<f64>| match value {
        Some(value) if peak > 0.0 => block((value / peak).max(lowest), look).unwrap_or(" "),
        Some(_) => blocks(look)[0],
        None => " ",
    };
    values.iter().map(glyph).collect()
}

pub fn progress(fraction: Option<f64>, width: usize, ink: Ink, look: Look) -> Line {
    let (full, half, empty) = match look.glyphs {
        Glyphs::Unicode => ("━", Some("╸"), "─"),
        Glyphs::Console => ("█", Some("▌"), "░"),
        Glyphs::Ascii => ("#", None, "."),
    };
    let halves = (fraction.unwrap_or(0.0).clamp(0.0, 1.0) * width as f64 * 2.0).floor() as usize;
    let mut line = Line::new();
    push(&mut line, &full.repeat(halves / 2), ink);
    let mut used = halves / 2;
    if let Some(half) = half.filter(|_| halves % 2 == 1) {
        push(&mut line, half, ink);
        used += 1;
    }
    push(&mut line, &empty.repeat(width - used), Ink::Faint);
    line
}

/// The file from its start to its end, line by line. An arrow marks where a connection is.
pub fn map(
    cells: &[u8],
    connections: &[Connection],
    total: u64,
    width: usize,
    rows: usize,
    look: Look,
) -> Vec<Line> {
    let count = width * rows;
    if cells.is_empty() || count == 0 {
        return Vec::new();
    }
    let glyphs = match look.glyphs {
        Glyphs::Ascii => [".", "-", "+", "#"],
        _ => ["░", "▒", "▓", "█"],
    };
    let mut marked = vec![false; count];
    for connection in connections.iter().filter(|connection| connection.position < connection.end) {
        let index = connection.position as f64 / total.max(1) as f64 * count as f64;
        marked[(index as usize).min(count - 1)] = true;
    }
    let cell = |index: usize| {
        let from = index * cells.len() / count;
        let to = ((index + 1) * cells.len()).div_ceil(count).max(from + 1);
        let sum: u32 = cells[from..to].iter().map(|&percent| u32::from(percent)).sum();
        match sum / (to - from) as u32 {
            _ if marked[index] => (look.pick("►", "►", ">"), Ink::Strong),
            0 if sum == 0 => (glyphs[0], Ink::Faint),
            0..50 => (glyphs[1], Ink::Accent),
            50..100 => (glyphs[2], Ink::Accent),
            _ => (glyphs[3], Ink::Accent),
        }
    };
    (0..rows)
        .map(|row| {
            let mut line = Line::new();
            for column in 0..width {
                let (glyph, ink) = cell(row * width + column);
                push(&mut line, glyph, ink);
            }
            line
        })
        .collect()
}

/// How many days have room for a bar and a gap.
pub fn days_that_fit(width: usize) -> usize {
    let plot = width.saturating_sub(GUTTER);
    [31, 14].into_iter().find(|days| plot / days >= 2).unwrap_or(7)
}

/// `height` lines with a bar for each day and one with the dates.
pub fn days(days: &[Day], width: usize, height: usize, look: Look) -> Vec<Line> {
    let plot = width.saturating_sub(GUTTER);
    let step = (plot / days.len().max(1)).clamp(1, 9);
    let bar = step.saturating_sub(1).max(1);
    let top = ceiling(days.iter().map(|day| day.downloaded).max().unwrap_or(0).max(1_000_000));
    let grid = look.pick("▔", "─", "-");
    let used = step * days.len();

    let mut lines = Vec::with_capacity(height + 1);
    for row in (0..height).rev() {
        let is_middle = height >= 4 && height.is_multiple_of(2) && row + 1 == height / 2;
        let is_grid = row + 1 == height || is_middle;
        let text = match row {
            _ if is_middle => label(&format::size(top / 2)),
            row if row + 1 == height => label(&format::size(top)),
            _ => " ".repeat(GUTTER),
        };
        let mut line = vec![span(text, Ink::Faint)];
        for (index, day) in days.iter().enumerate() {
            let filled = day.downloaded as f64 / top as f64 * height as f64 - row as f64;
            let filled = if row == 0 && day.downloaded > 0 { filled.max(0.125) } else { filled };
            let dashes = |from: usize, to: usize| -> String {
                (from..to).map(|column| if is_grid && column % 2 == 0 { grid } else { " " }).collect()
            };
            let start = index * step;
            match block(filled.max(0.0), look) {
                Some(block) => push(&mut line, &block.repeat(bar), Ink::Accent),
                None => push(&mut line, &dashes(start, start + bar), Ink::Faint),
            }
            push(&mut line, &dashes(start + bar, start + step), Ink::Faint);
        }
        lines.push(line);
    }

    let names = step >= 4;
    let every = if names { 1 } else { 3_usize.div_ceil(step) };
    let mut dates = String::new();
    for (index, day) in days.iter().enumerate() {
        // Counted from today, so that today always has a label.
        if (days.len() - 1 - index).is_multiple_of(every) {
            let start = index * step;
            dates.push_str(&" ".repeat(start.saturating_sub(dates.len())));
            match names {
                true => dates.push_str(day.weekday()),
                false => dates.push_str(&format!("{:>1$}", day.day(), bar.min(2))),
            }
        }
    }
    dates.push_str(&" ".repeat(used.saturating_sub(dates.len())));
    lines.push(vec![span(format!("{}{dates}", " ".repeat(GUTTER)), Ink::Faint)]);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::tests::{ASCII, UNICODE};

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|line| line.iter().map(|span| span.text.as_str()).collect()).collect()
    }

    #[test]
    fn axes_end_at_round_numbers() {
        for (value, round) in
            [(0, 1), (3, 3), (7, 8), (9, 10), (1000, 1000), (1001, 2000), (22_500_000, 30_000_000)]
        {
            assert_eq!(ceiling(value), round);
        }
        assert_eq!(ceiling(u64::MAX), u64::MAX);
    }

    #[test]
    fn a_graph_has_a_scale_and_ends_now() {
        let samples: Vec<u64> = (1..=8).map(|n| n * 1_000_000).collect();
        let shape = Graph { samples: &samples, limit: 0, now: 100, ink: Ink::Accent };
        assert_eq!(
            text(&graph(&shape, 30, 4, UNICODE)),
            [
                "  8 MB/s ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔▄█",
                "                          ▄███",
                "  4 MB/s ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔▄█████",
                "                      ▄███████",
                "         21 s ago          now",
            ]
        );
    }

    #[test]
    fn a_long_history_moves_by_whole_columns() {
        let samples: Vec<u64> = (0..300).map(|n| if n % 7 < 3 { 5_000_000 } else { 1_000_000 }).collect();
        let (before, seconds) = columns(&samples, 60, 1000);
        assert_eq!(seconds, 5);
        let mut later = samples[5..].to_vec();
        later.extend([0; 5]);
        let (after, _) = columns(&later, 60, 1005);
        // The last column of the first one was not complete yet.
        assert_eq!(before[1..59], after[..58]);
    }

    #[test]
    fn a_limit_is_a_line_unless_it_is_far_away() {
        let samples = [1_000_000; 5];
        let shape = |limit| Graph { samples: &samples, limit, now: 9, ink: Ink::Accent };
        let has_line =
            |limit| graph(&shape(limit), 40, 4, UNICODE).iter().flatten().any(|span| span.ink == Ink::Warn);
        assert!(has_line(1_500_000));
        assert!(!has_line(0));
        assert!(!has_line(100_000_000));
    }

    #[test]
    fn progress_has_half_steps() {
        let bar = |fraction, look| text(&[progress(fraction, 10, Ink::Accent, look)]).remove(0);
        assert_eq!(bar(Some(0.0), UNICODE), "──────────");
        assert_eq!(bar(Some(0.45), UNICODE), "━━━━╸─────");
        assert_eq!(bar(Some(1.0), UNICODE), "━━━━━━━━━━");
        assert_eq!(bar(Some(0.45), ASCII), "####......");
        assert_eq!(bar(None, ASCII), "..........");
    }

    #[test]
    fn a_map_shows_what_is_there_and_who_is_working() {
        let mut cells = vec![0; 256];
        cells[..64].fill(100);
        cells[64..80].fill(40);
        let connection = Connection { position: 700, end: 1000, ..Connection::default() };
        let idle = Connection { position: 500, end: 500, ..Connection::default() };
        let map = text(&map(&cells, &[connection, idle], 1000, 16, 2, UNICODE));
        assert_eq!(map, ["████████▒▒░░░░░░", "░░░░░░►░░░░░░░░░"]);
        assert!(super::map(&[], &[], 0, 16, 2, UNICODE).is_empty());
    }

    #[test]
    fn a_map_is_never_full_before_the_end() {
        let mut cells = vec![100; 256];
        cells[7] = 0;
        let map = text(&map(&cells, &[], 1000, 64, 1, UNICODE));
        assert!(map[0].starts_with("█▓██"), "{map:?}");
    }

    #[test]
    fn days_have_bars_and_dates() {
        let week: Vec<Day> = (0..7)
            .map(|index| Day {
                number: 20_804 + index,
                downloaded: index as u64 * 1_000_000_000,
                ..Day::default()
            })
            .collect();
        assert_eq!(
            text(&days(&week, 38, 2, ASCII)),
            [
                "    6 GB - - - - - - - - ... ::: ### ",
                "             ... ::: ### ### ### ### ",
                "         Thu Fri Sat Sun Mon Tue Wed ",
            ]
        );
        assert_eq!((days_that_fit(60), days_that_fit(80), days_that_fit(30)), (14, 31, 7));
    }

    #[test]
    fn a_sparkline_shows_the_last_minute() {
        let mut samples = vec![9_000_000; 240];
        samples.extend((0..60).map(|n| n * 1000));
        assert_eq!(sparkline(&samples, 6, 59, UNICODE), "▁▂▄▅▇█");
        assert_eq!(sparkline(&[], 4, 59, UNICODE), "    ");
        assert_eq!(sparkline(&[0, 0], 4, 59, UNICODE), "  ▁▁");
    }
}
