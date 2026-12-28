//! Hours of the week.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::TimeWindow;

use crate::times::time_row;

/// 1 January 2024 was a Monday, as bit 0 of [`TimeWindow::days`].
fn weekday(day: i32, format: &str) -> String {
    let date = glib::DateTime::from_utc(2024, 1, 1 + day, 12, 0, 0.0).expect("a valid date");
    date.format(format).map(Into::into).unwrap_or_default()
}

#[derive(Clone)]
pub struct HoursRows {
    toggle: adw::SwitchRow,
    days_row: adw::PreferencesRow,
    days: Rc<Vec<gtk::ToggleButton>>,
    from: adw::SpinRow,
    to: adw::SpinRow,
}

impl HoursRows {
    pub fn new(title: &str, subtitle: &str, changed: impl Fn(TimeWindow) + 'static) -> Self {
        let toggle = adw::SwitchRow::builder().title(title).subtitle(subtitle).build();
        let line = adw::WrapBox::builder().child_spacing(6).line_spacing(6).build();
        let days: Vec<gtk::ToggleButton> = (0..7)
            .map(|day| {
                // Without a label of its own, the button can have a longer name for screen readers.
                let short = gtk::Label::new(Some(&weekday(day, "%a")));
                let button = gtk::ToggleButton::builder().child(&short).css_classes(["chip"]).build();
                button.update_property(&[gtk::accessible::Property::Label(&weekday(day, "%A"))]);
                line.append(&button);
                button
            })
            .collect();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(9)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&gtk::Label::builder().label("Days").xalign(0.0).build());
        content.append(&line);
        let days_row = adw::PreferencesRow::builder()
            .title("Days")
            .activatable(false)
            .focusable(false)
            .child(&content)
            .build();
        let rows =
            Self { toggle, days_row, days: Rc::new(days), from: time_row("From"), to: time_row("Until") };

        for row in [rows.days_row.upcast_ref::<gtk::Widget>(), rows.from.upcast_ref(), rows.to.upcast_ref()] {
            rows.toggle.bind_property("active", row, "visible").sync_create().build();
        }
        let changed = Rc::new(changed);
        let report = {
            let (rows, changed) = (rows.downgrade(), changed.clone());
            move || {
                if let Some(rows) = rows() {
                    rows.describe();
                    changed(rows.get());
                }
            }
        };
        rows.toggle.connect_active_notify({
            let report = report.clone();
            move |_| report()
        });
        for row in [&rows.from, &rows.to] {
            let report = report.clone();
            row.connect_value_notify(move |_| report());
        }
        let weak = rows.downgrade();
        for button in &*rows.days {
            let (report, weak) = (report.clone(), weak.clone());
            button.connect_toggled(move |button| {
                // Without any day, the hours would never begin.
                if weak().is_some_and(|rows| rows.get().days == 0) {
                    return button.set_active(true);
                }
                report();
            });
        }
        rows
    }

    /// The rows must not keep themselves.
    fn downgrade(&self) -> impl Fn() -> Option<Self> + Clone + 'static {
        let days: Vec<_> = self.days.iter().map(ObjectExt::downgrade).collect();
        let (toggle, days_row) = (self.toggle.downgrade(), self.days_row.downgrade());
        let (from, to) = (self.from.downgrade(), self.to.downgrade());
        move || {
            Some(Self {
                toggle: toggle.upgrade()?,
                days_row: days_row.upgrade()?,
                days: Rc::new(days.iter().map(|day| day.upgrade()).collect::<Option<_>>()?),
                from: from.upgrade()?,
                to: to.upgrade()?,
            })
        }
    }

    pub fn rows(&self) -> [gtk::Widget; 4] {
        [
            self.toggle.clone().upcast(),
            self.days_row.clone().upcast(),
            self.from.clone().upcast(),
            self.to.clone().upcast(),
        ]
    }

    fn get(&self) -> TimeWindow {
        let days = self.days.iter().enumerate().filter(|(_, button)| button.is_active());
        TimeWindow {
            is_on: self.toggle.is_active(),
            days: days.fold(0, |days, (day, _)| days | 1 << day),
            from: self.from.value() as u16,
            to: self.to.value() as u16,
        }
    }

    pub fn show(&self, window: &TimeWindow) {
        // Those that are to be on come first, because one of them always has to be.
        for wanted in [true, false] {
            for (day, button) in self.days.iter().enumerate() {
                if (window.days & 1 << day != 0) == wanted {
                    button.set_active(wanted);
                }
            }
        }
        self.from.set_value(window.from.into());
        self.to.set_value(window.to.into());
        self.toggle.set_active(window.is_on);
        self.describe();
    }

    pub fn commit(&self) {
        self.from.update();
        self.to.update();
    }

    fn describe(&self) {
        self.to.set_subtitle(match self.from.value().total_cmp(&self.to.value()) {
            std::cmp::Ordering::Less => "",
            std::cmp::Ordering::Equal => "24 hours later",
            std::cmp::Ordering::Greater => "On the next day",
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_week_begins_on_monday() {
        let days: Vec<String> = (0..7).map(|day| weekday(day, "%u")).collect();
        assert_eq!(days.concat(), "1234567");
    }
}
