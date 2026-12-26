//! Logins that a server asks for.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use md5::Md5;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Basic,
    DigestMd5,
    DigestSha256,
}

/// Clones share what they have seen.
#[derive(Clone)]
pub struct ServerLogin {
    pub username: String,
    pub password: String,
    pub scheme: Scheme,
    /// After so many answers, a new question has to be answered.
    pub uses: u32,
    asked: Arc<AtomicU32>,
    answers: Arc<Mutex<HashSet<(String, String)>>>,
}

impl ServerLogin {
    pub fn new(username: &str, password: &str, scheme: Scheme) -> Self {
        Self {
            username: username.into(),
            password: password.into(),
            scheme,
            uses: u32::MAX,
            asked: Arc::default(),
            answers: Arc::default(),
        }
    }

    pub fn challenge(&self) -> String {
        let algorithm = match self.scheme {
            Scheme::Basic => return "Basic realm=\"test\"".into(),
            Scheme::DigestMd5 => "MD5",
            Scheme::DigestSha256 => "SHA-256",
        };
        let number = self.asked.fetch_add(1, Ordering::SeqCst);
        format!(
            "Digest realm=\"test, \\\"quoted\\\"\", qop=\"auth,auth-int\", algorithm={algorithm}, \
             nonce=\"nonce-{number}\", opaque=\"opaque\""
        )
    }

    /// How often it had to ask.
    pub fn asked(&self) -> u32 {
        self.asked.load(Ordering::SeqCst)
    }

    pub fn admits(&self, answer: &str, method: &str) -> bool {
        if self.scheme == Scheme::Basic {
            let expected = crate::torrent::base64(format!("{}:{}", self.username, self.password).as_bytes());
            return answer.strip_prefix("Basic ") == Some(&expected);
        }
        let Some(fields) = answer.strip_prefix("Digest ") else { return false };
        let get = |wanted: &str| -> Option<String> {
            // The realm holds commas and quotes, and nobody asks for it here.
            let start = fields.find(&format!("{wanted}="))? + wanted.len() + 1;
            let rest = &fields[start..];
            Some(match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next()?.to_owned(),
                None => rest.split([',', ' ']).next()?.to_owned(),
            })
        };
        let hash = |text: String| -> String {
            let bytes = match self.scheme {
                Scheme::DigestSha256 => Sha256::digest(text.as_bytes()).to_vec(),
                _ => Md5::digest(text.as_bytes()).to_vec(),
            };
            bytes.iter().map(|byte| format!("{byte:02x}")).collect()
        };
        let (Some(nonce), Some(count), Some(own), Some(uri)) =
            (get(" nonce"), get("nc"), get("cnonce"), get("uri"))
        else {
            return false;
        };
        let secret = hash(format!("{}:test, \\\"quoted\\\":{}", self.username, self.password));
        let request = hash(format!("{method}:{uri}"));
        let expected = hash(format!("{secret}:{nonce}:{count}:{own}:auth:{request}"));
        let is_young = u32::from_str_radix(&count, 16).is_ok_and(|count| count <= self.uses);
        // Each number counts once.
        let is_new = self.answers.lock().unwrap().insert((nonce, count));
        get("response") == Some(expected) && is_young && is_new
    }
}
