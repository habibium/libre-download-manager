//! Details of a download or the statistics, beside the list or in its place.

use adw::prelude::*;
use adw::subclass::prelude::*;
use ldm_ipc::types::DownloadId;

use super::Window;
use super::layout::Room;
use crate::details::DetailsPage;
use crate::statistics::StatisticsPage;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pane {
    Details(DownloadId),
    Statistics,
}

impl Window {
    pub(super) fn open_details(&self, id: DownloadId) {
        let imp = self.imp();
        let Some(download) = imp.downloads.object(id) else { return };
        // Made when it is needed for the first time, because many people never open it.
        let page = imp.details.get_or_init(|| DetailsPage::new(self.engine()));
        let limit = imp.settings.borrow().as_ref().map_or(0, |settings| settings.speed_limit);
        page.set_limit_of_all(limit);
        page.show(&download);
        if imp.split.content().as_ref() != Some(page.upcast_ref()) {
            imp.split.set_content(Some(page));
        }
        self.open_pane(Pane::Details(id));
        if imp.room.get() == Room::Wide {
            self.highlight(Some(id));
        }
    }

    pub(super) fn open_statistics(&self) {
        let imp = self.imp();
        if imp.pane.get() == Some(Pane::Statistics) && self.is_split() {
            return self.close_pane();
        }
        let page = imp.statistics.get_or_init(StatisticsPage::default);
        if imp.split.content().as_ref() != Some(page.upcast_ref()) {
            imp.split.set_content(Some(page));
        }
        self.open_pane(Pane::Statistics);
        self.highlight(None);
        self.show_stats();
        self.ask_for_stats();
    }

    fn open_pane(&self, pane: Pane) {
        self.imp().pane.set(Some(pane));
        self.arrange();
        self.place_buttons();
    }

    pub(super) fn close_pane(&self) {
        let imp = self.imp();
        let Some(pane) = imp.pane.take() else { return };
        self.arrange();
        self.place_buttons();
        if !self.selecting() {
            self.highlight(None);
        }
        if let Pane::Details(id) = pane {
            // Where the keyboard was before.
            if let Some(position) = self.position_of(id) {
                self.list().scroll_to(position, gtk::ListScrollFlags::FOCUS, None);
            }
        }
    }

    pub(super) fn close_pane_of_removed(&self) {
        let imp = self.imp();
        let Some(Pane::Details(id)) = imp.pane.get() else { return };
        let is_removed = imp.removal.borrow().as_ref().is_some_and(|removal| removal.contains(id));
        if is_removed || imp.downloads.get(id).is_none() {
            self.close_pane();
            if let Some(details) = imp.details.get() {
                details.clear();
            }
        }
    }

    /// Selects the row of the download that the pane shows.
    fn highlight(&self, id: Option<DownloadId>) {
        match id.and_then(|id| self.position_of(id)) {
            Some(position) if !self.selection().is_selected(position) => {
                self.selection().select_item(position, true);
            }
            Some(_) => {}
            None => {
                self.selection().unselect_all();
            }
        }
    }
}
