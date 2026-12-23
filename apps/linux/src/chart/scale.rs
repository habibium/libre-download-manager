//! Axes that start at zero and end at a round number.

use ldm_ipc::types::format;

/// Top of an axis without any data.
const EMPTY_TOP: u64 = 1_000_000;
const SMALLEST_TOP: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    pub top: u64,
    step: u64,
}

impl Scale {
    /// The lowest axis with two or three equal steps that has room for `highest`.
    pub fn up_to(highest: u64) -> Self {
        if highest == 0 {
            return Self { top: EMPTY_TOP, step: EMPTY_TOP / 2 };
        }
        let highest = highest.max(SMALLEST_TOP);
        let mut unit = 1;
        loop {
            let steps = [10, 20, 25, 50].map(|tenths| u64::saturating_mul(unit, tenths));
            let axes = steps.into_iter().filter_map(|step| {
                let count = highest.div_ceil(step).max(2);
                (count <= 3).then(|| Self { top: step.saturating_mul(count), step })
            });
            if let Some(axis) = axes.min_by_key(|axis| axis.top) {
                return axis;
            }
            unit = unit.saturating_mul(10);
        }
    }

    /// Without the baseline, lowest first.
    pub fn lines(self) -> impl Iterator<Item = u64> {
        (1..=self.top / self.step).map(move |n| n * self.step)
    }

    pub fn fraction(self, value: u64) -> f32 {
        (value as f64 / self.top as f64).min(1.0) as f32
    }
}

/// "2 MB", because nothing on an axis needs "2.0 MB".
pub fn axis_size(value: u64) -> String {
    format::size(value).replace(".0 ", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(highest: u64) -> u64 {
        Scale::up_to(highest).top
    }

    #[test]
    fn the_top_is_round_and_close() {
        assert_eq!(top(1_600_000), 2_000_000);
        assert_eq!(top(2_000_000), 2_000_000);
        assert_eq!(top(2_000_001), 3_000_000);
        assert_eq!(top(3_200_000), 4_000_000);
        assert_eq!(top(4_500_000), 5_000_000);
        assert_eq!(top(7_000_000), 7_500_000);
        assert_eq!(top(9_100_000), 10_000_000);
    }

    #[test]
    fn extremes_have_an_axis_as_well() {
        assert_eq!(top(0), EMPTY_TOP);
        assert_eq!(top(1), SMALLEST_TOP);
        assert_eq!(top(5_000_000_000_000), 5_000_000_000_000);
        assert!(top(u64::MAX) >= u64::MAX / 2);
    }

    #[test]
    fn there_are_two_or_three_lines_and_the_last_is_the_top() {
        for highest in (1..60).map(|n| n * 137_731).chain([0, 1, 999, 1_000_000_007]) {
            let scale = Scale::up_to(highest);
            let lines: Vec<u64> = scale.lines().collect();
            assert!((2..=3).contains(&lines.len()), "{highest}: {lines:?}");
            assert_eq!(lines.last(), Some(&scale.top));
            assert!(scale.top >= highest);
        }
    }

    #[test]
    fn labels_drop_needless_decimals() {
        assert_eq!(axis_size(2_000_000), "2 MB");
        assert_eq!(axis_size(7_500_000), "7.5 MB");
        assert_eq!(axis_size(500), "500 B");
    }
}
