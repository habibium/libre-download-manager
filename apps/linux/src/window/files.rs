//! Files and folders of downloads, and what helps when one could not be saved.

use adw::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::protocol::{Remove, RemoveDownload};
use ldm_ipc::types::{AddRequest, DownloadInfo};

use super::Window;
use crate::folder;

impl Window {
    pub(super) fn open_file(&self, info: &DownloadInfo) {
        let (file, name) = (gio::File::for_path(info.path()), info.filename.clone());
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if exists(&file).await {
                    let opened = gtk::FileLauncher::new(Some(&file)).launch_future(Some(&window)).await;
                    window.report_launch(&name, opened);
                } else {
                    window.show_message(&format!("“{name}” has been moved or deleted"));
                }
            }
        ));
    }

    /// Selects the file in the file manager. Opens just the folder if the file is gone
    /// or there is no file manager that can select files.
    pub(super) fn show_in_folder(&self, info: &DownloadInfo) {
        let file = gio::File::for_path(info.path());
        let info = info.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let selected = exists(&file).await
                    && gtk::FileLauncher::new(Some(&file))
                        .open_containing_folder_future(Some(&window))
                        .await
                        .is_ok();
                if !selected {
                    window.open_folder(&info);
                }
            }
        ));
    }

    pub(super) fn open_folder(&self, info: &DownloadInfo) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&info.directory)));
        let name = folder::display(&info.directory);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let opened = launcher.launch_future(Some(&window)).await;
                window.report_launch(&name, opened);
            }
        ));
    }

    /// The browser is where the user can sign in or look for a new link.
    pub(super) fn open_page(&self, info: &DownloadInfo) {
        let launcher = gtk::UriLauncher::new(&info.url);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let opened = launcher.launch_future(Some(&window)).await;
                window.report_launch("the page", opened);
            }
        ));
    }

    /// The engine cannot move a download, so this adds it again and drops the failed one.
    pub(super) fn choose_folder(&self, info: &DownloadInfo) {
        let info = info.clone();
        let dialog = gtk::FileDialog::builder().title("Choose a Folder").accept_label("Select").build();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Ok(folder) = dialog.select_folder_future(Some(&window)).await else { return };
                let Some(folder) = folder.path() else {
                    return window.show_message("Choose a folder on this computer");
                };
                let request = AddRequest {
                    directory: Some(folder),
                    filename: Some(info.filename.clone()),
                    speed_limit: info.speed_limit,
                    priority: info.priority,
                    ..AddRequest::new(info.url.as_str())
                };
                let engine = window.engine().clone();
                match engine.add(request).await {
                    Ok(added) => {
                        window.added(added.id);
                        window.reveal(added.id);
                        window.send::<RemoveDownload>(Remove { id: info.id, delete_file: false });
                    }
                    Err(problem) => window.show_message(&problem.message),
                }
            }
        ));
    }

    fn report_launch(&self, name: &str, result: Result<(), glib::Error>) {
        if let Err(mut error) = result
            && !error.matches(gtk::DialogError::Dismissed)
        {
            gio::DBusError::strip_remote_error(&mut error);
            self.show_message(&format!("Cannot open “{name}”: {}", error.message()));
        }
    }
}

async fn exists(file: &gio::File) -> bool {
    let query = file.query_info_future(
        gio::FILE_ATTRIBUTE_STANDARD_TYPE,
        gio::FileQueryInfoFlags::NONE,
        glib::Priority::DEFAULT,
    );
    query.await.is_ok()
}
