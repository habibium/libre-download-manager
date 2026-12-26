//! The user's proxy for programs that make their own connections.

use std::env;
use std::ffi::OsString;

use ldm_engine::types::{ProxyMode, ProxySettings};
use ldm_engine::{MediaError, MediaErrorKind, proxy_for};
use tokio::task::spawn_blocking;
use url::Url;

const VARIABLES: [&str; 3] = ["http_proxy", "https_proxy", "all_proxy"];
const EXCEPTIONS: &str = "no_proxy";
/// This computer, which the engine never asks a proxy for.
const HERE: &str = "localhost,127.0.0.1,::1";
/// Matches no exception, so it tells the proxy for everybody else.
const ELSEWHERE: &str = "https://elsewhere.invalid/";

#[derive(Debug, PartialEq, Eq)]
pub enum Way {
    /// As the environment of the engine has it, which the programs understand themselves.
    Inherited {
        is_foreign_to_ffmpeg: bool,
    },
    Direct,
    Proxy {
        url: String,
        /// Separated by commas.
        exceptions: String,
    },
}

/// For the page at `address`. An error if there is a proxy that cannot be used: nobody may go around it.
pub async fn way(settings: &ProxySettings, address: &str) -> Result<Way, MediaError> {
    let names = VARIABLES.iter().flat_map(|name| [name.to_string(), name.to_uppercase()]);
    let own: Vec<String> =
        names.filter_map(|name| env::var(name).ok()).filter(|url| !url.is_empty()).collect();
    let (settings, address) = (settings.clone(), address.to_owned());
    // Asks the system, which may take a moment.
    let found = spawn_blocking(move || find(&settings, &address, &own)).await;
    found.unwrap_or_else(|_| Err(MediaError::new(MediaErrorKind::Refused, "internal error")))
}

/// `own` are the proxies in the environment of the engine.
fn find(settings: &ProxySettings, address: &str, own: &[String]) -> Result<Way, MediaError> {
    let refused = |message: String| MediaError::new(MediaErrorKind::Refused, message);
    match settings.mode {
        ProxyMode::None => return Ok(Way::Direct),
        ProxyMode::System if !own.is_empty() => {
            let is_foreign_to_ffmpeg = own.iter().any(|url| is_foreign(url));
            return Ok(Way::Inherited { is_foreign_to_ffmpeg });
        }
        _ => {}
    }
    let general = ProxySettings { bypass: Vec::new(), ..settings.clone() };
    let Some(url) = proxy_for(&general, ELSEWHERE).map_err(refused)? else { return Ok(Way::Direct) };
    // A variable knows names only. Networks and what stands for them are settled for the page itself, whose
    // videos may still be elsewhere.
    let mut exceptions = vec![HERE.to_owned()];
    let is_name = |entry: &&String| !entry.contains(['<', '*', '/', ',']) && !entry.trim().is_empty();
    exceptions.extend(settings.bypass.iter().filter(is_name).map(|entry| entry.trim().to_owned()));
    if proxy_for(settings, address).map_err(refused)?.is_none() {
        let host = Url::parse(address).ok().and_then(|url| url.host_str().map(str::to_owned));
        exceptions.extend(host.map(|host| host.trim_matches(['[', ']']).to_owned()));
    }
    Ok(Way::Proxy { url, exceptions: exceptions.join(",") })
}

impl Way {
    /// It may have a password, so it is no argument. FFmpeg reads the same variables.
    pub fn variables(&self) -> Vec<(String, Option<OsString>)> {
        let (proxy, exceptions) = match self {
            Self::Inherited { .. } => return Vec::new(),
            Self::Direct => (None, None),
            Self::Proxy { url, exceptions } => (Some(url.into()), Some(exceptions.into())),
        };
        let values = VARIABLES.iter().map(|name| (*name, proxy.clone())).chain([(EXCEPTIONS, exceptions)]);
        values
            .flat_map(|(name, value)| [(name.to_owned(), value.clone()), (name.to_uppercase(), value)])
            .collect()
    }

    /// FFmpeg goes around every proxy that does not speak HTTP.
    pub fn is_foreign_to_ffmpeg(&self) -> bool {
        match self {
            Self::Inherited { is_foreign_to_ffmpeg } => *is_foreign_to_ffmpeg,
            Self::Direct => false,
            Self::Proxy { url, .. } => is_foreign(url),
        }
    }

    pub fn has_proxy(&self) -> bool {
        !matches!(self, Self::Direct)
    }
}

fn is_foreign(proxy: &str) -> bool {
    proxy.split_once("://").is_some_and(|(scheme, _)| !scheme.eq_ignore_ascii_case("http"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://video.example/watch";

    fn manual(url: &str, bypass: &[&str]) -> ProxySettings {
        let bypass = bypass.iter().map(|entry| entry.to_string()).collect();
        ProxySettings { mode: ProxyMode::Manual, url: url.into(), bypass }
    }

    fn exceptions(settings: &ProxySettings, address: &str) -> String {
        match find(settings, address, &[]) {
            Ok(Way::Proxy { exceptions, .. }) => exceptions,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn by_hand() {
        let settings = manual("http://user:pass@proxy.example:8080", &["<local>", "a.example", "10.0.0.0/8"]);
        let way = find(&settings, PAGE, &["http://other:1".to_owned()]).unwrap();
        assert!(!way.is_foreign_to_ffmpeg() && way.has_proxy());
        let variables = way.variables();
        assert_eq!(variables.len(), 8);
        let value = |name: &str| variables.iter().find(|(key, _)| key == name).unwrap().1.clone().unwrap();
        assert_eq!(value("HTTPS_PROXY"), "http://user:pass@proxy.example:8080");
        assert_eq!(value("no_proxy"), "localhost,127.0.0.1,::1,a.example");
    }

    #[test]
    fn a_page_that_is_an_exception() {
        let settings = manual("http://proxy.example:8080", &["<local>", "10.0.0.0/8"]);
        assert!(exceptions(&settings, "http://192.168.1.5:8000/film").ends_with(",192.168.1.5"));
        assert!(exceptions(&settings, "http://10.1.2.3/film").ends_with(",10.1.2.3"));
        assert_eq!(exceptions(&settings, PAGE), HERE);
        // Without the entry, even the private network is reached through the proxy.
        assert_eq!(exceptions(&manual("http://proxy.example:8080", &[]), "http://192.168.1.5/film"), HERE);
    }

    #[test]
    fn other_ways() {
        let own = ["http://proxy.example:1".to_owned(), "socks5h://proxy.example:2".to_owned()];
        let none = ProxySettings { mode: ProxyMode::None, ..ProxySettings::default() };
        assert_eq!(find(&none, PAGE, &own), Ok(Way::Direct));
        assert!(Way::Direct.variables().iter().all(|(_, value)| value.is_none()));
        let inherited = find(&ProxySettings::default(), PAGE, &own).unwrap();
        assert_eq!(inherited, Way::Inherited { is_foreign_to_ffmpeg: true });
        assert!(inherited.variables().is_empty());
        assert!(find(&manual("socks5://proxy.example:1080", &[]), PAGE, &[]).unwrap().is_foreign_to_ffmpeg());
        assert!(find(&manual("not a proxy", &[]), PAGE, &[]).is_err(), "nobody goes around it");
    }
}
