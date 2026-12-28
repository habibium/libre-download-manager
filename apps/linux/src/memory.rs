//! What the app itself remembers, next to the state of the engine.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::glib;
use ldm_ipc::types::DownloadId;

const FILE: &str = "app.ini";
const WINDOW: &str = "Window";
const BROWSER: &str = "Browser";
const CLIPBOARD: &str = "Clipboard";

/// All clones share their values.
#[derive(Clone)]
pub struct Memory {
    path: PathBuf,
    values: Rc<RefCell<glib::KeyFile>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSize {
    pub width: i32,
    pub height: i32,
    pub is_maximized: bool,
}

impl Memory {
    pub fn open(state_dir: &Path) -> Self {
        let path = state_dir.join(FILE);
        let values = glib::KeyFile::new();
        // Without the file, everything has its default.
        let _ = values.load_from_file(&path, glib::KeyFileFlags::NONE);
        Self { path, values: Rc::new(RefCell::new(values)) }
    }

    pub fn window_size(&self) -> Option<WindowSize> {
        let values = self.values.borrow();
        let size = |key| values.integer(WINDOW, key).ok().filter(|size| (1..=20_000).contains(size));
        Some(WindowSize {
            width: size("width")?,
            height: size("height")?,
            is_maximized: values.boolean(WINDOW, "maximized").unwrap_or(false),
        })
    }

    pub fn set_window_size(&self, size: WindowSize) {
        let values = self.values.borrow();
        values.set_integer(WINDOW, "width", size.width);
        values.set_integer(WINDOW, "height", size.height);
        values.set_boolean(WINDOW, "maximized", size.is_maximized);
        self.save(&values);
    }

    /// Whether to explain how downloads get here from the browser.
    pub fn wants_browser_hint(&self) -> bool {
        !self.values.borrow().boolean(BROWSER, "known").unwrap_or(false)
    }

    pub fn forget_browser_hint(&self) {
        let values = self.values.borrow();
        values.set_boolean(BROWSER, "known", true);
        self.save(&values);
    }

    /// The newest download the app knew when it was last open.
    pub fn newest(&self) -> Option<DownloadId> {
        self.values.borrow().uint64(BROWSER, "newest").ok()
    }

    pub fn set_newest(&self, id: DownloadId) {
        let values = self.values.borrow();
        if values.uint64(BROWSER, "newest") != Ok(id) {
            values.set_uint64(BROWSER, "newest", id);
            self.save(&values);
        }
    }

    pub fn offers_clipboard(&self) -> bool {
        self.values.borrow().boolean(CLIPBOARD, "offers-links").unwrap_or(true)
    }

    pub fn set_offers_clipboard(&self, offers: bool) {
        let values = self.values.borrow();
        values.set_boolean(CLIPBOARD, "offers-links", offers);
        self.save(&values);
    }

    /// A hash of what was offered last, because the text itself is nobody's business.
    pub fn last_offer(&self) -> Option<String> {
        self.values.borrow().string(CLIPBOARD, "last").ok().map(Into::into)
    }

    pub fn set_last_offer(&self, hash: &str) {
        let values = self.values.borrow();
        values.set_string(CLIPBOARD, "last", hash);
        self.save(&values);
    }

    fn save(&self, values: &glib::KeyFile) {
        // Not worth a message: at worst the window has its usual size again.
        let _ = values.save_to_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_survives_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let memory = Memory::open(folder.path());
        assert_eq!((memory.window_size(), memory.newest()), (None, None));
        assert!(memory.wants_browser_hint());
        let size = WindowSize { width: 900, height: 700, is_maximized: true };
        memory.set_window_size(size);
        memory.forget_browser_hint();
        memory.set_newest(12);
        assert!(memory.offers_clipboard() && memory.last_offer().is_none());
        memory.clone().set_offers_clipboard(false);
        memory.set_last_offer("abc");
        assert!(!memory.offers_clipboard());

        let memory = Memory::open(folder.path());
        assert_eq!((memory.window_size(), memory.newest()), (Some(size), Some(12)));
        assert!(!memory.wants_browser_hint());
        assert_eq!((memory.offers_clipboard(), memory.last_offer().as_deref()), (false, Some("abc")));
    }

    #[test]
    fn nonsense_and_missing_folders_are_harmless() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join(FILE), "[Window]\nwidth=-5\nheight=abc\n\0").unwrap();
        assert_eq!(Memory::open(folder.path()).window_size(), None);
        let memory = Memory::open(&folder.path().join("missing"));
        memory.set_newest(1);
        assert_eq!(memory.newest(), Some(1));
    }
}
