//! How much was transferred, by the hour.

use std::collections::BTreeMap;

use ldm_types::Traffic;
use serde::{Deserialize, Serialize};

const HOUR: u64 = 3600;
const KEPT: u64 = 31 * 24 * HOUR;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Statistics {
    pub downloaded: u64,
    pub uploaded: u64,
    pub files: u64,
    hours: BTreeMap<u64, Traffic>,
}

impl Statistics {
    /// `now` in Unix seconds.
    pub fn count(&mut self, now: u64, downloaded: u64, uploaded: u64, files: u32) {
        if downloaded == 0 && uploaded == 0 && files == 0 {
            return;
        }
        self.downloaded += downloaded;
        self.uploaded += uploaded;
        self.files += u64::from(files);
        let hour = now - now % HOUR;
        let traffic = self.hours.entry(hour).or_insert(Traffic { hour, ..Traffic::default() });
        traffic.downloaded += downloaded;
        traffic.uploaded += uploaded;
        traffic.files += files;
        self.hours = self.hours.split_off(&hour.saturating_sub(KEPT));
    }

    pub fn hours(&self) -> Vec<Traffic> {
        self.hours.values().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_are_summed_and_forgotten() {
        let mut statistics = Statistics::default();
        statistics.count(7200, 0, 0, 0);
        assert!(statistics.hours().is_empty());
        statistics.count(7200, 10, 1, 0);
        statistics.count(7200 + 3599, 5, 0, 1);
        statistics.count(7200 + 3600, 1, 0, 0);
        assert_eq!(
            statistics.hours(),
            [
                Traffic { hour: 7200, downloaded: 15, uploaded: 1, files: 1 },
                Traffic { hour: 10_800, downloaded: 1, uploaded: 0, files: 0 },
            ]
        );
        statistics.count(10_800 + KEPT, 1, 0, 0);
        assert_eq!(statistics.hours().first().map(|traffic| traffic.hour), Some(10_800));
        assert_eq!((statistics.downloaded, statistics.uploaded, statistics.files), (17, 1, 1));
    }
}
