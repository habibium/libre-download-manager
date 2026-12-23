//! Host names, and which of their addresses to use.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

use crate::transport::Route;

/// The system does not say how long an answer holds. Long enough for the connections that a
/// download opens together, and short enough for servers that move.
const LIFETIME: Duration = Duration::from_secs(60);
/// An old answer is better than none while the name server does not respond.
const LAST_RESORT: Duration = Duration::from_secs(3600);

type Name = (String, u16);

#[derive(Default)]
pub(super) struct Resolver {
    fixed: HashMap<String, Vec<SocketAddr>>,
    known: Mutex<HashMap<Name, Known>>,
}

struct Known {
    addresses: Vec<SocketAddr>,
    since: Instant,
    /// Did not answer, or later than one that was tried after it.
    broken: Vec<IpAddr>,
    /// Connections so far, to spread them over the addresses.
    turn: usize,
}

impl Resolver {
    pub fn new(fixed: HashMap<String, Vec<SocketAddr>>) -> Self {
        Self { fixed, known: Mutex::default() }
    }

    /// In the order in which to try them.
    pub async fn addresses(&self, host: &str, port: u16, route: &Route) -> io::Result<Vec<SocketAddr>> {
        let name = (host.to_owned(), port);
        if let Some(addresses) = self.known(&name, LIFETIME, route) {
            return Ok(addresses);
        }
        let answer = match self.fixed.get(host) {
            Some(addresses) => Ok(addresses.clone()),
            None => tokio::net::lookup_host((host, port)).await.map(|addresses| addresses.collect()),
        };
        match answer {
            Ok(addresses) => {
                let mut known = self.known.lock().unwrap();
                known.retain(|_, entry| entry.since.elapsed() < LAST_RESORT);
                let entry = known.entry(name).or_insert_with(|| Known {
                    addresses: Vec::new(),
                    since: Instant::now(),
                    broken: Vec::new(),
                    turn: 0,
                });
                entry.addresses = addresses;
                entry.since = Instant::now();
                entry.broken.clear();
                Ok(entry.next(route))
            }
            Err(error) => self.known(&name, LAST_RESORT, route).ok_or(error),
        }
    }

    fn known(&self, name: &Name, lifetime: Duration, route: &Route) -> Option<Vec<SocketAddr>> {
        let mut known = self.known.lock().unwrap();
        known.get_mut(name).filter(|entry| entry.since.elapsed() < lifetime).map(|entry| entry.next(route))
    }

    pub fn avoid(&self, host: &str, port: u16, addresses: &[SocketAddr]) {
        if let Some(entry) = self.known.lock().unwrap().get_mut(&(host.to_owned(), port)) {
            entry.broken.extend(addresses.iter().map(SocketAddr::ip));
        }
    }

    /// None of the addresses works any more, so ask again.
    pub fn forget(&self, host: &str, port: u16) {
        self.known.lock().unwrap().remove(&(host.to_owned(), port));
    }
}

impl Known {
    fn next(&mut self, route: &Route) -> Vec<SocketAddr> {
        self.turn += 1;
        order(&self.addresses, self.turn - 1, &self.broken, route)
    }
}

/// Keeps the preference of the system for a family, takes the addresses of each family in turns, and
/// alternates between the families for the case that one of them does not work at all.
fn order(addresses: &[SocketAddr], turn: usize, broken: &[IpAddr], route: &Route) -> Vec<SocketAddr> {
    let first_is_v6 = addresses.first().is_some_and(SocketAddr::is_ipv6);
    let (mut first, mut second): (Vec<_>, Vec<_>) =
        addresses.iter().copied().partition(|address| address.is_ipv6() == first_is_v6);
    for family in [&mut first, &mut second] {
        let turn = turn % family.len().max(1);
        family.rotate_left(turn);
    }
    let mut second = second.into_iter();
    let mut mixed: Vec<SocketAddr> =
        first.into_iter().flat_map(|address| [Some(address), second.next()]).flatten().collect();
    mixed.extend(second);
    mixed.sort_by_key(|address| {
        let address = address.ip();
        let is_worse = route.avoid.contains(&address) || broken.contains(&address);
        (is_worse, route.prefer.iter().position(|preferred| *preferred == address).unwrap_or(usize::MAX))
    });
    mixed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(texts: &[&str]) -> Vec<SocketAddr> {
        texts.iter().map(|text| SocketAddr::new(text.parse().unwrap(), 80)).collect()
    }

    fn ips(texts: &[&str]) -> Vec<IpAddr> {
        texts.iter().map(|text| text.parse().unwrap()).collect()
    }

    #[test]
    fn connections_are_spread_within_a_family() {
        let all = addresses(&["::1", "::2", "10.0.0.1", "::3"]);
        let route = Route::default();
        assert_eq!(order(&all, 0, &[], &route), addresses(&["::1", "10.0.0.1", "::2", "::3"]));
        assert_eq!(order(&all, 1, &[], &route), addresses(&["::2", "10.0.0.1", "::3", "::1"]));
        assert_eq!(order(&all, 3, &[], &route)[0], all[0]);
        assert!(order(&[], 1, &[], &route).is_empty());
    }

    #[test]
    fn good_addresses_come_first_and_bad_ones_last() {
        let all = addresses(&["10.0.0.1", "10.0.0.2", "10.0.0.3", "10.0.0.4"]);
        let route =
            Route { prefer: ips(&["10.0.0.3", "10.0.0.2"]), avoid: ips(&["10.0.0.1"]), ..Route::default() };
        assert_eq!(order(&all, 0, &[], &route), addresses(&["10.0.0.3", "10.0.0.2", "10.0.0.4", "10.0.0.1"]));
        let broken = ips(&["10.0.0.3"]);
        assert_eq!(order(&all, 0, &broken, &route)[0], all[1]);
    }

    #[tokio::test(start_paused = true)]
    async fn answers_are_kept_for_a_while() {
        let fixed = HashMap::from([("cdn.test".to_owned(), addresses(&["10.0.0.1", "10.0.0.2"]))]);
        let mut resolver = Resolver::new(fixed);
        let route = Route::default();
        let first = resolver.addresses("cdn.test", 80, &route).await.unwrap()[0];
        assert_ne!(resolver.addresses("cdn.test", 80, &route).await.unwrap()[0], first);
        resolver.avoid("cdn.test", 80, &[first]);
        assert_ne!(resolver.addresses("cdn.test", 80, &route).await.unwrap()[0], first);

        // From here on nobody knows the name, as when the name server is down.
        resolver.fixed.insert("cdn.test".to_owned(), Vec::new());
        assert_eq!(resolver.addresses("cdn.test", 80, &route).await.unwrap().len(), 2);
        resolver.forget("cdn.test", 80);
        assert!(resolver.addresses("cdn.test", 80, &route).await.unwrap().is_empty());
    }
}
