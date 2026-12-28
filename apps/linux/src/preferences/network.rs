use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{Empty, Host, ListLogins, RemoveLogin};
use ldm_ipc::types::{Login, ProxyMode, ProxySettings, Settings};

use super::addresses::Addresses;
use super::proxy::{Parts, read_list};
use super::{PreferencesDialog, group, page as make_page};
use crate::login;

const MODES: [(ProxyMode, &str); 3] =
    [(ProxyMode::System, "System"), (ProxyMode::None, "None"), (ProxyMode::Manual, "By Hand")];

pub fn page(dialog: &PreferencesDialog) -> adw::PreferencesPage {
    let mirrors = dialog.switch(
        "Use Mirrors",
        "Fetches parts from several servers at once, if the published checksum can prove the result",
        |settings| settings.use_mirrors,
        |patch, uses| patch.use_mirrors = Some(uses),
    );
    let github = Addresses::new(
        "GitHub Proxies",
        "Release files of GitHub are also fetched through these services. They see which file you download, \
         but never your login",
        "Add Proxy",
        Settings::MAX_GITHUB_PROXIES,
        glib::clone!(
            #[weak]
            dialog,
            move |proxies: Vec<String>| {
                let proxies = proxies.iter().map(|proxy| proxy.trim_end_matches('/').to_owned()).collect();
                dialog.change(|patch| patch.github_proxies = Some(proxies));
            }
        ),
    );
    mirrors.bind_property("active", &github.root, "sensitive").sync_create().build();
    let github_root = github.root.clone();
    dialog.on_load(move |settings| github.show(&settings.github_proxies));
    make_page(&[
        &proxy_group(dialog),
        &Logins::new(dialog).root,
        &group("Mirrors", "", &[mirrors.upcast_ref()]),
        &github_root,
    ])
}

fn change(dialog: &PreferencesDialog, edit: impl FnOnce(&mut ProxySettings)) {
    dialog.change_part(|patch| &mut patch.proxy, |settings| &settings.proxy, edit);
}

fn proxy_group(dialog: &PreferencesDialog) -> adw::PreferencesGroup {
    let names = MODES.map(|(_, name)| name);
    let mode = adw::ComboRow::builder().title("Proxy").model(&gtk::StringList::new(&names)).build();
    let address = adw::EntryRow::builder()
        .title("Address")
        .input_purpose(gtk::InputPurpose::Url)
        .show_apply_button(true)
        .build();
    address.set_tooltip_text(Some("http://, https://, socks5:// or socks5h://"));
    let username = adw::EntryRow::builder().title("Name (Optional)").show_apply_button(true).build();
    let password =
        adw::PasswordEntryRow::builder().title("Password (Optional)").show_apply_button(true).build();
    let local = adw::SwitchRow::builder()
        .title("Reach Your Own Network Directly")
        .subtitle("Names without a dot or with .local, and private addresses, such as a router or a NAS")
        .build();
    let bypass = adw::EntryRow::builder().title("Also Reached Directly").show_apply_button(true).build();
    bypass.set_tooltip_text(Some("Names with all below them, addresses or networks such as 10.0.0.0/8"));

    let chosen = |row: &adw::ComboRow| MODES[(row.selected() as usize).min(MODES.len() - 1)].0;
    let arrange = glib::clone!(
        #[weak]
        mode,
        #[weak]
        address,
        #[weak]
        username,
        #[weak]
        password,
        #[weak]
        local,
        #[weak]
        bypass,
        move || {
            let is_manual = chosen(&mode) == ProxyMode::Manual;
            for row in [&address, &username, password.upcast_ref()] {
                row.set_visible(is_manual);
            }
            let has_proxy = chosen(&mode) != ProxyMode::None;
            local.set_visible(has_proxy);
            bypass.set_visible(has_proxy);
            mode.set_subtitle(match chosen(&mode) {
                ProxyMode::System => {
                    "From http_proxy and similar variables. One from the settings of your desktop has to be \
                     entered by hand"
                }
                ProxyMode::None => "",
                ProxyMode::Manual => "Everything goes through this one",
            });
        }
    );
    let parts = glib::clone!(
        #[weak]
        address,
        #[weak]
        username,
        #[weak]
        password,
        #[upgrade_or_default]
        move || Parts {
            address: address.text().into(),
            username: username.text().into(),
            password: password.text().into(),
        }
    );
    mode.connect_selected_notify(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        address,
        #[strong]
        arrange,
        #[strong]
        parts,
        move |mode| {
            arrange();
            let (mode, url) = (chosen(mode), parts().url());
            // The engine refuses an empty address, so this waits until there is one.
            if mode == ProxyMode::Manual && url.is_empty() {
                if !dialog.imp().loading.get() {
                    address.grab_focus();
                }
                return;
            }
            change(&dialog, |proxy| (proxy.mode, proxy.url) = (mode, url));
        }
    ));
    for row in [&address, &username, password.upcast_ref()] {
        row.connect_apply(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            parts,
            move |_| {
                let url = parts().url();
                if !url.is_empty() {
                    change(&dialog, |proxy| (proxy.mode, proxy.url) = (ProxyMode::Manual, url));
                }
            }
        ));
    }
    let direct = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        local,
        #[weak]
        bypass,
        move || {
            let own = local.is_active().then(|| ProxySettings::LOCAL.to_owned());
            let others = read_list(&bypass.text()).into_iter().filter(|entry| entry != ProxySettings::LOCAL);
            let entries = own.into_iter().chain(others).collect();
            change(&dialog, |proxy| proxy.bypass = entries);
        }
    );
    local.connect_active_notify({
        let direct = direct.clone();
        move |_| direct()
    });
    bypass.connect_apply(move |_| direct());

    let rows: [&gtk::Widget; 6] = [
        mode.upcast_ref(),
        address.upcast_ref(),
        username.upcast_ref(),
        password.upcast_ref(),
        local.upcast_ref(),
        bypass.upcast_ref(),
    ];
    let root = group("", "", &rows);
    dialog.on_other_value(
        |settings| (settings.proxy.mode, settings.proxy.url.clone()),
        move |(chosen, url)| {
            let position = MODES.iter().position(|(mode, _)| mode == chosen).unwrap_or(0);
            mode.set_selected(position as u32);
            let shown = Parts::of(url);
            address.set_text(&shown.address);
            username.set_text(&shown.username);
            password.set_text(&shown.password);
            arrange();
        },
    );
    dialog.on_other_value(
        |settings| settings.proxy.bypass.clone(),
        move |entries| {
            local.set_active(entries.iter().any(|entry| entry == ProxySettings::LOCAL));
            let others = entries.iter().filter(|entry| *entry != ProxySettings::LOCAL);
            bypass.set_text(&others.cloned().collect::<Vec<_>>().join(", "));
        },
    );
    root
}

/// Names for servers that ask for one. The passwords never leave the engine.
struct Logins {
    root: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::ActionRow>>,
    add: adw::ButtonRow,
    dialog: glib::WeakRef<PreferencesDialog>,
}

impl Logins {
    fn new(dialog: &PreferencesDialog) -> Rc<Self> {
        let root = adw::PreferencesGroup::builder()
            .title("Logins")
            .description(
                "For servers that ask for a name and a password. Websites use the login of your browser",
            )
            .build();
        let add = adw::ButtonRow::builder().title("Add Login").start_icon_name("list-add-symbolic").build();
        root.add(&add);
        let logins = Rc::new(Self { root, rows: RefCell::default(), add, dialog: dialog.downgrade() });
        logins.add.connect_activated(glib::clone!(
            #[weak]
            logins,
            move |_| logins.edit(&Login::default())
        ));
        logins.root.connect_map(glib::clone!(
            #[weak]
            logins,
            move |_| {
                glib::spawn_future_local(async move {
                    let Some(dialog) = logins.dialog.upgrade() else { return };
                    match dialog.engine().clone().ask::<ListLogins>(Empty {}).await {
                        Ok(known) => logins.show(&known),
                        Err(message) => dialog.show_error(&message),
                    }
                });
            }
        ));
        dialog.keep(logins.clone());
        logins
    }

    fn show(self: &Rc<Self>, known: &[Login]) {
        for row in self.rows.take() {
            self.root.remove(&row);
        }
        self.root.remove(&self.add);
        for login in known {
            let row = self.row(login);
            self.root.add(&row);
            self.rows.borrow_mut().push(row);
        }
        self.root.add(&self.add);
    }

    fn row(self: &Rc<Self>, login: &Login) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(&login.host)
            .subtitle(&login.username)
            .use_markup(false)
            .activatable(true)
            .build();
        row.set_tooltip_text(Some("Change Login"));
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        row.add_suffix(&remove);
        let host = login.host.clone();
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = logins)]
            self,
            move |_| {
                let host = host.clone();
                glib::spawn_future_local(async move {
                    let Some(dialog) = logins.dialog.upgrade() else { return };
                    match dialog.engine().clone().call::<RemoveLogin>(Host { host }).await {
                        Ok(known) => logins.show(&known),
                        Err(message) => dialog.show_error(&message),
                    }
                });
            }
        ));
        row.connect_activated(glib::clone!(
            #[weak(rename_to = logins)]
            self,
            #[strong]
            login,
            move |_| logins.edit(&login)
        ));
        row
    }

    fn edit(self: &Rc<Self>, login: &Login) {
        let (logins, login) = (self.clone(), login.clone());
        glib::spawn_future_local(async move {
            let Some(dialog) = logins.dialog.upgrade() else { return };
            if let Some(known) = login::ask(&dialog, dialog.engine(), &login).await {
                logins.show(&known);
            }
        });
    }
}
