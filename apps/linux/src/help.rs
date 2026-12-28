//! Dialogs that explain something.

use std::env;
use std::path::PathBuf;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::APP_ID;
use crate::widgets::Fact;

const WEBSITE: &str = "https://github.com/habibium/libre-download-manager";

pub fn shortcuts_dialog() -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();
    for (title, items) in [
        (
            "Downloads",
            &[
                ("Add Download", "<Control>n"),
                ("Add the Links in the Clipboard", "<Control>v"),
                ("Add Torrent File", "<Control>o"),
                ("Links on a Page", "<Control>l"),
                ("Search", "<Control>f"),
                ("Statistics", "<Control>t"),
            ][..],
        ),
        (
            "Selected Downloads",
            &[
                ("Show Details", "Return"),
                ("Open File", "<Control>Return"),
                ("Pause or Resume", "<Control>p"),
                ("Raise Priority", "<Control>plus"),
                ("Lower Priority", "<Control>minus"),
                ("Start Earlier or Later in the Queue", "<Alt>Up <Alt>Down"),
                ("Rename", "F2"),
                ("Remove From List", "Delete"),
                ("Undo Removal", "<Control>z"),
                ("Show More Actions", "<Shift>F10"),
                ("Select All", "<Control>a"),
                ("Close Details or End Selection", "Escape"),
            ],
        ),
        ("Charts", &[("Show Values One by One", "Left Right"), ("In Larger Steps", "Page_Up Page_Down")]),
        (
            "General",
            &[
                ("Main Menu", "F10"),
                ("Preferences", "<Control>comma"),
                ("Keyboard Shortcuts", "<Control>question"),
                ("Close Window, Downloads Continue", "<Control>w <Control>q"),
            ],
        ),
    ] {
        let section = adw::ShortcutsSection::new(Some(title));
        for (title, accelerator) in items {
            section.add(adw::ShortcutsItem::new(title, accelerator));
        }
        dialog.add(section);
    }
    dialog
}

pub fn about_dialog() -> adw::AboutDialog {
    adw::AboutDialog::builder()
        .application_name("Libre Download Manager")
        .application_icon(APP_ID)
        .developer_name("habibium")
        .version(env!("CARGO_PKG_VERSION"))
        .website(WEBSITE)
        .issue_url(format!("{WEBSITE}/issues"))
        .license_type(gtk::License::Gpl30)
        .build()
}

/// How to have the browser hand over its downloads.
pub fn browser_dialog() -> adw::Dialog {
    let page = adw::PreferencesPage::builder()
        .description(
            "A small extension hands downloads from your browser to this app, with everything they need, \
             such as your login. Set it up once.",
        )
        .build();

    let place = adw::PreferencesGroup::builder().title("The Extension").build();
    let folder = match extension_folder() {
        Some(path) => {
            let folder = Fact::with_copy("Folder");
            folder.set(Some(&path.display().to_string()));
            folder
        }
        None => {
            let folder = Fact::new("Folder");
            folder.set(Some("Not installed. The website explains where to get it."));
            folder
        }
    };
    place.add(&folder.row);
    page.add(&place);

    for (title, steps) in [
        (
            "Chromium, Chrome, Brave, Vivaldi, Edge",
            &[
                ("Open the page of the extensions", "Type chrome://extensions into the address bar"),
                ("Switch on “Developer mode”", "At the top right"),
                (
                    "Click “Load unpacked” and choose the folder",
                    "In the file dialog, press Ctrl+L and paste the copied address",
                ),
                ("Click the icon of the extension", "It should say “Connected”"),
            ][..],
        ),
        (
            "Firefox",
            &[
                (
                    "Open the page for developers",
                    "Type about:debugging#/runtime/this-firefox into the address bar",
                ),
                (
                    "Click “Load Temporary Add-on”",
                    "Choose manifest.json in the folder. This lasts until Firefox is closed; the website \
                     describes ways for good",
                ),
            ],
        ),
    ] {
        let group = adw::PreferencesGroup::builder().title(title).build();
        for (number, (title, subtitle)) in steps.iter().enumerate() {
            let row = adw::ActionRow::builder()
                .title(*title)
                .subtitle(*subtitle)
                .subtitle_selectable(true)
                .use_markup(false)
                .build();
            let number = gtk::Label::new(Some(&(number + 1).to_string()));
            number.set_css_classes(&["dimmed", "numeric"]);
            row.add_prefix(&number);
            group.add(&row);
        }
        page.add(&group);
    }

    let more = adw::PreferencesGroup::new();
    let website = adw::ButtonRow::builder()
        .title("Open the Website")
        .end_icon_name("adw-external-link-symbolic")
        .build();
    website.connect_activated(|row| {
        let window = row.root().and_downcast::<gtk::Window>();
        let address = format!("{WEBSITE}#capture-downloads-from-the-browser");
        gtk::UriLauncher::new(&address).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
    });
    more.add(&website);
    page.add(&more);

    let view = adw::ToolbarView::builder().content(&page).build();
    view.add_top_bar(&adw::HeaderBar::new());
    adw::Dialog::builder()
        .title("Take Over Browser Downloads")
        .content_width(520)
        .content_height(620)
        .child(&view)
        .build()
}

/// Next to the programs, as `make install` puts it, or for all users.
fn extension_folder() -> Option<PathBuf> {
    let near = env::current_exe().ok().and_then(|exe| Some(exe.parent()?.parent()?.join("share")));
    near.into_iter()
        .chain([glib::user_data_dir()])
        .chain(glib::system_data_dirs())
        .map(|data| data.join("libre-download-manager/extension"))
        .find(|folder| folder.join("manifest.json").is_file())
}
