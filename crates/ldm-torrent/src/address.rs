//! Which addresses to believe. Others may want us to knock on doors in the user's own network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use ldm_engine::is_public;

pub fn is_local(ip: IpAddr) -> bool {
    !is_public(ip)
}

/// Somebody of whom nothing is known, and so a stranger.
pub const UNKNOWN: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);

/// Whether to connect to an address that somebody on `teller` has named.
pub fn is_credible(address: SocketAddr, teller: IpAddr) -> bool {
    let ip = address.ip().to_canonical();
    let is_host = match ip {
        IpAddr::V4(ip) => !ip.is_broadcast() && ip.octets()[0] != 0,
        IpAddr::V6(_) => true,
    };
    is_host
        && address.port() != 0
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && distance(ip) >= distance(teller.to_canonical())
}

/// Nobody may name what is closer to us than themselves: a neighbour is not on this computer, and
/// other customers of the same provider are not in the user's network.
fn distance(ip: IpAddr) -> u8 {
    let is_near = match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    match ip {
        ip if ip.is_loopback() => 0,
        _ if is_near => 1,
        ip if is_local(ip) && ip != UNKNOWN => 2,
        _ => 3,
    }
}

/// IPv4 addresses that a socket for both families reports in the form of IPv6.
pub fn canonical(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

/// Whoever has an address of IPv6 has billions of them, all with the same beginning.
pub fn household(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() >> 64 << 64).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_household_of_ipv6_has_many_addresses() {
        let home = |ip: &str| household(ip.parse().unwrap());
        assert_eq!(home("2a01:4f8:1:2::1"), home("2a01:4f8:1:2:ffff:1:2:3"));
        assert_ne!(home("2a01:4f8:1:2::1"), home("2a01:4f8:1:3::1"));
        assert_ne!(home("8.8.8.8"), home("8.8.8.9"));
    }

    #[test]
    fn strangers_cannot_send_us_into_the_own_network() {
        let credible =
            |address: &str, teller: &str| is_credible(address.parse().unwrap(), teller.parse().unwrap());
        assert!(credible("8.8.8.8:1", "9.9.9.9"));
        assert!(credible("192.168.1.2:1", "192.168.1.3"));
        assert!(credible("127.0.0.1:1", "127.0.0.1"));
        for address in [
            "127.0.0.1:1",
            "192.168.1.1:80",
            "[::1]:1",
            "[fd00::1]:1",
            "[::ffff:10.0.0.1]:1",
            "169.254.1.1:1",
            "100.64.0.1:1",
            "[64:ff9b::10.0.0.1]:1",
        ] {
            assert!(!credible(address, "9.9.9.9"), "{address}");
        }
        assert!(!credible("127.0.0.1:1", "192.168.1.3"));
        assert!(!is_credible("100.64.0.1:1".parse().unwrap(), UNKNOWN));
        assert!(credible("100.64.0.1:1", "100.64.0.2") && !credible("192.168.1.1:1", "100.64.0.2"));
        for address in [
            "0.0.0.0:1",
            "8.8.8.8:0",
            "224.0.0.1:1",
            "255.255.255.255:1",
            "[::]:1",
            "[ff02::1]:1",
            "0.1.2.3:4",
        ] {
            assert!(!credible(address, "127.0.0.1"), "{address}");
        }
    }
}
