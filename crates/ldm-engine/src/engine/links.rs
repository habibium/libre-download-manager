//! Addresses: finding them, replacing them, and the logins for them.

use std::path::PathBuf;

use ldm_types::{AddRequest, Cookie, DownloadId, DownloadInfo, Link, Login, PageLinks};

use super::Engine;
use crate::Result;
use crate::error::Error;

impl Engine {
    /// Goes on from a new address, if it leads to the same file. Only the address, cookies, headers,
    /// referrer and user agent of the request count.
    pub async fn renew(&self, _id: DownloadId, _request: AddRequest) -> Result<DownloadInfo> {
        Err(Error::WrongState("not implemented"))
    }

    /// The next verified add that fits renews this download, for ten minutes.
    pub async fn await_link(&self, _id: DownloadId, _awaits: bool) -> Result<DownloadInfo> {
        Err(Error::WrongState("not implemented"))
    }

    /// Renames or moves the file, finished or not. Never overwrites anything.
    pub async fn relocate(
        &self,
        _id: DownloadId,
        _filename: Option<String>,
        _directory: Option<PathBuf>,
    ) -> Result<DownloadInfo> {
        Err(Error::WrongState("not implemented"))
    }

    /// Finds the links in a text and expands patterns. Asks nobody.
    pub fn read_links(&self, _text: &str) -> Vec<Link> {
        Vec::new()
    }

    /// Everything that a web page leads to. `cookies` are used only if the site refuses without them.
    pub async fn page_links(&self, _url: &str, _cookies: Vec<Cookie>) -> Result<PageLinks> {
        Err(Error::WrongState("not implemented"))
    }

    pub fn logins(&self) -> Vec<Login> {
        Vec::new()
    }

    pub async fn set_login(&self, _host: &str, _username: String, _password: String) -> Result<Vec<Login>> {
        Err(Error::WrongState("not implemented"))
    }

    pub async fn remove_login(&self, _host: &str) -> Result<Vec<Login>> {
        Err(Error::WrongState("not implemented"))
    }
}
