//! One bar for each day.

use std::any::Any;

use ldm_ipc::types::format;

use super::scale::{Scale, axis_size};
use super::{Area, Canvas, Figure, Metrics, Readout, ReadoutRow};

const PLOT_HEIGHT: f32 = 140.0;
const LABEL_GAP: f32 = 8.0;
const WIDEST_BAR: f32 = 24.0;
const NARROWEST_GAP: f32 = 2.0;
const DAYS_PER_LABEL: usize = 7;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    /// "Mon 21 December"
    pub name: String,
    /// "21 Dec"
    pub short_name: String,
    pub downloaded: u64,
    pub uploaded: u64,
    pub files: u32,
}

/// The oldest day first, today last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DaysFigure {
    pub days: Vec<Day>,
}

fn total(days: &[Day]) -> u64 {
    days.iter().map(|day| day.downloaded).sum()
}

impl DaysFigure {
    /// Bars get narrower before they touch.
    fn bar(&self, day: usize, plot: Area) -> Area {
        let slot = plot.width / self.days.len().max(1) as f32;
        let width = (slot - NARROWEST_GAP).min(slot * 0.7).clamp(1.0, WIDEST_BAR);
        Area { x: plot.x + slot * day as f32 + (slot - width) / 2.0, y: plot.y, width, height: plot.height }
    }

    fn filled(&self, day: usize, scale: Scale, plot: Area) -> Option<Area> {
        let downloaded = self.days[day].downloaded;
        if downloaded == 0 {
            return None;
        }
        // Little is not nothing.
        let height = (scale.fraction(downloaded) * plot.height).max(2.0);
        Some(Area { y: plot.bottom() - height, height, ..self.bar(day, plot) })
    }

    /// Counted from today, so that today always has one.
    fn labelled_days(&self, widest: f32, plot: Area) -> impl Iterator<Item = usize> {
        let slot = plot.width / self.days.len().max(1) as f32;
        let apart = [1, 2, DAYS_PER_LABEL, 2 * DAYS_PER_LABEL]
            .into_iter()
            .find(|&days| slot * days as f32 >= widest + LABEL_GAP)
            .unwrap_or(usize::MAX);
        let last = self.days.len().saturating_sub(1);
        (0..self.days.len()).rev().filter(move |day| (last - day).is_multiple_of(apart))
    }
}

impl Figure for DaysFigure {
    fn height(&self, metrics: Metrics, _width: f32) -> f32 {
        metrics.line_height * 1.5 + PLOT_HEIGHT + LABEL_GAP / 2.0
    }

    fn draw(&self, canvas: &Canvas, marked: Option<usize>) -> Area {
        let palette = &canvas.palette;
        let highest = self.days.iter().map(|day| day.downloaded).max().unwrap_or(0);
        let scale = Scale::up_to(highest);
        let labels: Vec<_> = scale.lines().map(|value| (value, canvas.text(&axis_size(value)))).collect();
        let widest = labels.iter().map(|(_, text)| text.width).fold(0.0, f32::max);
        let line_height = labels[0].1.height;
        let plot = Area {
            x: 0.0,
            y: line_height / 2.0,
            width: (canvas.width - widest - LABEL_GAP).max(1.0),
            height: canvas.height - line_height * 1.5 - LABEL_GAP / 2.0,
        };
        for (value, text) in &labels {
            let y = plot.bottom() - scale.fraction(*value) * plot.height;
            canvas.horizontal_line(y, plot, &palette.grid());
            canvas.put(text, plot.right() + LABEL_GAP, y - line_height / 2.0, &palette.dim_text());
        }

        let bars = |days: std::ops::Range<usize>| {
            days.filter(|day| marked != Some(*day)).filter_map(|day| self.filled(day, scale, plot))
        };
        let quiet = if marked.is_some() { 0.45 } else { 1.0 };
        if let Some(path) = canvas.blocks(bars(0..self.days.len()), 4.0, true) {
            canvas.fill(&path, &palette.received.with_alpha(quiet));
        }
        let lifted = marked.and_then(|day| self.filled(day, scale, plot));
        if let Some(path) = canvas.blocks(lifted, 4.0, true) {
            canvas.fill(&path, &palette.received);
        }
        canvas.horizontal_line(plot.bottom(), plot, &palette.dim_text());

        let name = |day: usize| match day + 1 == self.days.len() {
            true => "Today",
            false => self.days[day].short_name.as_str(),
        };
        let names: Vec<_> = (0..self.days.len()).map(|day| canvas.text(name(day))).collect();
        let widest = names.iter().map(|text| text.width).fold(0.0, f32::max);
        for day in self.labelled_days(widest, plot) {
            let bar = self.bar(day, plot);
            let text = &names[day];
            let x = (bar.x + (bar.width - text.width) / 2.0).min(canvas.width - text.width).max(0.0);
            canvas.put(text, x, plot.bottom() + LABEL_GAP / 2.0, &palette.dim_text());
        }
        if let Some(day) = marked {
            let bar = self.bar(day, plot);
            canvas.bubble(&self.readout(day), bar.x + bar.width / 2.0, plot);
        }
        plot
    }

    fn points(&self) -> usize {
        self.days.len()
    }

    fn point_at(&self, plot: Area, x: f32, _y: f32) -> Option<usize> {
        let is_inside = plot.width > 0.0 && x >= plot.x && x < plot.right();
        is_inside.then_some(((x - plot.x) / plot.width * self.days.len() as f32) as usize)
    }

    fn row_length(&self, _plot: Area) -> usize {
        DAYS_PER_LABEL
    }

    fn readout(&self, day: usize) -> Readout {
        let Day { name, downloaded, uploaded, files, .. } = &self.days[day];
        let row = |value: String, label: &str| ReadoutRow { value, label: label.into(), color: None };
        let mut rows = vec![row(format::size(*downloaded), "downloaded")];
        if *uploaded > 0 {
            rows.push(row(format::size(*uploaded), "sent"));
        }
        if *files > 0 {
            rows.push(row(files.to_string(), if *files == 1 { "file" } else { "files" }));
        }
        Readout { title: name.clone(), rows }
    }

    fn description(&self) -> String {
        let today = self.days.last().map_or(0, |day| day.downloaded);
        let mut text = format!(
            "Downloaded each day: {} today, {} in {} days",
            format::size(today),
            format::size(total(&self.days)),
            self.days.len()
        );
        if let Some(day) = self.days.iter().max_by_key(|day| day.downloaded).filter(|day| day.downloaded > 0)
        {
            text.push_str(&format!(", most on {} with {}", day.name, format::size(day.downloaded)));
        }
        text
    }

    fn is_same(&self, other: &dyn Any) -> bool {
        other.downcast_ref() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLOT: Area = Area { x: 0.0, y: 10.0, width: 620.0, height: 100.0 };

    fn figure(downloaded: impl IntoIterator<Item = u64>) -> DaysFigure {
        let day = |(index, downloaded)| Day { name: format!("Day {index}"), downloaded, ..Day::default() };
        DaysFigure { days: downloaded.into_iter().enumerate().map(day).collect() }
    }

    #[test]
    fn bars_stand_on_the_baseline_and_never_touch() {
        for days in [1, 7, 31] {
            for width in [250.0, 620.0, 3000.0] {
                let figure = figure((0..days).map(|day| day * 1000));
                let plot = Area { width, ..PLOT };
                let bars: Vec<Area> = (0..figure.days.len()).map(|day| figure.bar(day, plot)).collect();
                assert!(bars.iter().all(|bar| (1.0..=WIDEST_BAR).contains(&bar.width)));
                assert!(bars.windows(2).all(|two| two[1].x - two[0].right() >= NARROWEST_GAP));
                assert!(bars.last().unwrap().right() <= plot.right());
            }
        }
    }

    #[test]
    fn little_is_visible_and_nothing_is_not() {
        let figure = figure([0, 1, 1_000_000]);
        let scale = Scale::up_to(1_000_000);
        assert_eq!(figure.filled(0, scale, PLOT), None);
        assert_eq!(figure.filled(1, scale, PLOT).unwrap().height, 2.0);
        assert_eq!(figure.filled(2, scale, PLOT).unwrap().height, 100.0);
        assert_eq!(figure.filled(1, scale, PLOT).unwrap().bottom(), PLOT.bottom());
    }

    #[test]
    fn labels_count_back_from_today() {
        let month = figure([1; 31]);
        assert_eq!(month.labelled_days(50.0, PLOT).collect::<Vec<_>>(), [30, 23, 16, 9, 2]);
        let narrow = Area { width: 250.0, ..PLOT };
        assert_eq!(month.labelled_days(50.0, narrow).collect::<Vec<_>>(), [30, 16, 2]);
        assert_eq!(month.labelled_days(400.0, narrow).collect::<Vec<_>>(), [30]);
        assert_eq!(figure([1; 7]).labelled_days(50.0, PLOT).count(), 7);
    }

    #[test]
    fn the_whole_slot_of_a_day_is_its_target() {
        let month = figure([1; 31]);
        assert_eq!(month.point_at(PLOT, 0.0, 0.0), Some(0));
        assert_eq!(month.point_at(PLOT, 20.5, 0.0), Some(1));
        assert_eq!(month.point_at(PLOT, 619.9, 0.0), Some(30));
        assert_eq!(month.point_at(PLOT, 620.0, 0.0), None);
    }

    #[test]
    fn the_description_names_today_and_the_busiest_day() {
        assert_eq!(
            figure([1_000, 5_000, 2_000]).description(),
            "Downloaded each day: 2.0 kB today, 8.0 kB in 3 days, most on Day 1 with 5.0 kB"
        );
        assert_eq!(figure([0, 0]).description(), "Downloaded each day: 0 B today, 0 B in 2 days");
    }
}
