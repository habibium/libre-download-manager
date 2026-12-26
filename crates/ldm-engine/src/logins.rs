//! Names and passwords for servers, kept in a file of their own.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fmt, io};

use ldm_types::Login;
use serde::{Deserialize, Serialize};

use crate::links;
use crate::store::Store;
use crate::transport::Credentials;

/// As saved. `Debug` hides the name and password; keep it that way.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedLogin {
    /// As [`links::login_host`] writes it.
    pub host: String,
    pub username: String,
    pub password: String,
    /// It went over an encrypted connection once, so it never goes over another kind.
    pub was_encrypted: bool,
}

impl fmt::Debug for SavedLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SavedLogin").field("host", &self.host).finish_non_exhaustive()
    }
}

#[derive(Default)]
pub(crate) struct Logins {
    known: Mutex<Vec<SavedLogin>>,
    has_changed: AtomicBool,
    /// Held while the file is written, so that an older list never replaces a newer one.
    saving: Mutex<()>,
}

impl Logins {
    pub fn new(known: Vec<SavedLogin>) -> Self {
        Self { known: Mutex::new(known), ..Self::default() }
    }

    pub fn list(&self) -> Vec<Login> {
        let known = self.known.lock().unwrap();
        known
            .iter()
            .map(|login| Login { host: login.host.clone(), username: login.username.clone() })
            .collect()
    }

    pub fn set(&self, new: SavedLogin) {
        let mut known = self.known.lock().unwrap();
        known.retain(|login| login.host != new.host);
        known.push(new);
        known.sort_by(|a, b| a.host.cmp(&b.host));
        self.has_changed.store(true, Ordering::Relaxed);
    }

    pub fn remove(&self, host: &str) {
        self.known.lock().unwrap().retain(|login| login.host != host);
        self.has_changed.store(true, Ordering::Relaxed);
    }

    /// Only for exactly this host and port.
    pub fn for_address(&self, address: &str) -> Option<Credentials> {
        let hosts = hosts(address)?;
        let known = self.known.lock().unwrap();
        let login = known.iter().find(|login| hosts.contains(&login.host))?;
        let mut credentials = Credentials::new(login.username.clone(), login.password.clone());
        credentials.needs_encryption = login.was_encrypted;
        Some(credentials)
    }

    /// Call after a request with what [`Self::for_address`] has returned for it.
    pub fn learn(&self, address: &str, used: &Credentials) {
        if !used.was_encrypted() || used.needs_encryption {
            return;
        }
        let Some(hosts) = hosts(address) else { return };
        let mut known = self.known.lock().unwrap();
        if let Some(login) = known.iter_mut().find(|login| hosts.contains(&login.host)) {
            login.was_encrypted = true;
            self.has_changed.store(true, Ordering::Relaxed);
        }
    }

    pub fn has_changed(&self) -> bool {
        self.has_changed.load(Ordering::Relaxed)
    }

    /// Writes them down if something is new.
    pub fn save(&self, store: &Store) -> io::Result<()> {
        let _saving = self.saving.lock().unwrap();
        if !self.has_changed.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let known = self.known.lock().unwrap().clone();
        store.save_logins(&known).inspect_err(|_| self.has_changed.store(true, Ordering::Relaxed))
    }
}

/// How a login may name the server of an address: always with its port, or without the usual one.
fn hosts(address: &str) -> Option<Vec<String>> {
    let (url, is_ftps) = links::read(address)?;
    let host = url.host_str().filter(|host| !host.is_empty())?;
    let port = url.port_or_known_default()?;
    let is_usual = url.port().is_none() || is_ftps && port == 990;
    let mut hosts = vec![format!("{host}:{port}")];
    if is_usual {
        hosts.push(host.to_owned());
    }
    Some(hosts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logins(hosts: &[&str]) -> Logins {
        let login = |host: &&str| SavedLogin {
            host: host.to_string(),
            username: format!("for {host}"),
            password: "topsecret".into(),
            was_encrypted: false,
        };
        Logins::new(hosts.iter().map(login).collect())
    }

    #[test]
    fn only_for_this_host_and_port() {
        let logins = logins(&["example.org", "example.org:8080", "[::1]:21"]);
        let name = |address: &str| logins.for_address(address).map(|login| login.username);
        for address in [
            "https://example.org/a",
            "http://example.org:80/",
            "ftp://example.org/",
            "ftps://example.org:990/",
        ] {
            assert_eq!(name(address).as_deref(), Some("for example.org"), "{address}");
        }
        assert_eq!(name("http://example.org:8080/").as_deref(), Some("for example.org:8080"));
        assert_eq!(name("ftp://[::1]/a").as_deref(), Some("for [::1]:21"));
        for address in
            ["https://www.example.org/", "https://example.org:8443/", "https://example.org.evil/", "x"]
        {
            assert_eq!(name(address), None, "{address}");
        }
    }

    #[test]
    fn nothing_less_than_encryption_after_that() {
        let logins = logins(&["example.org"]);
        let login = logins.for_address("http://example.org/").unwrap();
        assert!(login.may_be_sent(false));
        login.is_sent(false);
        logins.learn("http://example.org/", &login);
        assert!(!logins.for_address("http://example.org/").unwrap().needs_encryption);
        login.is_sent(true);
        logins.learn("https://example.org/", &login);
        let login = logins.for_address("http://example.org/").unwrap();
        assert!(!login.may_be_sent(false) && login.may_be_sent(true));
    }

    #[test]
    fn passwords_stay_inside() {
        let logins = logins(&["example.org"]);
        let saved = logins.known.lock().unwrap()[0].clone();
        let used = logins.for_address("ftp://example.org/").unwrap();
        for text in [format!("{saved:?}"), format!("{used:?}"), format!("{:?}", logins.list())] {
            assert!(!text.contains("topsecret"), "{text}");
        }
    }
}
