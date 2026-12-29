//! The list of downloads, newest first.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::{DownloadId, DownloadInfo};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Download {
        pub(super) info: RefCell<Option<Rc<DownloadInfo>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Download {
        const NAME: &'static str = "LdmDownload";
        type Type = super::Download;
    }

    impl ObjectImpl for Download {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }
}

glib::wrapper! {
    pub struct Download(ObjectSubclass<imp::Download>);
}

impl Download {
    fn new(info: DownloadInfo) -> Self {
        let download: Self = glib::Object::new();
        download.imp().info.replace(Some(Rc::new(info)));
        download
    }

    pub fn info(&self) -> Rc<DownloadInfo> {
        self.imp().info.borrow().clone().expect("set by new()")
    }

    fn set_info(&self, info: DownloadInfo) {
        if *self.info() != info {
            self.imp().info.replace(Some(Rc::new(info)));
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    pub fn connect_changed(&self, f: impl Fn(&Self) + 'static) -> glib::SignalHandlerId {
        self.connect_closure("changed", false, glib::closure_local!(move |download: Self| f(&download)))
    }
}

pub struct Downloads {
    store: gio::ListStore,
    by_id: RefCell<HashMap<DownloadId, Download>>,
}

impl Default for Downloads {
    fn default() -> Self {
        Self { store: gio::ListStore::new::<Download>(), by_id: RefCell::default() }
    }
}

impl Downloads {
    pub fn store(&self) -> &gio::ListStore {
        &self.store
    }

    pub fn is_empty(&self) -> bool {
        self.store.n_items() == 0
    }

    pub fn get(&self, id: DownloadId) -> Option<Rc<DownloadInfo>> {
        self.by_id.borrow().get(&id).map(Download::info)
    }

    pub fn object(&self, id: DownloadId) -> Option<Download> {
        self.by_id.borrow().get(&id).cloned()
    }

    /// Newest first.
    pub fn infos(&self) -> impl Iterator<Item = Rc<DownloadInfo>> {
        (0..self.store.n_items()).map(|position| self.at(position).info())
    }

    /// Whether `info` differs from the known entry in nothing that moves it between
    /// filters or changes what can be done with it.
    pub fn is_mere_progress(&self, info: &DownloadInfo) -> bool {
        self.get(info.id).is_some_and(|known| {
            known.state == info.state
                && known.filename == info.filename
                && known.directory == info.directory
                && known.category == info.category
                && known.priority == info.priority
                && known.total == info.total
                && known.error == info.error
                && known.start_at == info.start_at
                && known.unpacked == info.unpacked
                && (known.needs_new_link, known.awaits_link, known.is_page)
                    == (info.needs_new_link, info.awaits_link, info.is_page)
        })
    }

    pub fn upsert(&self, info: DownloadInfo) {
        let known = self.by_id.borrow().get(&info.id).cloned();
        match known {
            Some(download) => download.set_info(info),
            None => {
                let id = info.id;
                let position = self.ids().take_while(|&other| other > id).count() as u32;
                let download = Download::new(info);
                self.by_id.borrow_mut().insert(id, download.clone());
                self.store.insert(position, &download);
            }
        }
    }

    pub fn remove(&self, id: DownloadId) {
        let Some(download) = self.by_id.borrow_mut().remove(&id) else { return };
        if let Some(position) = self.store.find(&download) {
            self.store.remove(position);
        }
    }

    /// Takes a snapshot, oldest first. Entries that stay keep their object, so
    /// that the view keeps its rows, focus and scroll position.
    pub fn replace_all(&self, snapshot: Vec<DownloadInfo>) {
        let wanted: HashSet<DownloadId> = snapshot.iter().map(|info| info.id).collect();
        self.by_id.borrow_mut().retain(|id, _| wanted.contains(id));
        for position in (0..self.store.n_items()).rev() {
            if !wanted.contains(&self.at(position).info().id) {
                self.store.remove(position);
            }
        }
        if self.is_empty() {
            let downloads: Vec<Download> = snapshot.into_iter().rev().map(Download::new).collect();
            self.by_id
                .replace(downloads.iter().map(|download| (download.info().id, download.clone())).collect());
            self.store.extend_from_slice(&downloads);
            return;
        }
        for info in snapshot {
            self.upsert(info);
        }
    }

    fn at(&self, position: u32) -> Download {
        self.store.item(position).and_downcast().expect("position is in range")
    }

    fn ids(&self) -> impl Iterator<Item = DownloadId> {
        self.infos().map(|info| info.id)
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::Cell;

    use ldm_ipc::types::DownloadState::{self, *};

    use super::*;

    pub fn info(id: DownloadId, state: DownloadState) -> DownloadInfo {
        DownloadInfo {
            id,
            url: format!("https://example.com/{id}"),
            filename: format!("{id}.iso"),
            directory: "/downloads".into(),
            state,
            total: Some(100),
            ..DownloadInfo::default()
        }
    }

    fn ids(downloads: &Downloads) -> Vec<DownloadId> {
        downloads.ids().collect()
    }

    fn count_changes(downloads: &Downloads) -> Rc<Cell<u32>> {
        let changes = Rc::new(Cell::new(0));
        let counter = changes.clone();
        downloads.store().connect_items_changed(move |_, _, _, _| counter.set(counter.get() + 1));
        changes
    }

    #[test]
    fn a_snapshot_is_shown_newest_first() {
        let downloads = Downloads::default();
        let changes = count_changes(&downloads);
        downloads.replace_all((1..=300).map(|id| info(id, Paused)).collect());
        assert_eq!(ids(&downloads), (1..=300).rev().collect::<Vec<_>>());
        assert_eq!(changes.get(), 1);
        assert_eq!(downloads.get(300).unwrap().filename, "300.iso");
    }

    #[test]
    fn updates_do_not_touch_the_list() {
        let downloads = Downloads::default();
        downloads.replace_all(vec![info(1, Queued), info(2, Queued)]);
        let object = downloads.at(1);
        let list_changes = count_changes(&downloads);
        let row_changes = Rc::new(Cell::new(0));
        let counter = row_changes.clone();
        object.connect_changed(move |_| counter.set(counter.get() + 1));

        downloads.upsert(info(1, Downloading));
        downloads.upsert(info(1, Downloading));

        assert_eq!(object.info().state, Downloading);
        assert_eq!((list_changes.get(), row_changes.get()), (0, 1));
    }

    #[test]
    fn new_downloads_appear_on_top() {
        let downloads = Downloads::default();
        downloads.replace_all(vec![info(1, Completed), info(4, Queued)]);
        downloads.upsert(info(5, Queued));
        downloads.upsert(info(2, Queued));
        assert_eq!(ids(&downloads), [5, 4, 2, 1]);
    }

    #[test]
    fn removing_an_unknown_download_is_harmless() {
        let downloads = Downloads::default();
        downloads.replace_all(vec![info(1, Queued), info(2, Queued)]);
        downloads.remove(9);
        downloads.remove(1);
        assert_eq!(ids(&downloads), [2]);
        assert!(downloads.get(1).is_none());
    }

    #[test]
    fn a_new_snapshot_keeps_surviving_entries() {
        let downloads = Downloads::default();
        downloads.replace_all((1..=5).map(|id| info(id, Downloading)).collect());
        let survivor = downloads.at(2);
        assert_eq!(survivor.info().id, 3);

        downloads.replace_all(vec![info(1, Paused), info(3, Completed), info(6, Queued), info(7, Queued)]);

        assert_eq!(ids(&downloads), [7, 6, 3, 1]);
        assert_eq!(downloads.at(2), survivor);
        assert_eq!(survivor.info().state, Completed);
        assert!(downloads.get(2).is_none());
    }

    #[test]
    fn a_snapshot_can_empty_the_list() {
        let downloads = Downloads::default();
        downloads.replace_all(vec![info(1, Queued)]);
        downloads.replace_all(Vec::new());
        assert!(downloads.is_empty());
        assert!(downloads.get(1).is_none());
    }

    #[test]
    fn progress_is_told_apart_from_state_changes() {
        let downloads = Downloads::default();
        downloads.replace_all(vec![info(1, Downloading)]);
        let progress = DownloadInfo { downloaded: 50, ..info(1, Downloading) };
        assert!(downloads.is_mere_progress(&progress));
        assert!(!downloads.is_mere_progress(&info(1, Completed)));
        assert!(!downloads.is_mere_progress(&DownloadInfo { awaits_link: true, ..progress.clone() }));
        assert!(!downloads.is_mere_progress(&DownloadInfo { filename: "b".into(), ..progress }));
        assert!(!downloads.is_mere_progress(&info(2, Downloading)));
    }
}
