//! Times of the day and dates as rows.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::format;

use crate::widgets::{spin_row, with_text};

const MINUTES_A_DAY: u16 = 24 * 60;
/// When most lines are idle.
const NIGHT: u16 = 2 * 60;

/// "02:00", as the engine writes it.
pub fn clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// "2", "2:30", "230", "2.30 pm"
fn parse(text: &str) -> Option<u16> {
    let text = text.trim().to_lowercase();
    let (text, half) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(text), _) => (text.trim_end(), Some(0)),
        (_, Some(text)) => (text.trim_end(), Some(12)),
        _ => (text.as_str(), None),
    };
    let (hours, minutes) = match text.split_once([':', '.', ' ']) {
        Some(parts) => parts,
        None if text.len() > 2 && text.is_ascii() => text.split_at(text.len() - 2),
        None => (text, "0"),
    };
    let (hours, minutes): (u16, u16) = (hours.parse().ok()?, minutes.parse().ok()?);
    let hours = match half {
        Some(half) if (1..=12).contains(&hours) => hours % 12 + half,
        Some(_) => return None,
        None => hours,
    };
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// Minutes since midnight.
pub fn time_row(title: &str) -> adw::SpinRow {
    let last = f64::from(MINUTES_A_DAY - 1);
    let row = spin_row(title, &gtk::Adjustment::new(0.0, 0.0, last, 15.0, 60.0, 0.0));
    row.set_wrap(true);
    with_text(&row, |minutes| clock(minutes as u16), |text| parse(text).map(u32::from));
    row
}

/// A day and a time in the future.
pub struct Moment {
    pub day: adw::ActionRow,
    pub time: adw::SpinRow,
    calendar: gtk::Calendar,
    shown_day: gtk::Label,
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

impl Moment {
    pub fn new() -> Rc<Self> {
        let calendar = gtk::Calendar::new();
        let popover = gtk::Popover::builder().child(&calendar).build();
        let shown_day = gtk::Label::new(None);
        let button = gtk::MenuButton::builder()
            .child(&shown_day)
            .popover(&popover)
            .always_show_arrow(true)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let day = adw::ActionRow::builder().title("Day").activatable_widget(&button).build();
        day.add_suffix(&button);
        let moment = Rc::new(Self {
            day,
            time: time_row("Time"),
            calendar,
            shown_day,
            changed: RefCell::default(),
        });
        moment.calendar.connect_day_selected(glib::clone!(
            #[weak]
            moment,
            #[weak]
            popover,
            move |_| {
                moment.describe();
                popover.popdown();
            }
        ));
        moment.time.connect_value_notify(glib::clone!(
            #[weak]
            moment,
            move |_| moment.describe()
        ));
        moment.set(None);
        moment
    }

    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.changed.replace(Some(Box::new(changed)));
    }

    /// Without a time, the next night.
    pub fn set(&self, unix: Option<u64>) {
        let now = now();
        let time = unix.and_then(local).unwrap_or_else(|| next(&now, NIGHT));
        self.time.set_value(f64::from(time.hour() * 60 + time.minute()));
        self.calendar.set_date(Some(&time));
        self.describe();
    }

    /// `None` if it has passed already.
    pub fn get(&self) -> Option<u64> {
        let unix = self.chosen()?.to_unix();
        u64::try_from(unix).ok().filter(|_| unix > now().to_unix())
    }

    fn chosen(&self) -> Option<glib::DateTime> {
        let (day, minutes) = (self.calendar.date(), self.time.value() as i32);
        let (hours, minutes) = (minutes / 60, minutes % 60);
        glib::DateTime::from_local(day.year(), day.month(), day.day_of_month(), hours, minutes, 0.0).ok()
    }

    fn describe(&self) {
        let now = now();
        self.shown_day.set_text(&day_name(&self.calendar.date(), &now));
        let ahead = self.chosen().map_or(0, |time| time.to_unix() - now.to_unix());
        match u64::try_from(ahead).ok().filter(|&ahead| ahead > 0) {
            // Seconds would only be wrong a moment later.
            Some(ahead) => {
                let minutes = ahead.div_ceil(60) * 60;
                self.time.set_subtitle(&format!("In {}", format::duration(minutes)));
                self.time.remove_css_class("error");
            }
            None => {
                self.time.set_subtitle("This time has passed");
                self.time.add_css_class("error");
            }
        }
        if let Some(changed) = &*self.changed.borrow() {
            changed();
        }
    }
}

fn now() -> glib::DateTime {
    glib::DateTime::now_local().expect("the time can be told")
}

fn local(unix: u64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(i64::try_from(unix).ok()?).ok()
}

/// When the clock shows this time next.
fn next(now: &glib::DateTime, minutes: u16) -> glib::DateTime {
    let has_passed = now.hour() * 60 + now.minute() >= i32::from(minutes);
    let day = if has_passed { now.add_days(1).expect("tomorrow exists") } else { now.clone() };
    let (hours, minutes) = (i32::from(minutes / 60), i32::from(minutes % 60));
    glib::DateTime::from_local(day.year(), day.month(), day.day_of_month(), hours, minutes, 0.0)
        .expect("hours and minutes are in range")
}

fn day_name(day: &glib::DateTime, now: &glib::DateTime) -> String {
    let is = |other: &glib::DateTime| day.ymd() == other.ymd();
    if is(now) {
        "Today".into()
    } else if now.add_days(1).is_ok_and(|tomorrow| is(&tomorrow)) {
        "Tomorrow".into()
    } else {
        day.format("%a %-d %b").map(Into::into).unwrap_or_default()
    }
}

/// "01:00", "tomorrow at 01:00", "Mon 4 Jan at 01:00"
pub fn moment_name(unix: u64) -> String {
    let Some(time) = local(unix) else { return String::new() };
    let clock = clock((time.hour() * 60 + time.minute()) as u16);
    match day_name(&time, &now()).as_str() {
        "Today" => clock,
        "Tomorrow" => format!("tomorrow at {clock}"),
        day => format!("{day} at {clock}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_in_many_ways() {
        for (text, minutes) in [
            ("2", 120),
            ("02:00", 120),
            ("2:30", 150),
            ("230", 150),
            ("2330", 1410),
            ("14.15", 855),
            ("2:30 pm", 870),
            ("12 am", 0),
            ("12pm", 720),
            ("0", 0),
        ] {
            assert_eq!(parse(text), Some(minutes), "{text}");
        }
        for text in ["", "24", "2:60", "13 pm", "soon", "-1", "½5"] {
            assert_eq!(parse(text), None, "{text}");
        }
        assert_eq!((0..MINUTES_A_DAY).find(|&minutes| parse(&clock(minutes)) != Some(minutes)), None);
    }

    #[test]
    fn the_next_night_is_never_in_the_past() {
        let at = |hours, minutes| glib::DateTime::from_utc(2026, 12, 31, hours, minutes, 0.0).unwrap();
        assert_eq!(next(&at(1, 59), NIGHT).ymd(), (2026, 12, 31));
        assert_eq!(next(&at(2, 0), NIGHT).ymd(), (2027, 1, 1));
    }

    #[test]
    fn days_nearby_have_names() {
        let day = |day| glib::DateTime::from_utc(2026, 12, day, 12, 0, 0.0).unwrap();
        assert_eq!(day_name(&day(26), &day(26)), "Today");
        assert_eq!(day_name(&day(27), &day(26)), "Tomorrow");
        assert!(day_name(&day(28), &day(26)).contains("28"));
    }
}
