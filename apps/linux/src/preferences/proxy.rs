//! The address of a proxy, taken apart so that its password is not on the screen.

use gtk::glib;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    /// With the scheme and the port.
    pub address: String,
    pub username: String,
    pub password: String,
}

impl Parts {
    pub fn of(url: &str) -> Self {
        let (scheme, rest) = url.split_once("://").map_or(("", url), |(scheme, rest)| (scheme, rest));
        let Some((login, host)) = rest.rsplit_once('@') else {
            return Self { address: url.to_owned(), ..Self::default() };
        };
        let plain = |text: &str| {
            glib::Uri::unescape_string(text, None).map_or_else(|| text.to_owned(), |text| text.into())
        };
        let (username, password) = login.split_once(':').unwrap_or((login, ""));
        let address = if scheme.is_empty() { host.to_owned() } else { format!("{scheme}://{host}") };
        Self { address, username: plain(username), password: plain(password) }
    }

    pub fn url(&self) -> String {
        // Somebody may have pasted an address with the login in it.
        let pasted = Self::of(self.address.trim());
        let (username, password) = match pasted.username.is_empty() {
            true => (self.username.trim(), self.password.as_str()),
            false => (pasted.username.as_str(), pasted.password.as_str()),
        };
        if username.is_empty() {
            return pasted.address;
        }
        let escaped = |text: &str| glib::Uri::escape_string(text, None, false);
        let login = match password.is_empty() {
            true => escaped(username).to_string(),
            false => format!("{}:{}", escaped(username), escaped(password)),
        };
        match pasted.address.split_once("://") {
            Some((scheme, host)) => format!("{scheme}://{login}@{host}"),
            None => format!("{login}@{}", pasted.address),
        }
    }
}

/// Names and addresses, with commas or spaces in between.
pub fn read_list(text: &str) -> Vec<String> {
    text.split([',', ';', ' ', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_taken_out_and_put_back() {
        for (url, address, username, password) in [
            ("socks5://proxy.test:1080", "socks5://proxy.test:1080", "", ""),
            ("http://ada:p%40ss%3Aword@proxy.test:3128", "http://proxy.test:3128", "ada", "p@ss:word"),
            ("http://ada@proxy.test", "http://proxy.test", "ada", ""),
            ("proxy.test:3128", "proxy.test:3128", "", ""),
        ] {
            let parts = Parts::of(url);
            let expected =
                Parts { address: address.into(), username: username.into(), password: password.into() };
            assert_eq!(parts, expected);
            assert_eq!(parts.url(), url);
        }
    }

    #[test]
    fn a_pasted_address_may_hold_the_login() {
        let parts =
            Parts { address: " http://ada:x@proxy.test ".into(), username: "eve".into(), ..Parts::default() };
        assert_eq!(parts.url(), "http://ada:x@proxy.test");
    }

    #[test]
    fn lists_are_read_as_people_write_them() {
        assert_eq!(read_list("a.test, 10.0.0.0/8  *.b.test,"), ["a.test", "10.0.0.0/8", "*.b.test"]);
        assert!(read_list(" , ").is_empty());
    }
}
