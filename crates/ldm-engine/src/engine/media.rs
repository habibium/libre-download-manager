//! Videos and sound from web pages.

use ldm_types::{Cookie, MediaPreview, MediaTools};

use super::Engine;
use crate::Result;
use crate::error::Error;

impl Engine {
    /// What a page offers. `cookies` are used only if the site refuses without them.
    pub async fn inspect_media(&self, _url: &str, _cookies: Vec<Cookie>) -> Result<MediaPreview> {
        Err(Error::NeedsTools)
    }

    pub async fn media_tools(&self) -> MediaTools {
        MediaTools::default()
    }

    /// Returns at once; [`Self::media_tools`] tells how far it is.
    pub async fn install_media_tools(&self) -> Result<MediaTools> {
        Err(Error::WrongState("videos are not supported here"))
    }

    /// Deletes what [`Self::install_media_tools`] has fetched.
    pub async fn remove_media_tools(&self) -> Result<MediaTools> {
        Err(Error::WrongState("videos are not supported here"))
    }
}
