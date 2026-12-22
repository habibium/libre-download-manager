//! The pair of rows that sets a speed limit, used wherever one can be set.

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::format;

const DEFAULT_LIMIT: u64 = 1_000_000;
const LOWEST_LIMIT: u64 = 1_000;
const HIGHEST_LIMIT: u64 = 10_000_000_000;

#[derive(Clone)]
pub struct SpeedLimit {
    pub toggle: adw::SwitchRow,
    pub value: adw::SpinRow,
}

impl SpeedLimit {
    pub fn new(subtitle: &str) -> Self {
        let toggle = adw::SwitchRow::builder().title("Limit Speed").subtitle(subtitle).build();
        let adjustment = gtk::Adjustment::new(
            DEFAULT_LIMIT as f64,
            LOWEST_LIMIT as f64,
            HIGHEST_LIMIT as f64,
            100_000.0,
            1_000_000.0,
            0.0,
        );
        let value = adw::SpinRow::builder().title("Maximum Speed").adjustment(&adjustment).build();
        value.connect_input(|row| {
            Some(parse(&row.text(), row.value() as u64).map(|speed| speed as f64).ok_or(()))
        });
        value.connect_output(|row| {
            let text = format::speed(row.value() as u64);
            if row.text() != text {
                row.set_text(&text);
            }
            true
        });
        // Shows the unit from the start.
        value.set_text(&format::speed(DEFAULT_LIMIT));
        toggle.bind_property("active", &value, "sensitive").sync_create().build();
        Self { toggle, value }
    }

    /// Bytes per second; `0` means unlimited.
    pub fn get(&self) -> u64 {
        if self.toggle.is_active() { self.value.value() as u64 } else { 0 }
    }

    pub fn set(&self, limit: u64) {
        if limit > 0 {
            self.value.set_value(limit as f64);
        }
        self.toggle.set_active(limit > 0);
    }

    /// Accepts text that was typed but not yet confirmed.
    pub fn commit(&self) {
        self.value.update();
    }

    pub fn connect_changed(&self, f: impl Fn(&Self) + Clone + 'static) {
        let (toggle, value) = (self.toggle.downgrade(), self.value.downgrade());
        let notify = move || {
            if let (Some(toggle), Some(value)) = (toggle.upgrade(), value.upgrade()) {
                f(&Self { toggle, value });
            }
        };
        self.toggle.connect_active_notify(glib::clone!(
            #[strong]
            notify,
            move |_| notify()
        ));
        self.value.connect_value_notify(move |_| notify());
    }
}

/// A number without a unit takes the unit of the value shown before.
fn parse(text: &str, current: u64) -> Option<u64> {
    let text = text.trim();
    let speed = if text.ends_with(|c: char| c.is_ascii_digit()) {
        let shown = format::speed(current);
        format::parse_speed(&format!("{text}{}", shown.trim_start_matches(|c: char| !c.is_alphabetic())))
    } else {
        format::parse_speed(text)
    }?;
    Some(speed.clamp(LOWEST_LIMIT, HIGHEST_LIMIT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_can_be_left_out() {
        assert_eq!(parse("2.5", 1_000_000), Some(2_500_000));
        assert_eq!(parse("800", 500_000), Some(800_000));
        assert_eq!(parse(" 800 ", 500_000), Some(800_000));
        assert_eq!(parse("1.5 MB/s", 500_000), Some(1_500_000));
        assert_eq!(parse("300k", 1_000_000), Some(300_000));
    }

    #[test]
    fn what_is_shown_parses_back() {
        for speed in [1_000, 123_000, 1_000_000, 2_500_000_000] {
            assert_eq!(parse(&format::speed(speed), 1), Some(speed));
        }
    }

    #[test]
    fn nonsense_is_refused_and_extremes_are_capped() {
        assert_eq!(parse("fast", 1_000_000), None);
        assert_eq!(parse("", 1_000_000), None);
        assert_eq!(parse("0", 1_000_000), Some(LOWEST_LIMIT));
        assert_eq!(parse("99999 GB/s", 1_000_000), Some(HIGHEST_LIMIT));
    }
}
