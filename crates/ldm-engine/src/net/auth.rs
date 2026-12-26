//! Names and passwords for servers and proxies that ask for them: Basic (RFC 7617) and Digest (RFC 7616).

use std::sync::atomic::{AtomicU32, Ordering};

use md5::Digest as _;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};

/// What a server wants to see. One nonce may serve many requests.
#[derive(Debug)]
pub(crate) enum Challenge {
    Basic,
    Digest(Digest),
}

#[derive(Debug)]
pub(crate) struct Digest {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    is_sha256: bool,
    /// As the server has written it.
    algorithm: Option<String>,
    is_session: bool,
    has_qop: bool,
    count: AtomicU32,
}

impl Challenge {
    /// The value for the `Authorization` header. `uri` is the target of the request.
    pub fn answer(&self, method: &str, uri: &str, username: &str, password: &str) -> String {
        match self {
            Self::Basic => format!("Basic {}", base64(format!("{username}:{password}").as_bytes())),
            Self::Digest(challenge) => {
                let mut random = [0; 16];
                // Without randomness the answer is still right, only easier to guess in advance.
                let _ = SystemRandom::new().fill(&mut random);
                challenge.answer(method, uri, username, password, &hex(&random))
            }
        }
    }

    /// The server has just refused an answer to the same question, so the password is wrong.
    pub fn repeats(&self, before: &Self) -> bool {
        match (self, before) {
            (Self::Digest(new), Self::Digest(old)) => {
                (&new.nonce, &new.realm, new.is_sha256) == (&old.nonce, &old.realm, old.is_sha256)
            }
            (Self::Basic, Self::Basic) => true,
            _ => false,
        }
    }
}

impl Digest {
    fn answer(&self, method: &str, uri: &str, username: &str, password: &str, cnonce: &str) -> String {
        let hash = |text: String| match self.is_sha256 {
            true => hex(digest(&SHA256, text.as_bytes()).as_ref()),
            false => hex(&md5::Md5::digest(text.as_bytes())),
        };
        let Self { realm, nonce, .. } = self;
        let mut secret = hash(format!("{username}:{realm}:{password}"));
        if self.is_session {
            secret = hash(format!("{secret}:{nonce}:{cnonce}"));
        }
        let request = hash(format!("{method}:{uri}"));
        let count = format!("{:08x}", self.count.fetch_add(1, Ordering::Relaxed) + 1);
        let response = match self.has_qop {
            true => hash(format!("{secret}:{nonce}:{count}:{cnonce}:auth:{request}")),
            false => hash(format!("{secret}:{nonce}:{request}")),
        };
        let username = username.replace('\\', "\\\\").replace('"', "\\\"");
        let mut answer = format!(
            "Digest username=\"{username}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", \
             response=\"{response}\""
        );
        if let Some(algorithm) = &self.algorithm {
            answer += &format!(", algorithm={algorithm}");
        }
        if let Some(opaque) = &self.opaque {
            answer += &format!(", opaque=\"{opaque}\"");
        }
        if self.has_qop {
            answer += &format!(", qop=auth, nc={count}, cnonce=\"{cnonce}\"");
        }
        answer
    }
}

/// The safest one that we know, from all `WWW-Authenticate` or `Proxy-Authenticate` headers.
pub(crate) fn best_challenge<'a>(headers: impl Iterator<Item = &'a str>) -> Option<Challenge> {
    let mut best = None;
    for (scheme, parameters) in headers.flat_map(challenges) {
        let new = if scheme.eq_ignore_ascii_case("basic") {
            Challenge::Basic
        } else if scheme.eq_ignore_ascii_case("digest")
            && let Some(digest) = read_digest(parameters)
        {
            Challenge::Digest(digest)
        } else {
            continue;
        };
        let rank = |challenge: &Challenge| match challenge {
            Challenge::Basic => 0,
            Challenge::Digest(digest) => 1 + u8::from(digest.is_sha256),
        };
        if best.as_ref().is_none_or(|best| rank(&new) > rank(best)) {
            best = Some(new);
        }
    }
    best
}

fn read_digest(parameters: Vec<(String, String)>) -> Option<Digest> {
    let get = |name: &str| {
        parameters.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone())
    };
    let algorithm = get("algorithm");
    let name = algorithm.as_deref().unwrap_or("MD5").to_ascii_lowercase();
    let (name, is_session) = name.strip_suffix("-sess").map_or((name.as_str(), false), |name| (name, true));
    let qop = get("qop");
    let has_qop = qop.as_deref().is_some_and(|qop| qop.split(',').any(|one| one.trim() == "auth"));
    // Others need a hash of the content.
    let is_known = matches!(name, "md5" | "sha-256") && (has_qop || qop.is_none_or(|qop| qop.is_empty()));
    is_known.then_some(())?;
    Some(Digest {
        realm: get("realm").unwrap_or_default(),
        nonce: get("nonce")?,
        opaque: get("opaque"),
        is_sha256: name == "sha-256",
        algorithm,
        is_session,
        has_qop,
        count: AtomicU32::new(0),
    })
}

/// `Digest realm="a, b", nonce=x, Basic realm="c"` as schemes with their parameters.
fn challenges(header: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut found: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut rest = header;
    loop {
        rest = rest.trim_start_matches([',', ' ', '\t']);
        if rest.is_empty() {
            return found;
        }
        let end = rest.find(['=', ',', ' ', '\t']).unwrap_or(rest.len());
        let word = &rest[..end];
        let after = rest[end..].trim_start();
        let Some(value) = after.strip_prefix('=').filter(|_| !word.is_empty()) else {
            if word.is_empty() {
                // A stray sign.
                rest = &rest[1..];
                continue;
            }
            found.push((word.to_owned(), Vec::new()));
            rest = after;
            continue;
        };
        let value = value.trim_start();
        let (value, after) = match value.strip_prefix('"') {
            Some(quoted) => {
                let mut is_escaped = false;
                let end = quoted.find(|c| {
                    let is_end = c == '"' && !is_escaped;
                    is_escaped = c == '\\' && !is_escaped;
                    is_end
                });
                let end = end.unwrap_or(quoted.len());
                // Quoting stays, because the hash is made of the text as it was sent.
                (&quoted[..end], quoted.get(end + 1..).unwrap_or_default())
            }
            None => value.split_at(value.find([',', ' ']).unwrap_or(value.len())),
        };
        if let Some((_, parameters)) = found.last_mut() {
            parameters.push((word.to_owned(), value.to_owned()));
        }
        rest = after;
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in input.chunks(3) {
        let bits =
            chunk.iter().fold(0u32, |bits, &byte| bits << 8 | u32::from(byte)) << (8 * (3 - chunk.len()));
        for index in 0..4 {
            if index <= chunk.len() {
                output.push(char::from(ALPHABET[(bits >> (18 - 6 * index) & 63) as usize]));
            } else {
                output.push('=');
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_padding() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b""), "");
    }

    fn digest_of(header: &str) -> Digest {
        match best_challenge([header].into_iter()) {
            Some(Challenge::Digest(digest)) => digest,
            other => panic!("{other:?}"),
        }
    }

    /// The examples of RFC 7616 and RFC 2069.
    #[test]
    fn answers() {
        let header = |algorithm: &str| {
            format!(
                "Digest realm=\"http-auth@example.org\", qop=\"auth, auth-int\", algorithm={algorithm}, \
                 nonce=\"7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v\", \
                 opaque=\"FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS\""
            )
        };
        let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        for (algorithm, response) in [
            ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
            ("SHA-256", "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1"),
        ] {
            let digest = digest_of(&header(algorithm));
            let answer = digest.answer("GET", "/dir/index.html", "Mufasa", "Circle of Life", cnonce);
            assert!(answer.contains(&format!("response=\"{response}\"")), "{answer}");
            assert!(answer.contains("nc=00000001") && answer.contains("qop=auth,"), "{answer}");
            assert!(answer.contains("opaque=\"FQhe/") && answer.contains(&format!("algorithm={algorithm}")));
            let next = digest.answer("GET", "/dir/index.html", "Mufasa", "Circle of Life", cnonce);
            assert!(next.contains("nc=00000002") && !next.contains(response));
        }
        let old =
            digest_of("digest realm=\"testrealm@host.com\",nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\"");
        let answer = old.answer("GET", "/dir/index.html", "Mufasa", "CircleOfLife", "x");
        assert!(answer.contains("response=\"1949323746fe6a43ef61f9606e7febea\""), "{answer}");
        assert!(!answer.contains("qop") && !answer.contains("algorithm"));
    }

    #[test]
    fn the_safest_is_chosen() {
        let best = |headers: &[&str]| match best_challenge(headers.iter().copied()) {
            Some(Challenge::Basic) => "basic".to_owned(),
            Some(Challenge::Digest(digest)) => format!("{}{}", digest.realm, digest.is_sha256),
            None => "nothing".to_owned(),
        };
        let both = "Basic realm=\"b\", Digest realm=\"a, \\\"b\\\"\", nonce=\"1\", qop=\"auth\"";
        assert_eq!(best(&[both]), "a, \\\"b\\\"false");
        assert_eq!(best(&["Digest nonce=1", "Digest algorithm=SHA-256, nonce=2, realm=x"]), "xtrue");
        assert_eq!(best(&["Negotiate", "NTLM", "Basic"]), "basic");
        assert_eq!(best(&["Negotiate YII=", "Bearer realm=\"x\""]), "nothing");
        assert_eq!(best(&["Digest realm=x", "Digest nonce=1, algorithm=SHA-512-256"]), "nothing");
        assert_eq!(best(&["Digest nonce=1, qop=\"auth-int\""]), "nothing");
        assert_eq!(best(&["", "=", "\"", "a=\"", ",,,", "Digest nonce=\"unterminated"]), "false");
    }
}
