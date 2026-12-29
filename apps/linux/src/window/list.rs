//! The list with its filter and search.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState};

use super::Window;
use crate::model::Download;
use crate::row::DownloadRow;
use crate::widgets::shortcuts;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Active,
    Finished,
}

impl Filter {
    fn from_name(name: &str) -> Self {
        match name {
            "active" => Self::Active,
            "finished" => Self::Finished,
            _ => Self::All,
        }
    }

    fn accepts(self, state: DownloadState) -> bool {
        match self {
            Self::All => true,
            Self::Active => !state.is_finished(),
            Self::Finished => state.is_finished(),
        }
    }
}

impl Window {
    pub(super) fn build_list(&self) -> gtk::ListView {
        let imp = self.imp();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |item| {
                let info = item.downcast_ref::<Download>().expect("the store holds downloads").info();
                window.accepts(&info)
            }
        ));
        let visible = gtk::FilterListModel::new(Some(imp.downloads.store().clone()), Some(filter.clone()));
        let selection = gtk::MultiSelection::new(Some(visible));
        selection.connect_selection_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, _, _| window.selection_changed()
        ));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                let row = DownloadRow::default();
                window.bind_property("selecting", &row, "selecting").sync_create().build();
                row.follow_selection(item);
                item.set_child(Some(&row));
            }
        ));
        factory.connect_bind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            let download = item.item().and_downcast::<Download>().expect("the store holds downloads");
            item.child().and_downcast::<DownloadRow>().expect("set in setup").bind(&download, item);
        });
        factory.connect_unbind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            item.child().and_downcast::<DownloadRow>().expect("set in setup").unbind();
        });

        let list = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .css_classes(["navigation-sidebar", "downloads"])
            .build();
        list.update_property(&[gtk::accessible::Property::Label("Downloads")]);
        list.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, position| {
                if let Some(download) = window.download_at(position).filter(|_| !window.selecting()) {
                    window.open_details(download.info().id);
                }
            }
        ));
        list.add_controller(shortcuts(
            gtk::ShortcutScope::Local,
            &[("Menu", "win.current-menu"), ("<Shift>F10", "win.current-menu")],
        ));

        let _ = imp.filter.set(filter);
        let _ = imp.selection.set(selection);
        let _ = imp.list.set(list.clone());
        list
    }

    fn accepts(&self, info: &DownloadInfo) -> bool {
        let imp = self.imp();
        let search = imp.search.borrow();
        let is_removed = imp.removal.borrow().as_ref().is_some_and(|removal| removal.contains(info.id));
        !is_removed
            && imp.filter_choice.get().accepts(info.state)
            && imp.category.borrow().as_ref().is_none_or(|category| info.category.as_ref() == Some(category))
            && (search.is_empty() || info.filename.to_lowercase().contains(search.as_str()))
    }

    pub(super) fn selection(&self) -> &gtk::MultiSelection {
        self.imp().selection.get().expect("set by build_list()")
    }

    pub(super) fn download_at(&self, position: u32) -> Option<Download> {
        self.selection().item(position).and_downcast()
    }

    pub(super) fn position_of(&self, id: DownloadId) -> Option<u32> {
        (0..self.selection().n_items())
            .find(|&position| self.download_at(position).is_some_and(|download| download.info().id == id))
    }

    pub(super) fn set_filter(&self, name: &str) {
        self.imp().filter_choice.set(Filter::from_name(name));
        self.refilter();
    }

    pub(super) fn refilter(&self) {
        self.imp().filter.get().unwrap().changed(gtk::FilterChange::Different);
        self.refresh();
    }

    pub(super) fn describe_no_match(&self) {
        let imp = self.imp();
        let (icon, title, description) = match imp.filter_choice.get() {
            _ if !imp.search.borrow().is_empty() => {
                ("system-search-symbolic", "No Results Found", "Try a different search or show all downloads")
            }
            Filter::Active => {
                ("folder-download-symbolic", "Nothing Is Running", "Add a link, or resume a paused download")
            }
            _ => (
                "folder-download-symbolic",
                "Nothing Finished Yet",
                "Finished and failed downloads are listed here until you clear them",
            ),
        };
        let (icon, title, description) = match imp.category.borrow().is_some() {
            true if imp.search.borrow().is_empty() => {
                (icon, "Nothing of This Kind", "Show all kinds of files, or look at all downloads")
            }
            _ => (icon, title, description),
        };
        imp.no_match_page.set_icon_name(Some(icon));
        imp.no_match_page.set_title(title);
        imp.no_match_page.set_description(Some(description));
    }

    /// Brings a download that was just added on screen. Its event comes over another
    /// connection than the answer to `download.add`, so it may not be in the list yet.
    pub fn reveal(&self, id: DownloadId) {
        let imp = self.imp();
        imp.search_bar.set_search_mode(false);
        if imp.filter_choice.get() == Filter::Finished {
            imp.filter_toggles.set_active_name(Some("all"));
        }
        if imp.category.take().is_some() {
            self.refilter();
        }
        imp.to_reveal.set(Some(id));
        self.reveal_added();
    }

    pub(super) fn reveal_added(&self) {
        let imp = self.imp();
        let Some(id) = imp.to_reveal.get() else { return };
        if let Some(position) = self.position_of(id) {
            imp.to_reveal.set(None);
            self.list().scroll_to(position, gtk::ListScrollFlags::NONE, None);
        }
    }

    pub(super) fn focused_row(&self) -> Option<DownloadRow> {
        self.list().focus_child()?.first_child().and_downcast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_download_is_either_active_or_finished() {
        use DownloadState::*;
        for state in [
            Queued,
            Connecting,
            Downloading,
            Retrying,
            Checking,
            Processing,
            Paused,
            Seeding,
            Completed,
            Failed,
            Cancelled,
        ] {
            assert!(Filter::All.accepts(state));
            assert_ne!(Filter::Active.accepts(state), Filter::Finished.accepts(state));
        }
    }
}
