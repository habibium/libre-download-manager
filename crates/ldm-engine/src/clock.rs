//! Local time, and the hours of the week that the user has chosen.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use ldm_types::TimeWindow;

const DAY: i64 = 86_400;
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Asked again and again, because clocks are set, time zones change, and computers sleep.
pub trait Clock: fmt::Debug + Send + Sync + 'static {
    /// Unix seconds.
    fn now(&self) -> u64;

    /// How many seconds the local time is ahead of UTC at that moment.
    fn offset(&self, at: u64) -> i64;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        // The user may have travelled, which `localtime_r` need not notice by itself.
        // SAFETY: nothing changes the environment.
        #[cfg(unix)]
        unsafe {
            libc::tzset()
        };
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
    }

    #[cfg(unix)]
    fn offset(&self, at: u64) -> i64 {
        let Ok(at) = libc::time_t::try_from(at) else { return 0 };
        // Shorter on 32-bit systems.
        #[allow(clippy::useless_conversion)]
        // SAFETY: both pointers are valid, and nothing changes the environment.
        unsafe {
            let mut local: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&at, &mut local).is_null() { 0 } else { i64::from(local.tm_gmtoff) }
        }
    }

    #[cfg(windows)]
    fn offset(&self, at: u64) -> i64 {
        ldm_windows::time::utc_offset(at)
    }
}

/// Since 1970, in local time.
fn day_of(clock: &dyn Clock, at: u64) -> i64 {
    (at as i64 + clock.offset(at)).div_euclid(DAY)
}

/// 0 is Monday. The first day of 1970 was a Thursday.
fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// When the clock on the wall first shows this time, or the moment at which it jumps over it.
fn moment(clock: &dyn Clock, day: i64, minutes: u16) -> u64 {
    let local = day * DAY + i64::from(minutes) * 60;
    let offset = |at: i64| clock.offset(at.max(0) as u64);
    // The real moment is less than a day away from the one that UTC would have.
    let (before, after) = (offset(local - DAY), offset(local + DAY));
    let candidates = [before, after].map(|offset| (local - offset, offset));
    let right =
        candidates.into_iter().filter(|&(at, expected)| offset(at) == expected).map(|(at, _)| at).min();
    let at = right.unwrap_or_else(|| {
        let mut early = local - before.max(after);
        let mut late = local - before.min(after);
        while late - early > 1 {
            let middle = early + (late - early) / 2;
            if offset(middle) == before { early = middle } else { late = middle }
        }
        late
    });
    at.max(0) as u64
}

/// From when to when the window of this day is open. The same time twice is a whole day.
fn span(window: &TimeWindow, clock: &dyn Clock, day: i64) -> (u64, u64) {
    let last = if window.to > window.from { day } else { day + 1 };
    (moment(clock, day, window.from), moment(clock, last, window.to))
}

fn is_chosen(window: &TimeWindow, day: i64) -> bool {
    window.days & 1 << weekday(day) != 0
}

/// Until when the window is open, if it is.
pub fn open_until(window: &TimeWindow, clock: &dyn Clock, now: u64) -> Option<u64> {
    let today = day_of(clock, now);
    // Clocks may be set back over midnight.
    (today - 2..=today + 1)
        .filter(|day| is_chosen(window, *day))
        .map(|day| span(window, clock, day))
        .filter(|(start, end)| (*start..*end).contains(&now))
        .map(|(_, end)| end)
        .max()
}

/// `now` if the window is open. `None` if it never opens.
pub fn opens_at(window: &TimeWindow, clock: &dyn Clock, now: u64) -> Option<u64> {
    if open_until(window, clock, now).is_some() {
        return Some(now);
    }
    let today = day_of(clock, now);
    (today - 1..=today + 15)
        .filter(|day| is_chosen(window, *day))
        .map(|day| span(window, clock, day))
        .find(|(start, end)| *start > now && end > start)
        .map(|(start, _)| start)
}

/// The time, such as "02:00", after a day such as "Monday" or "3 March" if it is not clear without one.
pub fn in_words(clock: &dyn Clock, now: u64, at: u64) -> (Option<String>, String) {
    let local = at as i64 + clock.offset(at);
    let (day, minutes) = (local.div_euclid(DAY), local.rem_euclid(DAY) / 60);
    let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    let name = if at.saturating_sub(now) < DAY as u64 {
        None
    } else if day - day_of(clock, now) < 7 {
        Some(WEEKDAYS[weekday(day)].to_owned())
    } else {
        let (month, day) = month_and_day(day);
        Some(format!("{day} {}", MONTHS[month - 1]))
    };
    (name, time)
}

/// From 1 on. Years are counted from March, so that the leap day is at their end.
fn month_and_day(day: i64) -> (usize, i64) {
    let day = day + 719_468;
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    (if month < 10 { month + 3 } else { month - 9 } as usize, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Central European time in 2026: an hour ahead, and two from 29 March to 25 October.
    #[derive(Debug)]
    struct Berlin;

    const SUMMER: u64 = 1_774_746_000;
    const WINTER: u64 = 1_792_890_000;

    impl Clock for Berlin {
        fn now(&self) -> u64 {
            unreachable!()
        }

        fn offset(&self, at: u64) -> i64 {
            if (SUMMER..WINTER).contains(&at) { 7200 } else { 3600 }
        }
    }

    #[derive(Debug)]
    struct Fixed(i64);

    impl Clock for Fixed {
        fn now(&self) -> u64 {
            unreachable!()
        }

        fn offset(&self, _: u64) -> i64 {
            self.0
        }
    }

    const HOUR: u64 = 3600;
    /// Monday, 5 January 2026, 00:00 UTC.
    const MONDAY: u64 = 1_767_571_200;

    fn window(from: u16, to: u16) -> TimeWindow {
        TimeWindow { is_on: true, days: TimeWindow::EVERY_DAY, from: from * 60, to: to * 60 }
    }

    #[test]
    fn an_ordinary_day() {
        let clock = Fixed(0);
        let nights = window(1, 7);
        assert_eq!(open_until(&nights, &clock, MONDAY), None);
        assert_eq!(opens_at(&nights, &clock, MONDAY), Some(MONDAY + HOUR));
        assert_eq!(open_until(&nights, &clock, MONDAY + HOUR), Some(MONDAY + 7 * HOUR));
        assert_eq!(opens_at(&nights, &clock, MONDAY + 2 * HOUR), Some(MONDAY + 2 * HOUR));
        assert_eq!(open_until(&nights, &clock, MONDAY + 7 * HOUR - 1), Some(MONDAY + 7 * HOUR));
        assert_eq!(opens_at(&nights, &clock, MONDAY + 7 * HOUR), Some(MONDAY + 25 * HOUR));
    }

    #[test]
    fn days_belong_to_the_beginning() {
        let clock = Fixed(0);
        // On Mondays from 22:00 to 06:00.
        let night = TimeWindow { days: 1, ..window(22, 6) };
        assert_eq!(open_until(&night, &clock, MONDAY + HOUR), None);
        assert_eq!(opens_at(&night, &clock, MONDAY + HOUR), Some(MONDAY + 22 * HOUR));
        assert_eq!(open_until(&night, &clock, MONDAY + 28 * HOUR), Some(MONDAY + 30 * HOUR));
        assert_eq!(opens_at(&night, &clock, MONDAY + 30 * HOUR), Some(MONDAY + (7 * 24 + 22) * HOUR));
        assert_eq!(opens_at(&TimeWindow { days: 0, ..night }, &clock, MONDAY), None);
    }

    #[test]
    fn a_whole_day() {
        let clock = Fixed(0);
        assert_eq!(open_until(&window(8, 8), &clock, MONDAY), Some(MONDAY + 8 * HOUR));
        let monday = TimeWindow { days: 1, ..window(0, 0) };
        assert_eq!(open_until(&monday, &clock, MONDAY + 23 * HOUR), Some(MONDAY + 24 * HOUR));
        assert_eq!(open_until(&monday, &clock, MONDAY + 24 * HOUR), None);
    }

    #[test]
    fn in_other_time_zones() {
        for offset in [-12 * 3600, -4 * 3600 - 1800, 5 * 3600 + 2700, 14 * 3600] {
            let clock = Fixed(offset);
            let midnight = (MONDAY as i64 - offset) as u64;
            let mondays = TimeWindow { days: 1, ..window(1, 7) };
            assert_eq!(opens_at(&mondays, &clock, midnight - 1), Some(midnight + HOUR));
            assert_eq!(open_until(&mondays, &clock, midnight + 6 * HOUR), Some(midnight + 7 * HOUR));
            assert_eq!(open_until(&mondays, &clock, midnight + 25 * HOUR), None);
        }
    }

    /// At 02:00 it is suddenly 03:00.
    #[test]
    fn an_hour_that_is_missing() {
        let nights = window(1, 7);
        assert_eq!(open_until(&nights, &Berlin, SUMMER - HOUR), Some(SUMMER + 4 * HOUR));
        let within = TimeWindow { from: 150, ..nights };
        assert_eq!(opens_at(&within, &Berlin, SUMMER - 1), Some(SUMMER));
        assert_eq!(open_until(&within, &Berlin, SUMMER), Some(SUMMER + 4 * HOUR));
        // From 02:00 to 03:00 there is nothing on this day.
        assert_eq!(opens_at(&window(2, 3), &Berlin, SUMMER - 60), Some(SUMMER + 23 * HOUR));
        assert_eq!(open_until(&window(2, 3), &Berlin, SUMMER), None);
    }

    /// At 03:00 it is 02:00 again.
    #[test]
    fn an_hour_that_comes_twice() {
        // Open the whole time, although the clock shows an earlier time in between.
        let within = TimeWindow { from: 150, ..window(1, 7) };
        for minutes in [-30, -1, 0, 1, 29, 30, 200] {
            let now = (WINTER as i64 + minutes * 60) as u64;
            assert_eq!(open_until(&within, &Berlin, now), Some(WINTER + 5 * HOUR), "{minutes}");
        }
        assert_eq!(open_until(&within, &Berlin, WINTER - HOUR / 2 - 1), None);
        // Once is enough.
        let short = TimeWindow { from: 120, to: 150, ..window(0, 0) };
        assert_eq!(open_until(&short, &Berlin, WINTER - HOUR), Some(WINTER - HOUR / 2));
        assert_eq!(open_until(&short, &Berlin, WINTER), None);
        assert_eq!(opens_at(&short, &Berlin, WINTER), Some(WINTER + 24 * HOUR));
    }

    #[test]
    fn times_in_words() {
        let clock = Fixed(HOUR as i64);
        let midnight = MONDAY - HOUR;
        let say = |hours: u64| {
            let (day, time) = in_words(&clock, midnight + 12 * HOUR, midnight + hours * HOUR);
            day.map_or(time.clone(), |day| format!("{day} {time}"))
        };
        assert_eq!(say(26), "02:00");
        assert_eq!(say(35), "11:00");
        assert_eq!(say(36), "Tuesday 12:00");
        assert_eq!(say(6 * 24 + 23), "Sunday 23:00");
        assert_eq!(say(7 * 24), "12 January 00:00");
        assert_eq!(say(52 * 24), "26 February 00:00");
        assert_eq!(month_and_day(0), (1, 1));
        assert_eq!(month_and_day(19_782), (2, 29));
        assert_eq!(month_and_day(20_819), (1, 1));
    }

    #[test]
    fn the_real_clock() {
        let now = SystemClock.now();
        assert!(now > MONDAY / 2);
        assert!((-12 * 3600..=14 * 3600).contains(&SystemClock.offset(now)));
    }
}
