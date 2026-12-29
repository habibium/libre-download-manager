//! What the engine tells.

use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use async_channel::Receiver;
use gtk::glib;
use ldm_ipc::Notification;
use ldm_ipc::protocol::{Empty, GetStats};
use ldm_ipc::types::{DownloadId, EngineEvent, Settings, Snapshot};

use super::Window;
use super::pane::Pane;
use crate::engine::Message;

/// GTK draws the whole window whenever something in it changes, so everything that moves by itself is
/// drawn together: progress, the total speed and the charts.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
/// Starting the engine usually takes less, and then a spinner would only flash.
const SPINNER_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Connection {
    /// No answer yet, and none refused either.
    #[default]
    Starting,
    Connected,
    Lost,
}

impl Window {
    pub(super) fn listen(&self, messages: Receiver<Message>) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                while let Ok(message) = messages.recv().await {
                    window.receive(message);
                }
            }
        ));
        glib::timeout_add_local_once(
            SPINNER_DELAY,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move || {
                    window.imp().slow_start.set(true);
                    window.refresh();
                }
            ),
        );
    }

    fn receive(&self, message: Message) {
        match message {
            Message::Notification(notification) => self.receive_notification(*notification),
            Message::Lost(error) => {
                self.disconnected("Cannot Reach the Download Engine", &error, "_Try Again");
            }
            Message::Stopped => {
                self.disconnected(
                    "Download Engine Stopped",
                    "The download engine was stopped",
                    "_Start Again",
                );
            }
        }
    }

    fn disconnected(&self, title: &str, details: &str, action: &str) {
        let imp = self.imp();
        let banner = imp.banner.get().unwrap();
        banner.set_title(details);
        banner.set_button_label(Some(action));
        imp.failed_page.set_title(title);
        imp.failed_page.set_description(Some(&glib::markup_escape_text(details)));
        imp.retry_button.set_label(action);
        imp.connection.set(Connection::Lost);
        self.refresh();
    }

    fn receive_notification(&self, notification: Notification) {
        let imp = self.imp();
        match notification {
            Notification::Snapshot(Snapshot { downloads, settings, status }) => {
                imp.progress.borrow_mut().clear();
                self.notice_newest(downloads.iter().map(|info| info.id).max());
                imp.downloads.replace_all(downloads);
                imp.connection.set(Connection::Connected);
                self.settings_changed(settings);
                self.status_changed(status);
                self.refilter();
                self.close_pane_of_removed();
                if let Some(offer) = imp.waiting.take() {
                    self.open_add_dialog(offer);
                } else {
                    self.look_at_clipboard();
                }
            }
            Notification::Event(event) => self.receive_event(event),
            // Arrives as `Message::Stopped`.
            Notification::Shutdown => {}
        }
    }

    fn receive_event(&self, event: EngineEvent) {
        let imp = self.imp();
        match event {
            EngineEvent::Updated(info) if imp.downloads.is_mere_progress(&info) => {
                imp.progress.borrow_mut().insert(info.id, info);
                self.schedule_progress();
            }
            // The rest of what happened to one that was just removed here.
            EngineEvent::Updated(info) if imp.downloads.get(info.id).is_none() => {}
            EngineEvent::Added(info) | EngineEvent::Updated(info) => {
                imp.progress.borrow_mut().remove(&info.id);
                let id = info.id;
                let is_new = imp.downloads.get(id).is_none();
                imp.downloads.upsert(info);
                if is_new {
                    self.download_appeared(id);
                }
                self.refilter_soon();
            }
            EngineEvent::Removed(id) => {
                imp.progress.borrow_mut().remove(&id);
                imp.downloads.remove(id);
                self.close_pane_of_removed();
                self.refilter_soon();
            }
            EngineEvent::Settings(settings) => self.settings_changed(settings),
            EngineEvent::Status(status) => {
                self.status_changed(status);
                self.show_limit();
            }
        }
    }

    /// Many downloads often change together, and each time everything is looked through.
    fn refilter_soon(&self) {
        if self.imp().refilter_scheduled.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move || {
                window.imp().refilter_scheduled.set(false);
                window.refilter();
                window.reveal_added();
            }
        ));
    }

    /// Has [`Self::draw_progress`] called soon, but not more often than necessary.
    pub fn schedule_progress(&self) {
        if self.imp().progress_scheduled.replace(true) {
            return;
        }
        glib::timeout_add_local_once(
            PROGRESS_INTERVAL,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move || {
                    window.imp().progress_scheduled.set(false);
                    window.draw_progress();
                }
            ),
        );
    }

    pub(super) fn draw_progress(&self) {
        // Nobody sees it. The latest state is drawn once the window is visible again.
        if self.is_suspended() {
            return;
        }
        let imp = self.imp();
        for (_, info) in imp.progress.take() {
            imp.downloads.upsert(info);
        }
        if imp.has_new_stats.replace(false) {
            self.show_stats();
        }
        if let Some(details) = imp.details.get() {
            details.draw();
        }
    }

    fn settings_changed(&self, settings: Settings) {
        let imp = self.imp();
        if let Some(preferences) = imp.preferences.upgrade() {
            preferences.settings_changed(&settings);
        }
        self.set_action_state("slow-mode", &settings.slow_now.to_variant());
        imp.settings.replace(Some(settings));
        self.show_limit();
        self.show_category();
        self.show_plans();
    }

    fn show_limit(&self) {
        if let Some(details) = self.imp().details.get() {
            details.set_limit_of_all(self.limit_of_all());
        }
    }

    // Statistics are not part of the events, so somebody has to ask.

    /// The answer serves the top of the list as well as the statistics.
    pub(super) fn ask_for_stats(&self) {
        let imp = self.imp();
        self.check_space_again();
        let is_needed = imp.total_revealer.reveals_child() || imp.pane.get() == Some(Pane::Statistics);
        if !is_needed
            || imp.connection.get() != Connection::Connected
            || imp.is_asking_for_stats.replace(true)
        {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let answer = window.engine().clone().ask::<GetStats>(Empty {}).await;
                window.imp().is_asking_for_stats.set(false);
                if let Ok(stats) = answer {
                    window.imp().stats.replace(stats);
                    window.imp().has_new_stats.set(true);
                    window.schedule_progress();
                }
            }
        ));
    }

    pub(super) fn show_stats(&self) {
        let imp = self.imp();
        let (stats, queue) = (imp.stats.borrow(), self.queue());
        if imp.total_revealer.reveals_child() {
            imp.total.show(&stats, &queue);
        }
        if let Some(page) = imp.statistics.get().filter(|_| imp.pane.get() == Some(Pane::Statistics)) {
            page.show(&stats, &queue);
        }
    }

    /// At the top of the list while something runs.
    pub(super) fn show_total(&self) {
        let imp = self.imp();
        let is_busy = imp.connection.get() == Connection::Connected && self.queue().is_busy();
        if is_busy != imp.total_revealer.reveals_child() {
            imp.total_revealer.set_reveal_child(is_busy);
            self.show_stats();
            self.ask_for_stats();
        }
    }

    // Downloads from outside

    /// Something else than this app has added a download, so the user knows a way to do that.
    fn download_appeared(&self, id: DownloadId) {
        if self.imp().add_dialog.upgrade().is_none() && !self.imp().own.borrow().contains(&id) {
            self.forget_browser_hint();
        }
        self.memory().set_newest(id);
    }

    fn notice_newest(&self, newest: Option<DownloadId>) {
        let known = self.memory().newest();
        let newest = newest.unwrap_or(0);
        if known.is_some_and(|known| newest > known) {
            self.forget_browser_hint();
        }
        self.memory().set_newest(newest.max(known.unwrap_or(0)));
    }

    pub(super) fn forget_browser_hint(&self) {
        if self.memory().wants_browser_hint() {
            self.memory().forget_browser_hint();
            self.show_browser_hint(false);
        }
    }

    /// Call when this app has added a download.
    pub fn added(&self, id: DownloadId) {
        self.imp().own.borrow_mut().insert(id);
    }
}
