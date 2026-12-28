//! Asks for the name and password of a server. The engine keeps them; nothing of them stays here.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{LoginParams, SetLogin};
use ldm_ipc::types::Login;

use crate::engine::Engine;
use crate::links;

/// All logins that there are then, or `None` if the user thought better of it.
pub async fn ask(parent: &impl IsA<gtk::Widget>, engine: &Rc<Engine>, known: &Login) -> Option<Vec<Login>> {
    let host = adw::EntryRow::builder().title("Server").input_purpose(gtk::InputPurpose::Url).build();
    let username = adw::EntryRow::builder().title("Name").build();
    let password = adw::PasswordEntryRow::builder().title("Password").activates_default(true).build();
    host.set_text(&known.host);
    username.set_text(&known.username);
    let rows =
        gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    rows.append(&host);
    rows.append(&username);
    rows.append(&password);
    let error = gtk::Label::builder().wrap(true).xalign(0.0).visible(false).css_classes(["error"]).build();
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    content.append(&rows);
    content.append(&error);

    let body = "It is used for all files from this server, and only ever sent there.";
    let dialog = adw::AlertDialog::new(Some("Login for a Server"), Some(body));
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "_Cancel"), ("save", "_Save")]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    let check = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        host,
        #[weak]
        username,
        move || {
            let is_complete = !host.text().trim().is_empty() && !username.text().trim().is_empty();
            dialog.set_response_enabled("save", is_complete);
        }
    );
    check();
    for row in [&host, &username] {
        let check = check.clone();
        row.connect_changed(move |_| check());
    }
    let first = match (known.host.is_empty(), known.username.is_empty()) {
        (true, _) => host.upcast_ref::<gtk::Widget>(),
        (_, true) => username.upcast_ref(),
        _ => password.upcast_ref(),
    };
    dialog.set_focus(Some(first));

    loop {
        if dialog.clone().choose_future(Some(parent)).await != "save" {
            return None;
        }
        let login = LoginParams {
            host: server(&host.text()),
            username: username.text().trim().to_owned(),
            password: password.text().into(),
        };
        match engine.call::<SetLogin>(login).await {
            Ok(logins) => return Some(logins),
            Err(message) => {
                error.set_text(&message);
                error.set_visible(true);
            }
        }
    }
}

/// Also takes a whole address.
fn server(text: &str) -> String {
    let text = text.trim();
    // The engine knows what to do with a scheme, which decides about the port.
    if links::host(text).is_some() { text.to_owned() } else { text.trim_end_matches('/').to_owned() }
}
