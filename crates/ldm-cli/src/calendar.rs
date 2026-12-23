//! Days and times in the time zone of the user.

use std::time::{SystemTime, UNIX_EPOCH};

use ldm_ipc::types::{Stats, Traffic};

use crate::platform;

const DAY: i64 = 86_400;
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
        // The first one was a Thursday.
        WEEKDAYS[(self.number + 3).rem_euclid(7) as usize]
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
