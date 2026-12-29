//! Changes to a single download: name, folder, link, time, place in the queue, unpacking.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::protocol::{
    AwaitLink, AwaitLinkParams, Id, MoveInQueue, MoveParams, Relocate, RelocateParams, Renew, RenewParams,
    Resume, SetStartAt, StartAtParams, Unpack,
};
use ldm_ipc::types::{DownloadInfo, DownloadState, QueueMove};

use super::Window;
use crate::links::{Offer, is_page, is_web_link};
use crate::times::Moment;
use crate::{folder, links};

impl Window {
    // Name and folder

    pub(super) fn rename(&self, info: &DownloadInfo) {
        let entry = adw::EntryRow::builder().title("Name").activates_default(true).build();
        entry.set_text(&info.filename);
        let dialog = self.question("Rename", "", &entry, "_Rename");
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| dialog.set_response_enabled("go-on", !entry.text().trim().is_empty())
        ));
        // Without the ending, which says what kind of file it is.
        let stem = info.filename.rfind('.').filter(|&dot| dot > 0).unwrap_or(info.filename.len());
        let stem = info.filename[..stem].chars().count() as i32;
        entry.connect_map(move |entry| {
            entry.grab_focus();
            entry.select_region(0, stem);
        });
        let info = info.clone();
        self.when_agreed(&dialog, move |window| {
            let name = entry.text().trim().to_owned();
            if name != info.filename {
                window.relocate(RelocateParams { id: info.id, filename: Some(name), directory: None });
            }
        });
    }

    /// Asks for a folder and moves all of `infos` there. Failed ones go on, because that may have been
    /// the reason.
    pub(super) fn move_to_folder(&self, infos: &[Rc<DownloadInfo>]) {
        let infos = infos.to_vec();
        let Some(first) = infos.first() else { return };
        let current = gio::File::for_path(&first.directory);
        let dialog = gtk::FileDialog::builder()
            .title("Move to a Folder")
            .accept_label("Move Here")
            .initial_folder(&current)
            .build();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Ok(folder) = dialog.select_folder_future(Some(&window)).await else { return };
                let Some(folder) = folder.path() else {
                    return window.show_message("Choose a folder on this computer");
                };
                for info in infos.iter().filter(|info| info.directory != folder) {
                    window.relocate(RelocateParams {
                        id: info.id,
                        filename: None,
                        directory: Some(folder.clone()),
                    });
                }
            }
        ));
    }

    /// To another drive this takes as long as copying does.
    fn relocate(&self, params: RelocateParams) {
        let has_failed = self
            .imp()
            .downloads
            .get(params.id)
            .is_some_and(|info| info.state == DownloadState::Failed && !info.needs_new_link);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let (id, wanted) = (params.id, params.filename.clone());
                let is_move = params.directory.is_some();
                match window.engine().clone().search::<Relocate>(params).await {
                    Ok(info) if is_move => {
                        let folder = folder::display(&info.directory);
                        window.show_message(&format!("“{}” is in “{folder}” now", info.filename));
                        if has_failed {
                            window.send::<Resume>(Id { id });
                        }
                    }
                    // The name was taken, or cannot be one.
                    Ok(info) if wanted.is_some_and(|wanted| wanted != info.filename) => {
                        window.show_message(&format!("It is called “{}” now", info.filename));
                    }
                    Ok(_) => {}
                    Err(problem) => window.show_message(&problem.message),
                }
            }
        ));
    }

    // Links

    /// The browser hands the new link over when the user clicks the download again.
    pub(super) fn get_new_link(&self, info: &DownloadInfo) {
        let Some(page) = info.page.clone().filter(|page| is_page(page)) else {
            return self.enter_new_link(info);
        };
        let id = info.id;
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let engine = window.engine().clone();
                match engine.call::<AwaitLink>(AwaitLinkParams { id, awaits: true }).await {
                    Ok(_) => window.open_in_browser(&page, "the page"),
                    Err(message) => window.show_message(&message),
                }
            }
        ));
    }

    pub(super) fn stop_waiting_for_link(&self, info: &DownloadInfo) {
        self.send::<AwaitLink>(AwaitLinkParams { id: info.id, awaits: false });
    }

    pub(super) fn enter_new_link(&self, info: &DownloadInfo) {
        let entry = adw::EntryRow::builder()
            .title("New Link")
            .input_purpose(gtk::InputPurpose::Url)
            .activates_default(true)
            .build();
        let body = format!("“{}” goes on from there, if the link leads to the same file.", info.filename);
        let dialog = self.question("Enter a New Link", &body, &entry, "_Continue");
        dialog.set_response_enabled("go-on", false);
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| dialog.set_response_enabled("go-on", is_web_link(entry.text().trim()))
        ));
        glib::spawn_future_local(glib::clone!(
            #[weak]
            entry,
            #[weak(rename_to = window)]
            self,
            async move {
                let text = window.clipboard().read_text_future().await.ok().flatten().unwrap_or_default();
                if let Some([link]) = links::only_links(&text).as_deref()
                    && entry.text().is_empty()
                {
                    entry.set_text(link);
                    entry.select_region(0, -1);
                }
            }
        ));
        let id = info.id;
        self.when_agreed(&dialog, move |window| {
            let url = entry.text().trim().to_owned();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                window,
                async move {
                    let renewal = RenewParams { id, url, ..RenewParams::default() };
                    // Asks the server, which may take its time.
                    if let Err(problem) = window.engine().clone().search::<Renew>(renewal).await {
                        window.show_message(&problem.message);
                    }
                }
            ));
        });
    }

    /// For a file that turned out to be a web page.
    pub(super) fn look_for_video(&self, info: &DownloadInfo) {
        let links = vec![info.url.clone()];
        self.open_add_dialog(Offer { links, is_for_video: true, ..Offer::default() });
    }

    // Time and queue

    pub(super) fn choose_start(&self, info: &DownloadInfo) {
        let moment = Moment::new();
        moment.set(info.start_at);
        let rows = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        rows.append(&moment.day);
        rows.append(&moment.time);
        let dialog = self.question("Start Later", &info.filename, &rows, "_Set Time");
        moment.connect_changed(glib::clone!(
            #[weak]
            moment,
            #[weak]
            dialog,
            move || dialog.set_response_enabled("go-on", moment.get().is_some())
        ));
        let id = info.id;
        self.when_agreed(&dialog, move |window| {
            moment.time.update();
            match moment.get() {
                Some(at) => window.send::<SetStartAt>(StartAtParams { id, start_at: Some(at) }),
                None => window.show_message("The time to start has passed already"),
            }
        });
    }

    pub(super) fn move_in_queue(&self, info: &DownloadInfo, to: QueueMove) {
        let id = info.id;
        let name = info.filename.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let result = window.engine().clone().call::<MoveInQueue>(MoveParams { id, to }).await;
                // The list has another order, so nothing else would tell.
                window.show_message(&match result {
                    Ok(_) => match to {
                        QueueMove::First => format!("“{name}” comes first in the queue now"),
                        QueueMove::Earlier => format!("“{name}” starts earlier now"),
                        QueueMove::Later => format!("“{name}” starts later now"),
                        QueueMove::Last => format!("“{name}” comes last in the queue now"),
                    },
                    Err(message) => message,
                });
            }
        ));
    }

    pub(super) fn move_current_in_queue(&self, to: QueueMove) {
        if let [info] = &*self.current()
            && info.state == DownloadState::Queued
        {
            self.move_in_queue(info, to);
        }
    }

    // Archives

    pub(super) fn unpack(&self, info: &DownloadInfo) {
        self.send::<Unpack>(Id { id: info.id });
    }

    pub(super) fn open_unpacked(&self, info: &DownloadInfo) {
        if let Some(folder) = &info.unpacked {
            self.open_in_file_manager(folder);
        }
    }

    // Questions

    fn question(
        &self,
        heading: &str,
        body: &str,
        input: &impl IsA<gtk::Widget>,
        go_on: &str,
    ) -> adw::AlertDialog {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body).filter(|body| !body.is_empty()));
        if input.is::<gtk::ListBox>() {
            dialog.set_extra_child(Some(input));
        } else {
            let rows = gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build();
            rows.append(input);
            dialog.set_extra_child(Some(&rows));
        }
        dialog.add_responses(&[("cancel", "_Cancel"), ("go-on", go_on)]);
        dialog.set_response_appearance("go-on", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("go-on"));
        dialog.set_close_response("cancel");
        dialog
    }

    fn when_agreed(&self, dialog: &adw::AlertDialog, run: impl FnOnce(&Self) + 'static) {
        let dialog = dialog.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if dialog.choose_future(Some(&window)).await == "go-on" {
                    run(&window);
                }
            }
        ));
    }
}
