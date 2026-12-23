//! Days in the user's time zone, made from the hours that the engine counts.

use gtk::glib;
use ldm_ipc::types::Traffic;

use crate::chart::Day;

const DAY: i64 = 86_400;

/// Counted in local time since 1970, so that days with 23 or 25 hours are days like any other.
fn day_number(unix: i64, zone: &glib::TimeZone) -> i64 {
    let offset = glib::DateTime::from_unix_utc(unix)
        .and_then(|time| time.to_timezone(zone))
        .map_or(0, |time| time.utc_offset().as_seconds());
    (unix + offset).div_euclid(DAY)
}

/// The last `count` days with today at the end. An hour that a day begins in belongs to the day before,
/// which only happens in time zones that are off by half an hour.
pub fn days(hours: &[Traffic], now: i64, zone: &glib::TimeZone, count: usize) -> Vec<Day> {
    let today = day_number(now, zone);
    let first = today + 1 - count as i64;
    let mut days: Vec<Day> = (first..=today).map(empty_day).collect();
    for traffic in hours {
        let number = day_number(traffic.hour as i64, zone);
        // The clock of the computer may have been ahead for a while.
        let Some(day) = usize::try_from(number - first).ok().and_then(|index| days.get_mut(index)) else {
            continue;
        };
        day.downloaded += traffic.downloaded;
        day.uploaded += traffic.uploaded;
        day.files += traffic.files;
    }
    days
}

fn empty_day(number: i64) -> Day {
    let format = |pattern: &str| {
        let noon = glib::DateTime::from_unix_utc(number * DAY + DAY / 2);
        noon.and_then(|noon| noon.format(pattern)).map(String::from).unwrap_or_default()
    };
    Day { name: format("%A %-d %B"), short_name: format("%-d %b"), ..Day::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: i32, day: i32, hour: i32) -> i64 {
        glib::DateTime::from_utc(year, month, day, hour, 0, 0.0).unwrap().to_unix()
    }

    fn traffic(hour: i64, downloaded: u64) -> Traffic {
        Traffic { hour: hour as u64, downloaded, uploaded: 1, files: 1 }
    }

    fn zone(name: &str) -> glib::TimeZone {
        glib::TimeZone::from_identifier(Some(name)).expect("the system knows this time zone")
    }

    fn downloaded(days: &[Day]) -> Vec<u64> {
        days.iter().map(|day| day.downloaded).collect()
    }

    #[test]
    fn midnight_depends_on_the_time_zone() {
        let hours = [traffic(at(2026, 12, 21, 17), 1), traffic(at(2026, 12, 21, 18), 10)];
        let now = at(2026, 12, 22, 3);
        assert_eq!(downloaded(&days(&hours, now, &glib::TimeZone::utc(), 3)), [0, 11, 0]);
        // Six hours ahead: the second hour is already in the next day.
        assert_eq!(downloaded(&days(&hours, now, &zone("Asia/Dhaka"), 3)), [0, 1, 10]);
        // Eight hours behind, where it is still the day before.
        assert_eq!(downloaded(&days(&hours, now, &zone("America/Los_Angeles"), 3)), [0, 0, 11]);
    }

    #[test]
    fn days_with_another_length_are_not_lost_or_doubled() {
        // The clocks in Berlin went back on 25 October 2026.
        let berlin = zone("Europe/Berlin");
        let first = at(2026, 10, 23, 22);
        let hours: Vec<Traffic> = (0..73).map(|hour| traffic(first + hour * 3600, 1)).collect();
        assert_eq!(downloaded(&days(&hours, at(2026, 10, 26, 22), &berlin, 3)), [24, 25, 24]);
        // They went forward on 29 March.
        let first = at(2026, 3, 27, 23);
        let hours: Vec<Traffic> = (0..71).map(|hour| traffic(first + hour * 3600, 1)).collect();
        assert_eq!(downloaded(&days(&hours, at(2026, 3, 30, 12), &berlin, 3)), [24, 23, 24]);
    }

    #[test]
    fn what_is_too_old_or_in_the_future_is_left_out() {
        let now = at(2026, 12, 22, 3);
        let hours = [traffic(0, 5), traffic(now - 40 * DAY, 5), traffic(now + 2 * DAY, 5), traffic(now, 1)];
        let days = days(&hours, now, &glib::TimeZone::utc(), 31);
        assert_eq!(days.len(), 31);
        assert_eq!(days.iter().map(|day| day.downloaded).sum::<u64>(), 1);
        assert_eq!((days[30].downloaded, days[30].uploaded, days[30].files), (1, 1, 1));
    }

    #[test]
    fn days_have_names() {
        let days = days(&[], at(2026, 3, 1, 12), &glib::TimeZone::utc(), 2);
        assert_eq!((days[0].name.as_str(), days[0].short_name.as_str()), ("Saturday 28 February", "28 Feb"));
        assert_eq!(days[1].name, "Sunday 1 March");
    }
}
