//! Divides a limited speed among the running downloads.

use ldm_types::Priority;

/// What a download asks for that has not reached its share before.
const HEADROOM: f64 = 1.25;
const LEAST_DEMAND: u64 = 64_000;
/// Below this part of its share, a download is held back by its server and not by us.
const SATURATED: f64 = 0.9;
/// So that no connection breaks for lack of any data, as far as the limit allows it.
const LEAST_SHARE: u64 = 8_000;
/// Those who get little or nothing keep no more than a quarter of the limit from the others, however many.
const RESERVED: u64 = 4;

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
    let portion = limit / (RESERVED * claims.len().max(1) as u64);
    let least = LEAST_DEMAND.min(portion) as f64;
    let demand = |claim: &Claim| {
        let is_held_back_elsewhere = claim.share > 0 && (claim.speed as f64) < claim.share as f64 * SATURATED;
        if is_held_back_elsewhere { (claim.speed as f64 * HEADROOM).max(least) } else { f64::INFINITY }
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
    raise_to_least(LEAST_SHARE.min(portion), shares.into_iter().map(Option::unwrap_or_default).collect())
}

/// What the poorest get comes from the others, so that the sum stays below the limit.
fn raise_to_least(least: u64, shares: Vec<f64>) -> Vec<u64> {
    let least = least as f64;
    let missing: f64 = shares.iter().map(|share| (least - share).max(0.0)).sum();
    let spare: f64 = shares.iter().map(|share| (share - least).max(0.0)).sum();
    let adjusted =
        |share: f64| if share > least { share - (share - least) * (missing / spare).min(1.0) } else { least };
    // A share of zero would be unlimited.
    shares.into_iter().map(|share| (adjusted(share) as u64).max(1)).collect()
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
        assert_eq!(shares, [43_750, 6250]);
    }

    #[test]
    fn the_sum_stays_below_a_low_limit() {
        let many: Vec<Claim> = (0..8).map(|_| claim(Priority::Normal, 0, 0)).collect();
        assert_eq!(divide(16_000, &many), [2000; 8]);
        let mut mixed = many;
        mixed.push(claim(Priority::High, 0, 0));
        let shares = divide(16_000, &mixed);
        assert!(shares.iter().sum::<u64>() <= 16_000 && shares[8] > shares[0], "{shares:?}");
        assert_eq!(divide(3, &mixed), [1; 9]);
    }

    /// Its server does not answer, for example.
    #[test]
    fn who_gets_nothing_leaves_the_share_to_the_others() {
        let shares =
            divide(2_000_000, &[claim(Priority::High, 0, 1_880_000), claim(Priority::Low, 120_000, 120_000)]);
        assert_eq!(shares, [64_000, 1_936_000]);
    }

    #[test]
    fn the_dead_leave_most_of_a_low_limit_to_the_living() {
        let shares = divide(50_000, &[claim(Priority::High, 0, 47_000), claim(Priority::Low, 3000, 3000)]);
        assert_eq!(shares, [6250, 43_750]);
        let mut many: Vec<Claim> = (0..7).map(|_| claim(Priority::Normal, 0, 2000)).collect();
        many.push(claim(Priority::Normal, 2000, 2000));
        let shares = divide(16_000, &many);
        assert!(shares[7] >= 12_000 && shares.iter().sum::<u64>() <= 16_000, "{shares:?}");
    }
}
