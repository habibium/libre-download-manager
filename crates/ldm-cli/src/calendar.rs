//! Days and times in the time zone of the user.

use std::time::{SystemTime, UNIX_EPOCH};

use ldm_ipc::types::{Stats, TimeWindow, Traffic};

use crate::platform;

const DAY: i64 = 86_400;
const MINUTES: i64 = 24 * 60;
const LONG_WEEKDAYS: [&str; 7] =
    ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// Tests get the same dates wherever they run.
fn utc_offset(time: u64) -> i64 {
    if cfg!(test) { 0 } else { platform::utc_offset(time) }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Day {
    /// Days since 1970-01-01.
    pub number: i64,
    pub downloaded: u64,
    pub uploaded: u64,
    pub files: u32,
}

impl Day {
    pub fn weekday(self) -> &'static str {
        WEEKDAYS[weekday(self.number)]
    }

    /// Of the month.
    pub fn day(self) -> i64 {
        civil(self.number).2
    }

    /// "23 Dec"
    pub fn date(self) -> String {
        let (_, month, day) = civil(self.number);
        format!("{day} {}", MONTHS[month as usize - 1])
    }
}

/// The last `count` days, today last.
pub fn days(stats: &Stats, count: usize, now: u64) -> Vec<Day> {
    days_with(&stats.hours, count, now, utc_offset)
}

fn days_with(hours: &[Traffic], count: usize, now: u64, offset: impl Fn(u64) -> i64) -> Vec<Day> {
    let number = |time: u64| (time as i64 + offset(time)).div_euclid(DAY);
    let first = number(now) - count as i64 + 1;
    let mut days: Vec<Day> =
        (0..count as i64).map(|index| Day { number: first + index, ..Day::default() }).collect();
    for traffic in hours {
        let index = usize::try_from(number(traffic.hour) - first).ok();
        if let Some(day) = index.and_then(|index| days.get_mut(index)) {
            day.downloaded += traffic.downloaded;
            day.uploaded += traffic.uploaded;
            day.files += traffic.files;
        }
    }
    days
}

/// "23 Dec 2026, 14:05"
pub fn moment(time: u64) -> String {
    let local = time as i64 + utc_offset(time);
    let (year, month, day) = civil(local.div_euclid(DAY));
    let minutes = local.rem_euclid(DAY) / 60;
    format!("{day} {} {year}, {:02}:{:02}", MONTHS[month as usize - 1], minutes / 60, minutes % 60)
}

/// "02:00" within the next 24 hours, else with the day: "Monday 02:00", "3 Jan 02:00".
pub fn soon(time: u64, now: u64) -> String {
    let local = |time: u64| time as i64 + utc_offset(time);
    let (day, minutes) = (local(time).div_euclid(DAY), local(time).rem_euclid(DAY) / 60);
    let clock = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    match day - local(now).div_euclid(DAY) {
        _ if time.saturating_sub(now) < DAY as u64 => clock,
        0..7 => format!("{} {clock}", LONG_WEEKDAYS[weekday(day)]),
        _ => format!("{} {clock}", Day { number: day, ..Day::default() }.date()),
    }
}

/// From 0 for Monday on. The first day was a Thursday.
fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

fn weekday_named(text: &str) -> Option<usize> {
    let is_named = |name: &&str| text.len() >= 3 && name.to_ascii_lowercase().starts_with(text);
    LONG_WEEKDAYS.iter().position(|name| is_named(&name))
}

/// When the clock on the wall shows this. Close to it on a day whose clock jumps over it.
fn wall_time(day: i64, minutes: i64) -> u64 {
    let local = day * DAY + minutes * 60;
    let guess = local - utc_offset(local.max(0) as u64);
    (local - utc_offset(guess.max(0) as u64)).max(0) as u64
}

pub const MOMENTS: &str = "Examples: 02:00, 'tomorrow 18:30', 'mon 02:00', '2026-12-31 18:00', +2h";

/// A time that is still to come.
pub fn parse_moment(text: &str, now: u64) -> Result<u64, String> {
    let wrong = || format!("'{}' is not a time. {MOMENTS}", text.trim());
    let lower = text.trim().to_ascii_lowercase();
    if let Some(distance) = lower.strip_prefix('+').or_else(|| lower.strip_prefix("in ")) {
        return parse_duration(distance).map(|seconds| now + seconds).ok_or_else(wrong);
    }
    let (day, clock) = lower.rsplit_once([' ', 't']).unwrap_or(("", &lower));
    let minutes = parse_clock(clock).filter(|&minutes| minutes < MINUTES).ok_or_else(wrong)?;
    let today = (now as i64 + utc_offset(now)).div_euclid(DAY);
    let next = |days: &mut dyn Iterator<Item = i64>| {
        days.map(|day| wall_time(today + day, minutes)).find(|&time| time > now)
    };
    let time = match day.trim() {
        "" => next(&mut (0..=2)),
        "today" => next(&mut (0..=0)),
        "tomorrow" => next(&mut (1..=1)),
        name if weekday_named(name).is_some() => {
            next(&mut (0..=7).filter(|day| Some(weekday(today + day)) == weekday_named(name)))
        }
        date => {
            let date = parse_date(date).ok_or_else(wrong)?;
            next(&mut std::iter::once(date - today))
        }
    };
    time.ok_or_else(|| format!("'{}' has passed", text.trim()))
}

/// Minutes since midnight, up to 24:00.
fn parse_clock(text: &str) -> Option<i64> {
    let (hours, minutes) = text.split_once(':')?;
    let number = |text: &str| {
        let is_number = (1..=2).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        is_number.then(|| text.parse::<i64>().ok()).flatten()
    };
    let (hours, minutes) = (number(hours)?, number(minutes).filter(|_| minutes.len() == 2)?);
    let total = hours * 60 + minutes;
    (minutes < 60 && total <= MINUTES).then_some(total)
}

/// "2h", "90min" or "1h30m", in seconds.
fn parse_duration(text: &str) -> Option<u64> {
    let mut rest = text.trim();
    let mut total = 0_u64;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let (number, tail) = rest.split_at(digits);
        let tail = tail.trim_start();
        let unit = tail.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(tail.len());
        let seconds = match &tail[..unit] {
            "m" | "min" | "mins" | "minutes" => 60,
            "h" | "hour" | "hours" => 3600,
            "d" | "day" | "days" => DAY as u64,
            _ => return None,
        };
        total = total.checked_add(number.parse::<u64>().ok()?.checked_mul(seconds)?)?;
        rest = tail[unit..].trim_start();
    }
    // The engine plans up to ten years ahead; this only keeps the sum from overflowing.
    (60..=u64::from(u32::MAX)).contains(&total).then_some(total)
}

/// "2026-12-31" as days since 1970.
fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let is_near = (1970..=9999).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day);
    // No year is longer than 366 days, so the day is not far from this one.
    let start = (year - 1970) * 365 + (month - 1) * 28;
    is_near.then(|| (start..start + 2500).find(|&number| civil(number) == (year, month, day))).flatten()
}

/// "mon-fri 09:00-17:00", "01:00-07:00" for every day, or "off".
pub fn window_text(window: &TimeWindow) -> String {
    if !window.is_on {
        return "off".into();
    }
    let clock = |minutes: u16| format!("{:02}:{:02}", minutes / 60, minutes % 60);
    let hours = format!("{}-{}", clock(window.from), clock(window.to));
    if window.days & TimeWindow::EVERY_DAY == TimeWindow::EVERY_DAY {
        return hours;
    }
    let name = |day: usize| WEEKDAYS[day].to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut day = 0;
    while day < 7 {
        let length = (day..7).take_while(|day| window.days & (1 << day) != 0).count();
        match length {
            0 => {}
            1 => parts.push(name(day)),
            2 => parts.extend([name(day), name(day + 1)]),
            _ => parts.push(format!("{}-{}", name(day), name(day + length - 1))),
        }
        day += length.max(1);
    }
    format!("{} {hours}", parts.join(","))
}

pub const WINDOWS: &str = "Examples: 01:00-07:00, 'mon-fri 09:00-17:00', 'sat,sun 10:00-22:00', off";

/// "on" and "off" keep the hours that were set before.
pub fn parse_window(text: &str, before: TimeWindow) -> Result<TimeWindow, String> {
    let lower = text.trim().to_ascii_lowercase();
    match lower.as_str() {
        "off" | "none" | "no" => return Ok(TimeWindow { is_on: false, ..before }),
        "on" | "yes" => return Ok(TimeWindow { is_on: true, ..before }),
        _ => {}
    }
    let parse = || {
        let (days, hours) = lower.rsplit_once(' ').unwrap_or(("", &lower));
        let (from, to) = hours.split_once('-')?;
        let minutes = |text| parse_clock(text).map(|minutes| (minutes % MINUTES) as u16);
        Some(TimeWindow { is_on: true, days: parse_days(days)?, from: minutes(from)?, to: minutes(to)? })
    };
    parse().ok_or_else(|| format!("'{}' are no hours. {WINDOWS}", text.trim()))
}

fn parse_days(text: &str) -> Option<u8> {
    match text.trim() {
        "" | "daily" | "every day" => return Some(TimeWindow::EVERY_DAY),
        "weekdays" => return Some(0b001_1111),
        "weekend" | "weekends" => return Some(0b110_0000),
        _ => {}
    }
    let mut days = 0;
    for part in text.split([',', ' ']).filter(|part| !part.is_empty()) {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last) = (weekday_named(first)?, weekday_named(last)?);
        // From Friday to Monday goes over the end of the week.
        let length = (last + 7 - first) % 7;
        (first..=first + length).for_each(|day| days |= 1 << (day % 7));
    }
    Some(days)
}

/// Year, month and day. The algorithm of Howard Hinnant, for years that start in March.
fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 { month_from_march + 3 } else { month_from_march - 9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(20_810), (2026, 12, 23));
        let day = Day { number: 20_810, ..Day::default() };
        assert_eq!((day.weekday(), day.date().as_str(), day.day()), ("Wed", "23 Dec", 23));
    }

    /// A Wednesday, at 12:00.
    const NOON: u64 = 20_810 * DAY as u64 + 12 * 3600;

    #[test]
    fn times_to_come() {
        let hours = |text: &str| {
            parse_moment(text, NOON)
                .map(|time| (time - NOON) as f64 / 3600.0)
                .map_err(|error| error.to_string())
        };
        for (text, expected) in [
            ("14:30", 2.5),
            ("2:00", 14.0),
            ("12:00", 24.0),
            ("tomorrow 13:00", 25.0),
            ("today 13:00", 1.0),
            ("thu 12:00", 24.0),
            ("Wednesday 11:00", 7.0 * 24.0 - 1.0),
            ("wed 13:00", 1.0),
            ("2026-12-24 12:00", 24.0),
            ("2027-01-01T12:00", 9.0 * 24.0),
            ("+2h", 2.0),
            ("+1h30m", 1.5),
            ("in 90 min", 1.5),
            ("+1d", 24.0),
        ] {
            assert_eq!(hours(text), Ok(expected), "{text}");
        }
        for wrong in
            ["", "2", "25:00", "24:00", "12:60", "12:5", "xyz 12:00", "2026-02-30 12:00", "+2", "+0m", "+h"]
        {
            assert!(hours(wrong).unwrap_err().contains("is not a time"), "{wrong}");
        }
        for past in ["today 11:00", "2026-12-23 12:00", "2020-01-01 00:00"] {
            assert!(hours(past).unwrap_err().contains("has passed"), "{past}");
        }
    }

    #[test]
    fn times_in_words() {
        let say = |hours: u64| soon(NOON + hours * 3600, NOON);
        assert_eq!(say(14), "02:00");
        assert_eq!(say(24), "Thursday 12:00");
        assert_eq!(say(6 * 24), "Tuesday 12:00");
        assert_eq!(say(7 * 24), "30 Dec 12:00");
    }

    #[test]
    fn hours_of_the_week() {
        let before = TimeWindow { is_on: false, days: 0b10, from: 60, to: 120 };
        for (text, days, from, to, shown) in [
            ("mon-fri 09:00-17:00", 0b001_1111, 540, 1020, "mon-fri 09:00-17:00"),
            ("weekdays 9:00-17:00", 0b001_1111, 540, 1020, "mon-fri 09:00-17:00"),
            ("01:00-07:00", 0b111_1111, 60, 420, "01:00-07:00"),
            ("every day 22:00-24:00", 0b111_1111, 1320, 0, "22:00-00:00"),
            ("Sat,Sun 10:00-22:00", 0b110_0000, 600, 1320, "sat,sun 10:00-22:00"),
            ("fri-mon 00:00-00:00", 0b111_0001, 0, 0, "mon,fri-sun 00:00-00:00"),
            ("monday, wed 10:00-11:00", 0b000_0101, 600, 660, "mon,wed 10:00-11:00"),
            ("on", 0b10, 60, 120, "tue 01:00-02:00"),
        ] {
            let window = parse_window(text, before).unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(window, TimeWindow { is_on: true, days, from, to }, "{text}");
            assert_eq!(window_text(&window), shown);
            assert_eq!(parse_window(shown, before), Ok(window));
        }
        assert_eq!(parse_window("off", before), Ok(before));
        assert_eq!(window_text(&before), "off");
        for wrong in ["", "9-17", "mon", "mon-fri", "xyz 09:00-17:00", "09:00", "09:00-25:00"] {
            assert!(parse_window(wrong, before).is_err(), "{wrong}");
        }
    }

    #[test]
    fn hours_become_days_of_the_time_zone() {
        const HOUR: u64 = 3600;
        let noon = 20_810 * DAY as u64 + 12 * HOUR;
        let traffic = |hour, downloaded| Traffic { hour, downloaded, uploaded: 1, files: 1 };
        let hours = [
            traffic(noon - 13 * HOUR, 1),
            traffic(noon - 12 * HOUR, 2),
            traffic(noon, 4),
            traffic(noon - 40 * 24 * HOUR, 8),
        ];
        let sums = |offset: i64| -> Vec<u64> {
            days_with(&hours, 3, noon, |_| offset).iter().map(|day| day.downloaded).collect()
        };
        assert_eq!(sums(0), [0, 1, 6]);
        // Two hours further east, the first one already belongs to today.
        assert_eq!(sums(2 * HOUR as i64), [0, 0, 7]);
        assert_eq!(sums(-3 * HOUR as i64), [0, 3, 4]);
    }
}
