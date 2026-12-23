//! Speed over the last seconds.

use std::any::Any;

use ldm_ipc::types::format;

use super::scale::{Scale, axis_size};
use super::{Area, Canvas, Figure, Metrics, Readout, ReadoutRow};

const PLOT_HEIGHT: f32 = 120.0;
const COMPACT_HEIGHT: f32 = 36.0;
/// Between the plot and its labels.
const LABEL_GAP: f32 = 8.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpeedFigure {
    /// One sample per second, the latest last.
    pub received: Vec<u64>,
    pub sent: Vec<u64>,
    /// Bytes per second; `0` means unlimited.
    pub limit: u64,
    pub average: Option<u64>,
    /// The last sample is of this moment, not of the time when the download stopped.
    pub is_live: bool,
    /// Without labels and exact values, for a line of text next to it.
    pub is_compact: bool,
}

impl SpeedFigure {
    pub const COMPACT_SECONDS: usize = 60;

    /// Young downloads have a graph that is as long as their life, rounded up.
    fn seconds(&self) -> usize {
        let longest = self.received.len().max(self.sent.len());
        [60, 120, 300].into_iter().find(|&seconds| longest <= seconds || self.is_compact).unwrap_or(300)
    }

    fn is_sending(&self) -> bool {
        self.sent.iter().any(|&speed| speed > 0)
    }

    /// The second at `point` of the graph, if the download was already there.
    fn sample(&self, samples: &[u64], point: usize) -> Option<u64> {
        let missing = self.seconds().saturating_sub(point);
        samples.len().checked_sub(missing).and_then(|index| samples.get(index)).copied()
    }

    fn points_of(&self, samples: &[u64], scale: Scale, plot: Area) -> Vec<(f32, f32)> {
        let seconds = self.seconds();
        (0..seconds)
            .filter_map(|point| {
                let speed = self.sample(samples, point)?;
                Some((x_of(point, seconds, plot), plot.bottom() - scale.fraction(speed) * plot.height))
            })
            .collect()
    }

    fn scale(&self) -> Scale {
        let visible = |samples: &[u64]| {
            (0..self.seconds()).filter_map(|point| self.sample(samples, point)).max().unwrap_or(0)
        };
        let highest = visible(&self.received).max(visible(&self.sent));
        // A limit far above the line would press it to the ground.
        let limit = if highest == 0 || self.limit <= highest.saturating_mul(2) { self.limit } else { 0 };
        Scale::up_to(highest.max(limit))
    }
}

fn x_of(point: usize, seconds: usize, plot: Area) -> f32 {
    plot.x + point as f32 / (seconds - 1) as f32 * plot.width
}

fn ago(seconds: usize) -> String {
    format!("{} ago", format::duration(seconds as u64))
}

impl Figure for SpeedFigure {
    fn height(&self, metrics: Metrics, _width: f32) -> f32 {
        if self.is_compact {
            COMPACT_HEIGHT
        } else {
            // Half a line for the label at the top, one for those of the time.
            metrics.line_height * 1.5 + PLOT_HEIGHT + LABEL_GAP / 2.0
        }
    }

    fn draw(&self, canvas: &Canvas, marked: Option<usize>) -> Area {
        let palette = &canvas.palette;
        let scale = self.scale();
        let seconds = self.seconds();
        let mut plot = Area { x: 0.0, y: 2.0, width: canvas.width, height: canvas.height - 3.0 };
        if !self.is_compact {
            let labels: Vec<_> = std::iter::once(0)
                .chain(scale.lines())
                .map(|value| (value, canvas.text(&format!("{}/s", axis_size(value)))))
                .collect();
            let widest = labels.iter().map(|(_, text)| text.width).fold(0.0, f32::max);
            let line_height = labels[0].1.height;
            plot = Area {
                x: 0.0,
                y: line_height / 2.0,
                width: (canvas.width - widest - LABEL_GAP).max(1.0),
                height: canvas.height - line_height * 1.5 - LABEL_GAP / 2.0,
            };
            for (value, text) in &labels {
                let y = plot.bottom() - scale.fraction(*value) * plot.height;
                canvas.horizontal_line(y, plot, &palette.grid());
                if *value > 0 {
                    canvas.put(text, plot.right() + LABEL_GAP, y - line_height / 2.0, &palette.dim_text());
                }
            }
            let start = canvas.text(&if self.is_live {
                ago(seconds)
            } else {
                format!("{} before the end", format::duration(seconds as u64))
            });
            let end = canvas.text(if self.is_live { "now" } else { "end" });
            let y = plot.bottom() + LABEL_GAP / 2.0;
            canvas.put(&start, plot.x, y, &palette.dim_text());
            canvas.put(&end, plot.right() - end.width, y, &palette.dim_text());
        }

        let received = self.points_of(&self.received, scale, plot);
        let sent = if self.is_sending() { self.points_of(&self.sent, scale, plot) } else { Vec::new() };
        let width = if self.is_compact { 1.5 } else { 2.0 };
        canvas.fill(&canvas.below(&received, plot.bottom()), &palette.wash());
        if !self.is_compact && (1..=scale.top).contains(&self.limit) {
            let y = plot.bottom() - scale.fraction(self.limit) * plot.height;
            canvas.dashed_line(y, plot, &palette.dim_text());
            let label = canvas.text(&format!("Limit {}/s", axis_size(self.limit)));
            let above = y - label.height - 1.0;
            let y = if above >= 0.0 { above } else { y + 2.0 };
            canvas.put(&label, plot.x, y, &palette.dim_text());
        }
        for (points, color) in [(&sent, &palette.sent), (&received, &palette.received)] {
            if points.len() > 1 {
                canvas.stroke(&canvas.line(points), width, color);
            }
        }
        if let Some(point) = marked.filter(|_| !self.is_compact) {
            let x = x_of(point, seconds, plot);
            canvas.vertical_line(x, plot, &palette.dim_text());
            for (samples, color) in [(&self.sent, &palette.sent), (&self.received, &palette.received)] {
                if let Some(speed) = self.sample(samples, point).filter(|_| !samples.is_empty()) {
                    canvas.dot((x, plot.bottom() - scale.fraction(speed) * plot.height), color);
                }
            }
            let mut readout = self.readout(point);
            if self.is_sending() {
                for (row, color) in readout.rows.iter_mut().zip([palette.received, palette.sent]) {
                    row.color = Some(color);
                }
            }
            canvas.bubble(&readout, x, plot);
        }
        plot
    }

    fn points(&self) -> usize {
        if self.is_compact { 0 } else { self.seconds() }
    }

    fn point_at(&self, plot: Area, x: f32, _y: f32) -> Option<usize> {
        let last = self.seconds() - 1;
        let is_inside = plot.width > 0.0 && x >= plot.x && x <= plot.right() + LABEL_GAP;
        is_inside.then(|| (((x - plot.x) / plot.width * last as f32).round() as usize).min(last))
    }

    fn readout(&self, point: usize) -> Readout {
        let seconds = self.seconds() - 1 - point;
        let title = match (self.is_live, seconds) {
            (true, 0) => "Now".into(),
            (true, _) => ago(seconds),
            (false, 0) => "At the end".into(),
            (false, _) => format!("{} before the end", format::duration(seconds as u64)),
        };
        let row = |samples: &[u64], label: &str| ReadoutRow {
            value: self.sample(samples, point).map_or("Not running".into(), format::speed),
            label: label.into(),
            color: None,
        };
        let rows = if self.is_sending() {
            vec![row(&self.received, "received"), row(&self.sent, "sent")]
        } else {
            vec![row(&self.received, "")]
        };
        Readout { title, rows }
    }

    fn description(&self) -> String {
        let now = format::speed(self.received.last().copied().unwrap_or(0));
        let mut parts = vec![if self.is_live { now } else { format!("{now} at the end") }];
        if let Some(average) = self.average {
            parts.push(format!("{} on average", format::speed(average)));
        }
        if self.is_sending() {
            parts.push(format!("{} sent", format::speed(self.sent.last().copied().unwrap_or(0))));
        }
        if self.limit > 0 {
            parts.push(format!("limited to {}", format::speed(self.limit)));
        }
        format!("Speed: {}", parts.join(", "))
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

    const PLOT: Area = Area { x: 0.0, y: 0.0, width: 590.0, height: 100.0 };

    fn figure(received: Vec<u64>) -> SpeedFigure {
        SpeedFigure { received, is_live: true, ..SpeedFigure::default() }
    }

    #[test]
    fn the_latest_sample_is_at_the_end_and_nothing_is_invented_before_the_first() {
        let figure = figure(vec![1_000_000, 2_000_000]);
        let points = figure.points_of(&figure.received, figure.scale(), PLOT);
        assert_eq!(points, [(580.0, 50.0), (590.0, 0.0)]);
    }

    #[test]
    fn the_graph_grows_with_the_download() {
        assert_eq!(figure(vec![1; 60]).seconds(), 60);
        assert_eq!(figure(vec![1; 61]).seconds(), 120);
        assert_eq!(figure(vec![1; 121]).seconds(), 300);
        assert_eq!(figure(vec![1; 9000]).seconds(), 300);
        assert_eq!(SpeedFigure { is_compact: true, ..figure(vec![1; 300]) }.seconds(), 60);
    }

    #[test]
    fn only_what_is_visible_counts_for_the_axis() {
        let mut samples = vec![90_000_000];
        samples.extend([1_000_000; 100]);
        let compact = SpeedFigure { is_compact: true, ..figure(samples.clone()) };
        assert_eq!(compact.scale().top, 1_000_000);
        assert_eq!(figure(samples).scale().top, 100_000_000);
    }

    #[test]
    fn a_limit_belongs_to_the_axis_unless_it_is_far_away() {
        let limited = |limit| SpeedFigure { limit, ..figure(vec![2_000_000]) }.scale().top;
        assert_eq!(limited(3_000_000), 3_000_000);
        assert_eq!(limited(50_000_000), 2_000_000);
        assert_eq!(SpeedFigure { limit: 400_000, ..figure(vec![0]) }.scale().top, 400_000);
    }

    #[test]
    fn the_pointer_finds_the_nearest_second() {
        let figure = figure(vec![5; 60]);
        assert_eq!(figure.point_at(PLOT, 0.0, 0.0), Some(0));
        assert_eq!(figure.point_at(PLOT, 14.0, 0.0), Some(1));
        assert_eq!(figure.point_at(PLOT, 590.0, 0.0), Some(59));
        assert_eq!(figure.point_at(PLOT, 700.0, 0.0), None);
        assert_eq!(figure.readout(59).title, "Now");
        assert_eq!(figure.readout(49).title, "10 s ago");
        assert_eq!(figure.readout(49).rows[0].value, "5 B/s");
    }

    #[test]
    fn both_directions_have_a_readout_once_something_is_sent() {
        let quiet = SpeedFigure { sent: vec![0; 3], ..figure(vec![1; 3]) };
        assert_eq!(quiet.readout(59).rows.len(), 1);
        let busy = SpeedFigure { sent: vec![0, 7, 0], ..figure(vec![1; 3]) };
        assert_eq!(busy.readout(58).spoken(), "1 s ago, 1 B/s received, 7 B/s sent");
        assert_eq!(busy.readout(0).rows[0].value, "Not running");
    }

    #[test]
    fn the_description_has_the_essence() {
        let figure = SpeedFigure { average: Some(2_900_000), limit: 4_000_000, ..figure(vec![3_200_000]) };
        assert_eq!(figure.description(), "Speed: 3.2 MB/s, 2.9 MB/s on average, limited to 4.0 MB/s");
    }
}
