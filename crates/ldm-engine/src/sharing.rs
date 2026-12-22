//! Divides a limited speed among the running downloads.

use ldm_types::Priority;

/// What a download asks for that has not reached its share before.
const HEADROOM: f64 = 1.25;
const LEAST_DEMAND: f64 = 64_000.0;
/// Below this part of its share, a download is held back by its server and not by us.
const SATURATED: f64 = 0.9;
/// So that no connection breaks for lack of any data.
const LEAST_SHARE: u64 = 8_000;

pub(crate) struct Claim {
    pub priority: Priority,
    /// Bytes per second at the moment.
    pub speed: u64,
    /// What it was allowed until now; `0` is unlimited.
    pub share: u64,
}

fn weight(priority: Priority) -> f64 {
    match priority {
        Priority::Low => 1.0,
        Priority::Normal => 4.0,
        Priority::High => 16.0,
    }
}

/// The new shares, in the same order. What one cannot use goes to the others.
pub(crate) fn divide(limit: u64, claims: &[Claim]) -> Vec<u64> {
    let demand = |claim: &Claim| {
        let is_held_back_elsewhere =
            claim.share > 0 && (claim.speed as f64) < claim.share as f64 * SATURATED && claim.speed > 0;
        if is_held_back_elsewhere { (claim.speed as f64 * HEADROOM).max(LEAST_DEMAND) } else { f64::INFINITY }
    };
    let mut shares = vec![None; claims.len()];
    let mut left = limit as f64;
    loop {
        let open = || claims.iter().enumerate().filter(|(index, _)| shares[*index].is_none());
        let weights: f64 = open().map(|(_, claim)| weight(claim.priority)).sum();
        let modest: Vec<(usize, f64)> = open()
            .map(|(index, claim)| (index, demand(claim), left * weight(claim.priority) / weights))
            .filter(|(_, demand, fair)| demand < fair)
            .map(|(index, demand, _)| (index, demand))
            .collect();
        if modest.is_empty() {
            for (index, claim) in claims.iter().enumerate() {
                shares[index].get_or_insert(left * weight(claim.priority) / weights);
            }
            break;
        }
        for (index, demand) in modest {
            shares[index] = Some(demand);
            left -= demand;
        }
        if shares.iter().all(Option::is_some) {
            break;
        }
    }
    shares.into_iter().map(|share| (share.unwrap_or_default() as u64).max(LEAST_SHARE)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(priority: Priority, speed: u64, share: u64) -> Claim {
        Claim { priority, speed, share }
    }

    #[test]
    fn higher_priorities_get_more() {
        let shares = divide(
            2_100_000,
            &[claim(Priority::Low, 0, 0), claim(Priority::Normal, 0, 0), claim(Priority::High, 0, 0)],
        );
        assert_eq!(shares, [100_000, 400_000, 1_600_000]);
        assert_eq!(divide(1_000_000, &[claim(Priority::Low, 0, 0)]), [1_000_000]);
        assert!(divide(1_000_000, &[]).is_empty());
    }

    #[test]
    fn what_one_cannot_use_goes_to_the_others() {
        // The server of the first one sends no more than 100 kB/s.
        let shares = divide(
            1_000_000,
            &[claim(Priority::High, 100_000, 800_000), claim(Priority::Low, 200_000, 200_000)],
        );
        assert_eq!(shares, [125_000, 875_000]);
        // All of them are slow, so nobody is held back.
        let shares = divide(
            1_000_000,
            &[claim(Priority::Normal, 100_000, 500_000), claim(Priority::Normal, 100_000, 500_000)],
        );
        assert_eq!(shares, [125_000, 125_000]);
    }

    #[test]
    fn nobody_starves() {
        let shares = divide(50_000, &[claim(Priority::High, 0, 0), claim(Priority::Low, 0, 0)]);
        assert_eq!(shares[1], LEAST_SHARE);
    }
}
