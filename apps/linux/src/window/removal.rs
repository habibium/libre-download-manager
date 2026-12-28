//! Removing with a way back. What is removed disappears at once, but the engine only hears about it when
//! the time to undo is over.

use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::protocol::{Cancel, Id, Pause, Remove, RemoveDownload, Resume, SetStartAt, StartAtParams};
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState};

use super::Window;

/// In seconds.
const TIME_TO_UNDO: u32 = 7;

pub struct Removal {
    ids: Vec<DownloadId>,
    index: HashSet<DownloadId>,
    /// Were running or waiting, and do that again after an undo.
    paused: Vec<Rc<DownloadInfo>>,
    /// Goes to the trash with it.
    file: Option<gio::File>,
    toast: adw::Toast,
}

impl Removal {
    pub fn contains(&self, id: DownloadId) -> bool {
        self.index.contains(&id)
    }
}

impl Window {
    pub(super) fn remove(&self, infos: &[Rc<DownloadInfo>]) {
        let Some(first) = infos.first() else { return };
        let title = match infos.len() {
            1 => format!("“{}” removed", first.filename),
            count => format!("{count} downloads removed"),
        };
        self.hide(infos, None, &title);
    }

    /// The file comes back with "Undo", and later from the trash of the system.
    pub(super) fn trash(&self, info: &Rc<DownloadInfo>) {
        let info = info.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let file = gio::File::for_path(info.path());
                match can_trash(&file).await {
                    Some(true) => {
                        let title = format!("“{}” moved to the trash", info.filename);
                        window.hide(&[info], Some(file), &title);
                    }
                    Some(false) => window.delete_for_good(&info),
                    None => {
                        window
                            .show_message(&format!("“{}” has been moved or deleted already", info.filename));
                    }
                }
            }
        ));
    }

    fn hide(&self, infos: &[Rc<DownloadInfo>], file: Option<gio::File>, title: &str) {
        self.commit_removal();
        let paused: Vec<Rc<DownloadInfo>> = infos
            .iter()
            .filter(|info| info.state.can_pause() && info.state != DownloadState::Seeding)
            .cloned()
            .collect();
        for info in &paused {
            self.send::<Pause>(Id { id: info.id });
        }
        let toast = adw::Toast::builder()
            .title(title)
            .use_markup(false)
            .button_label("_Undo")
            .timeout(TIME_TO_UNDO)
            .priority(adw::ToastPriority::High)
            .build();
        toast.connect_button_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.undo_removal()
        ));
        toast.connect_dismissed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |toast| {
                let is_current = window.imp().removal.borrow().as_ref().is_some_and(|it| it.toast == *toast);
                if is_current {
                    window.commit_removal();
                }
            }
        ));
        let ids: Vec<DownloadId> = infos.iter().map(|info| info.id).collect();
        let index = ids.iter().copied().collect();
        self.imp().removal.replace(Some(Removal { ids, index, paused, file, toast: toast.clone() }));
        self.stop_selecting();
        self.close_pane_of_removed();
        self.refilter();
        self.imp().toasts.add_toast(toast);
    }

    pub(super) fn undo_removal(&self) {
        let Some(removal) = self.imp().removal.take() else { return };
        for info in removal.paused {
            match info.state {
                DownloadState::Queued => self.queue_again(&info),
                _ => self.send::<Resume>(Id { id: info.id }),
            }
        }
        removal.toast.dismiss();
        self.refilter();
    }

    /// With the time it had. "Resume" would start it right now, also outside of the hours, and the engine takes
    /// what is paused back into the queue only with a time that is still to come.
    fn queue_again(&self, info: &DownloadInfo) {
        let soon = glib::real_time() as u64 / 1_000_000 + 60;
        let (id, times) = (info.id, [Some(soon), info.start_at]);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let engine = window.engine().clone();
                for start_at in times {
                    if let Err(message) = engine.call::<SetStartAt>(StartAtParams { id, start_at }).await {
                        return window.show_message(&message);
                    }
                }
            }
        ));
    }

    /// Makes the last removal final. Does not wait for the engine, so it also works while the app exits.
    pub(super) fn commit_removal(&self) {
        let Some(removal) = self.imp().removal.take() else { return };
        for &id in &removal.ids {
            // Otherwise they would come back until the engine has confirmed.
            self.imp().downloads.remove(id);
        }
        for &id in &removal.ids {
            self.engine().post::<RemoveDownload>(Remove { id, delete_file: false });
        }
        if let Some(file) = removal.file
            && let Err(error) = file.trash(gio::Cancellable::NONE)
        {
            self.show_message(&format!("Cannot move the file to the trash: {}", error.message()));
        }
        removal.toast.dismiss();
    }

    /// Some drives have no trash.
    fn delete_for_good(&self, info: &DownloadInfo) {
        let id = info.id;
        self.confirm(
            "Delete File for Good?",
            &format!(
                "There is no trash on the drive of “{}”, so “{}” cannot be brought back.",
                crate::folder::display(&info.directory),
                info.filename,
            ),
            ("_Keep", "_Delete"),
            move |window| window.send::<RemoveDownload>(Remove { id, delete_file: true }),
        );
    }

    pub(super) fn clear_finished(&self) {
        let finished: Vec<_> =
            self.visible_infos().into_iter().filter(|info| info.state.is_finished()).collect();
        self.remove(&finished);
    }

    pub(super) fn cancel(&self, info: &DownloadInfo) {
        let id = info.id;
        let run = move |window: &Self| window.send::<Cancel>(Id { id });
        if info.downloaded == 0 {
            return run(self);
        }
        self.confirm(
            "Cancel Download?",
            &format!("The part of “{}” downloaded so far will be deleted.", info.filename),
            ("_Keep", "_Cancel Download"),
            run,
        );
    }

    /// For a file that has changed on the server.
    pub(super) fn start_over(&self, info: &DownloadInfo) {
        let id = info.id;
        if info.downloaded == 0 {
            return self.send::<Resume>(Id { id });
        }
        self.confirm(
            "Start Over?",
            &format!("The part of “{}” downloaded so far will be deleted.", info.filename),
            ("_Keep", "_Start Over"),
            move |window| {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    window,
                    async move {
                        let engine = window.engine().clone();
                        let result = match engine.call::<Cancel>(Id { id }).await {
                            Ok(_) => engine.call::<Resume>(Id { id }).await,
                            error => error,
                        };
                        if let Err(message) = result {
                            window.show_message(&message);
                        }
                    }
                ));
            },
        );
    }

    fn confirm(
        &self,
        heading: &str,
        body: &str,
        (keep, go_on): (&str, &str),
        run: impl FnOnce(&Self) + 'static,
    ) {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_responses(&[("keep", keep), ("go-on", go_on)]);
        dialog.set_response_appearance("go-on", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("keep"));
        dialog.set_close_response("keep");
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

/// `None` if there is no such file.
async fn can_trash(file: &gio::File) -> Option<bool> {
    let query = file.query_info_future(
        gio::FILE_ATTRIBUTE_ACCESS_CAN_TRASH,
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        glib::Priority::DEFAULT,
    );
    Some(query.await.ok()?.boolean(gio::FILE_ATTRIBUTE_ACCESS_CAN_TRASH))
}
