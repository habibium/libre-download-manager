//! Versions such as `2026.12.12`, `n8.1.2-2` or `v22.3.0`, compared by their numbers.

use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Eq)]
pub struct Version(pub String);

impl Version {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    fn numbers(&self) -> Vec<u64> {
        let mut numbers: Vec<u64> = self
            .0
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(u64::MAX))
            .collect();
        while numbers.last() == Some(&0) {
            numbers.pop();
        }
        numbers
    }

    /// Of versions that are a date, as those of yt-dlp.
    pub fn age_in_days(&self) -> Option<u64> {
        let numbers = self.numbers();
        let [year, month, day, ..] = numbers[..] else { return None };
        if !(2020..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        // Days since 1970, counting years from March so that the leap day comes last.
        let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
        let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 719_469;
        let today = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 86_400;
        Some(today.saturating_sub(days))
    }

    /// Whether it may be a part of an address or a file name.
    pub fn is_plain(&self) -> bool {
        (1..=40).contains(&self.0.len())
            && self.0.starts_with(|c: char| c.is_ascii_alphanumeric())
            && self.0.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers().cmp(&other.numbers())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_decide() {
        let version = |text: &str| Version::new(text);
        assert!(version("2026.12.12") < version("2026.12.22.232701"));
        assert!(version("2026.9.2") < version("2026.12.12"));
        assert!(version("v22.0.0") >= version("22"));
        assert!(version("8.1.2-1") < version("n8.1.2-2"));
        assert!(version("2.3.0") > version("2.2.9"));
    }

    #[test]
    fn age() {
        assert_eq!(Version::new("8.1.2").age_in_days(), None);
        assert_eq!(Version::new("2026.13.1").age_in_days(), None);
        let old = Version::new("2024.02.29").age_in_days().unwrap();
        assert_eq!(old - Version::new("2024.03.01").age_in_days().unwrap(), 1);
        assert_eq!(old - Version::new("2025.02.28").age_in_days().unwrap(), 365);
        let today = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 86_400;
        assert_eq!(today - old, 19_782);
    }

    #[test]
    fn nothing_but_versions_in_addresses() {
        assert!(Version::new("2026.12.12").is_plain() && Version::new("n8.1.2-2").is_plain());
        for text in ["", "..", "a/b", "a b", "-x", ".hidden"] {
            assert!(!Version::new(text).is_plain(), "{text}");
        }
    }
}
