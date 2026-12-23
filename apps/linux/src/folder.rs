//! A row that shows a folder and lets the user pick another one.

use std::path::{Path, PathBuf};

use adw::prelude::*;
use gtk::{gio, glib};

pub fn row(title: &str, picked: impl Fn(Result<PathBuf, &'static str>) + Clone + 'static) -> adw::ActionRow {
    let button = gtk::Button::builder()
        .icon_name("folder-open-symbolic")
        .tooltip_text("Choose Folder")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let row = adw::ActionRow::builder()
        .title(title)
        .use_markup(false)
        .activatable_widget(&button)
        .css_classes(["property"])
        .build();
    row.add_suffix(&button);
    button.connect_clicked(glib::clone!(
        #[weak]
        row,
        move |button| {
            let dialog = gtk::FileDialog::builder().title("Choose a Folder").accept_label("Select").build();
            let current = expand(&row.subtitle().unwrap_or_default());
            if current.is_absolute() {
                dialog.set_initial_folder(Some(&gio::File::for_path(current)));
            }
            let window = button.root().and_downcast::<gtk::Window>();
            let picked = picked.clone();
            dialog.select_folder(window.as_ref(), gio::Cancellable::NONE, move |result| {
                // An error means that the user closed the dialog.
                if let Ok(folder) = result {
                    picked(folder.path().ok_or("Choose a folder on this computer"));
                }
            });
        }
    ));
    row
}

/// Shortens the home folder to `~`.
pub fn display(path: &Path) -> String {
    display_in(path, &glib::home_dir())
}

fn expand(shown: &str) -> PathBuf {
    match shown.strip_prefix('~') {
        Some(rest) => glib::home_dir().join(rest.trim_start_matches('/')),
        None => shown.into(),
    }
}

fn display_in(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_shortened() {
        let home = Path::new("/home/ada");
        assert_eq!(display_in(Path::new("/home/ada/Downloads"), home), "~/Downloads");
        assert_eq!(display_in(home, home), "~");
        assert_eq!(display_in(Path::new("/home/adam/x"), home), "/home/adam/x");
    }
}
