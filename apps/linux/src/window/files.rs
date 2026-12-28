//! Opens files and folders of downloads, and the pages they come from.

use std::path::Path;

use adw::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::DownloadInfo;

use super::Window;
use crate::advice::page_of;
use crate::folder;

impl Window {
    pub(super) fn open_file(&self, info: &DownloadInfo) {
        let (file, name) = (gio::File::for_path(info.path()), info.filename.clone());
        let unpacked = info.unpacked.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if exists(&file).await {
                    let opened = gtk::FileLauncher::new(Some(&file)).launch_future(Some(&window)).await;
                    window.report_launch(&name, opened);
                } else if let Some(folder) = unpacked {
                    // The archive itself may be deleted by then.
                    window.open_in_file_manager(&folder);
                } else {
                    window.show_message(&format!("“{name}” has been moved or deleted"));
                }
            }
        ));
    }

    /// Selects the file in the file manager. Opens just the folder if the file is gone
    /// or there is no file manager that can select files.
    pub(super) fn show_in_folder(&self, info: &DownloadInfo) {
        let (file, unpacked) = (info.path(), info.unpacked.clone());
        let info = info.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let archive = gio::File::for_path(file);
                let file = match unpacked {
                    Some(folder) if !exists(&archive).await => gio::File::for_path(folder),
                    _ => archive,
                };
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
        self.open_in_file_manager(&info.directory);
    }

    pub(super) fn open_in_file_manager(&self, path: &Path) {
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        let name = folder::display(path);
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
        if let Some(page) = page_of(info) {
            self.open_in_browser(page, "the page");
        }
    }

    pub(super) fn open_in_browser(&self, address: &str, name: &str) {
        let (launcher, name) = (gtk::UriLauncher::new(address), name.to_owned());
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let opened = launcher.launch_future(Some(&window)).await;
                window.report_launch(&name, opened);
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
