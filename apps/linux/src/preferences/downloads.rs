use adw::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::Settings;

use super::{PreferencesDialog, group, page as make_page};

/// Stands for the file in the arguments of a program.
const FILE: &str = "{file}";

pub fn page(dialog: &PreferencesDialog) -> adw::PreferencesPage {
    let concurrent = dialog.number(
        "Simultaneous Downloads",
        "Further downloads wait in the queue",
        1..=Settings::MAX_CONCURRENT,
        |settings| settings.max_concurrent,
        |patch, value| patch.max_concurrent = Some(value),
    );
    let connections = dialog.number(
        "Connections per Download",
        "More can be faster, but some servers allow only a few",
        1..=Settings::MAX_CONNECTIONS,
        |settings| settings.connections,
        |patch, value| patch.connections = Some(value),
    );
    let retries = dialog.number(
        "Retries",
        "Attempts without progress before a download fails",
        0..=Settings::MAX_RETRIES,
        |settings| settings.max_retries,
        |patch, value| patch.max_retries = Some(value),
    );
    let awake = dialog.switch(
        "Keep the Computer Awake",
        "It does not go to sleep by itself while something is loading",
        |settings| settings.keep_awake,
        |patch, awake| patch.keep_awake = Some(awake),
    );
    let unpack = dialog.switch(
        "Unpack Archives",
        "Into a folder next to them, as soon as they are complete",
        |settings| settings.unpack,
        |patch, unpacks| patch.unpack = Some(unpacks),
    );
    let delete = dialog.switch(
        "Delete Unpacked Archives",
        "Only if everything in them could be unpacked",
        |settings| settings.delete_unpacked,
        |patch, deletes| patch.delete_unpacked = Some(deletes),
    );
    make_page(&[
        &group(
            "Queue",
            "",
            &[concurrent.upcast_ref(), connections.upcast_ref(), retries.upcast_ref(), awake.upcast_ref()],
        ),
        &group("Archives", "", &[unpack.upcast_ref(), delete.upcast_ref()]),
        &group(
            "Program After Each Download",
            "Starts when a file is complete. “{file}” stands for its place, as in: clamscan {file}",
            &[program_row(dialog).upcast_ref()],
        ),
    ])
}

fn program_row(dialog: &PreferencesDialog) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title("Program and Arguments").show_apply_button(true).build();
    let choose = gtk::Button::builder()
        .icon_name("folder-open-symbolic")
        .tooltip_text("Choose a Program")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    row.add_suffix(&choose);
    let accept = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        row,
        move || match read_command(&row.text()) {
            Some(command) => dialog.change(|patch| patch.run_after = Some(command)),
            None => {
                row.add_css_class("error");
                dialog.show_error("There is a quotation mark without its other half");
            }
        }
    );
    row.connect_changed(|row| row.remove_css_class("error"));
    row.connect_apply({
        let accept = accept.clone();
        move |_| accept()
    });
    choose.connect_clicked(glib::clone!(
        #[weak]
        row,
        move |button| {
            let window = button.root().and_downcast::<gtk::Window>();
            let chooser =
                gtk::FileDialog::builder().title("Choose a Program").accept_label("Select").build();
            let accept = accept.clone();
            chooser.open(window.as_ref(), gio::Cancellable::NONE, move |result| {
                if let Some(program) = result.ok().and_then(|file| file.path()) {
                    let command = [program.to_string_lossy().into_owned(), FILE.to_owned()];
                    row.set_text(&show_command(&command));
                    accept();
                }
            });
        }
    ));
    dialog.on_load(glib::clone!(
        #[weak]
        row,
        move |settings| {
            // Not while somebody is writing something else.
            if read_command(&row.text()).as_ref() != Some(&settings.run_after) {
                row.set_text(&show_command(&settings.run_after));
            }
        }
    ));
    row
}

/// `None` if the quotation marks do not fit together. No shell ever sees it.
fn read_command(text: &str) -> Option<Vec<String>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let words = glib::shell_parse_argv(text).ok()?;
    words.into_iter().map(|word| word.into_string().ok()).collect()
}

fn show_command(command: &[String]) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "_@%+=:,./{}-~".contains(c);
    let word = |word: &String| match !word.is_empty() && word.chars().all(is_plain) {
        true => word.clone(),
        false => glib::shell_quote(word).to_string_lossy().into_owned(),
    };
    command.iter().map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_survive_being_shown() {
        let command = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        for (words, text) in [
            (command(&["clamscan", "{file}"]), "clamscan {file}"),
            (command(&["/opt/my tools/x", "--name=a b", "{file}"]), "'/opt/my tools/x' '--name=a b' {file}"),
            (command(&["a", ""]), "a ''"),
            (command(&[]), ""),
        ] {
            assert_eq!(show_command(&words), text);
            assert_eq!(read_command(text), Some(words));
        }
        assert_eq!(read_command("say \"done"), None);
    }
}
