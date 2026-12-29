//! Downloads that the browser has begun, and single links.

use ldm_ipc::protocol::{Add, Empty, List};
use ldm_ipc::types::AddRequest;
use serde::Deserialize;
use serde_json::json;

use super::answer::{Answer, Problem, Response};
use super::{connect, file_address, has_scheme, not_empty};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    url: String,
    filename: Option<String>,
    cookies: Option<String>,
    referrer: Option<String>,
    user_agent: Option<String>,
    expected_size: Option<u64>,
}

impl File {
    pub fn add(self) -> Answer {
        let request = self.request()?;
        let mut client = connect()?;
        let before = client.call::<List>(Empty {})?;
        let info = client.call::<Add>(request)?;
        // Then nobody may take it back.
        let known = before.iter().any(|other| other.id == info.id);
        Ok(Response::with(json!({"id": info.id, "known": known})))
    }

    fn request(self) -> Result<AddRequest, Problem> {
        if has_scheme(&self.url, "magnet:?") {
            return Ok(AddRequest::new(self.url));
        }
        let url = file_address(self.url)?;
        Ok(AddRequest {
            filename: not_empty(self.filename),
            cookies: not_empty(self.cookies),
            referrer: not_empty(self.referrer),
            user_agent: not_empty(self.user_agent),
            verify: true,
            expected_size: self.expected_size,
            ..AddRequest::new(url)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Request;
    use super::super::tests::parse;
    use super::*;

    #[test]
    fn a_download_carries_everything_the_browser_knows() {
        let Some(Request::Add(file)) = parse(
            r#"{"type":"add","url":"HTTPS://e.com/a","filename":"ä.zip","cookies":"a=1","referrer":"",
                "userAgent":"UA","expectedSize":5}"#,
        ) else {
            panic!("not parsed")
        };
        assert_eq!(
            file.request().unwrap(),
            AddRequest {
                filename: Some("ä.zip".into()),
                cookies: Some("a=1".into()),
                user_agent: Some("UA".into()),
                verify: true,
                expected_size: Some(5),
                ..AddRequest::new("HTTPS://e.com/a")
            }
        );
    }

    #[test]
    fn magnet_links_carry_nothing_else() {
        let file = File {
            url: "Magnet:?xt=urn:btih:1".into(),
            cookies: Some("a=1".into()),
            referrer: Some("https://e.com".into()),
            ..File::default()
        };
        assert_eq!(file.request().unwrap(), AddRequest::new("Magnet:?xt=urn:btih:1"));
    }

    #[test]
    fn only_links_to_files_are_accepted() {
        let request = |url: &str| File { url: url.into(), ..File::default() }.request();
        for url in ["blob:https://e.com/1", "file:///etc/passwd", "data:,x", "http:/", "ä://é", "magnet:"] {
            assert!(request(url).is_err(), "{url}");
        }
        assert_eq!(request("ftp://e.com/a.iso").unwrap().url, "ftp://e.com/a.iso");
    }
}
