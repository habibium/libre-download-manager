//! Which addresses to believe. Others may want us to knock on doors in the user's own network.

use std::net::{IpAddr, SocketAddr};

pub fn is_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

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
        && (!is_local(ip) || is_local(teller))
}

/// IPv4 addresses that a socket for both families reports in the form of IPv6.
pub fn canonical(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        ] {
            assert!(!credible(address, "9.9.9.9"), "{address}");
        }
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
