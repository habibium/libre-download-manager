use std::path::PathBuf;

use adw::prelude::*;
use gtk::glib;

use super::{PreferencesDialog, categories, group, page as make_page};
use crate::folder;

pub fn page(dialog: &PreferencesDialog) -> adw::PreferencesPage {
    let download_folder = folder::row(
        "Download Folder",
        glib::clone!(
            #[weak]
            dialog,
            move |folder: Result<PathBuf, &str>| match folder {
                Ok(folder) => dialog.change(|patch| patch.download_dir = Some(folder)),
                Err(message) => dialog.show_error(message),
            }
        ),
    );
    dialog.on_load(glib::clone!(
        #[weak]
        download_folder,
        move |settings| download_folder.set_subtitle(&folder::display(&settings.download_dir))
    ));
    let sort = dialog.switch(
        "Sort Into Folders",
        "Each kind of file gets a folder of its own there",
        |settings| settings.sort_into_folders,
        |patch, sorts| patch.sort_into_folders = Some(sorts),
    );
    let categories = adw::ActionRow::builder().title("Categories").activatable(true).build();
    categories.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    categories.connect_activated(glib::clone!(
        #[weak]
        dialog,
        move |_| categories::open(&dialog)
    ));
    dialog.on_load(glib::clone!(
        #[weak]
        categories,
        move |settings| {
            let names: Vec<&str> =
                settings.categories.iter().map(|category| category.name.as_str()).collect();
            categories.set_subtitle(&glib::markup_escape_text(&names.join(", ")));
        }
    ));

    let start = dialog.switch(
        "Start at Login",
        "Unfinished and planned downloads go on without this window",
        |settings| settings.start_at_login,
        |patch, starts| patch.start_at_login = Some(starts),
    );
    let clipboard = adw::SwitchRow::builder()
        .title("Offer Copied Links")
        .subtitle("When you come back to the window with a link in the clipboard")
        .active(dialog.memory().offers_clipboard())
        .build();
    let memory = dialog.memory().clone();
    clipboard.connect_active_notify(move |row| memory.set_offers_clipboard(row.is_active()));

    make_page(&[
        &group(
            "Folders",
            "",
            &[download_folder.upcast_ref(), sort.upcast_ref(), categories.upcast_ref()],
        ),
        &group("Convenience", "", &[start.upcast_ref(), clipboard.upcast_ref()]),
    ])
}
