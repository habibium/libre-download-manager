//! Warns before a drive is full.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::format;

use super::Window;
use crate::folder;
use crate::space::{Shortage, needs, shortage};

/// Other programs fill drives as well, but not from one second to the next.
const INTERVAL: Duration = Duration::from_secs(10);
/// GNOME and KDE each have a program that shows what takes up space.
const DISK_USAGE: [&str; 2] = ["org.gnome.baobab.desktop", "org.kde.filelight.desktop"];

impl Window {
    pub(super) fn check_space(&self) {
        let imp = self.imp();
        let infos = self.visible_infos();
        let needs = needs(infos.iter().map(Rc::as_ref));
        if needs.is_empty() {
            imp.space_checked.set(None);
            return self.show_shortage(None);
        }
        let now = Instant::now();
        imp.space_checked.set(Some(now));
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let shortage = shortage(needs).await;
                // A later question may have been answered first.
                if window.imp().space_checked.get() == Some(now) {
                    window.show_shortage(shortage);
                }
            }
        ));
    }

    pub(super) fn check_space_again(&self) {
        if self.imp().space_checked.get().is_some_and(|checked| checked.elapsed() > INTERVAL) {
            self.check_space();
        }
    }

    fn show_shortage(&self, shortage: Option<Shortage>) {
        let banner = self.imp().space_banner.get().expect("set by build()");
        if let Some(shortage) = &shortage {
            banner.set_title(&format!(
                "The queue needs {} more than there is in “{}”",
                format::size(shortage.missing),
                folder::display(&shortage.folder)
            ));
        }
        banner.set_revealed(shortage.is_some());
    }

    pub(super) fn free_up_space(&self) {
        let context = WidgetExt::display(self).app_launch_context();
        let program = gio::AppInfo::all()
            .into_iter()
            .find(|program| program.id().is_some_and(|id| DISK_USAGE.contains(&id.as_str())));
        if program.is_some_and(|program| program.launch(&[], Some(&context)).is_ok()) {
            return;
        }
        // The trash is where most of it is found.
        gtk::UriLauncher::new("trash:///").launch(Some(self), gio::Cancellable::NONE, |_| {});
        self.show_message("Empty the trash or move large files to another drive");
    }
}
