use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::UpdateSettings;
use ldm_ipc::types::{Settings, SettingsPatch};

use crate::engine::Engine;
use crate::folder;
use crate::links::is_web_link;
use crate::speed::SpeedLimit;
use crate::widgets::spin_row;

/// Turns a series of clicks on + into one update.
const SETTLE: Duration = Duration::from_millis(250);

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PreferencesDialog {
        pub engine: OnceCell<Rc<Engine>>,
        /// What the engine uses, as far as we know.
        pub saved: RefCell<Settings>,
        /// Chosen here but not sent yet.
        pub unsent: RefCell<SettingsPatch>,
        pub timer: RefCell<Option<glib::SourceId>>,
        pub requests: Cell<u32>,
        /// Set while the rows are filled in, so that this does not count as input.
        pub loading: Cell<bool>,

        pub folder: OnceCell<adw::ActionRow>,
        pub concurrent: OnceCell<adw::SpinRow>,
        pub connections: OnceCell<adw::SpinRow>,
        pub retries: OnceCell<adw::SpinRow>,
        pub speed: OnceCell<SpeedLimit>,
        pub mirrors: adw::SwitchRow,
        pub proxies: OnceCell<Rc<Proxies>>,
        pub upload: OnceCell<SpeedLimit>,
        pub seed_ratio: OnceCell<adw::SpinRow>,
        pub port: OnceCell<adw::SpinRow>,
        pub upnp: adw::SwitchRow,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "LdmPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::PreferencesDialog;
    }

    impl ObjectImpl for PreferencesDialog {}
    impl WidgetImpl for PreferencesDialog {}
    impl AdwDialogImpl for PreferencesDialog {
        fn closed(&self) {
            for row in [&self.concurrent, &self.connections, &self.retries, &self.seed_ratio, &self.port] {
                row.get().unwrap().update();
            }
            self.speed.get().unwrap().commit();
            self.upload.get().unwrap().commit();
            self.obj().send();
        }
    }
    impl PreferencesDialogImpl for PreferencesDialog {}
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends adw::PreferencesDialog, adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    pub fn new(engine: &Rc<Engine>, settings: &Settings) -> Self {
        let dialog: Self = glib::Object::new();
        let _ = dialog.imp().engine.set(engine.clone());
        dialog.build();
        dialog.settings_changed(settings);
        dialog
    }

    fn build(&self) {
        self.set_search_enabled(true);
        self.add(&self.downloads_page());
        self.add(&self.mirrors_page());
        self.add(&self.torrents_page());
    }

    fn downloads_page(&self) -> adw::PreferencesPage {
        let imp = self.imp();
        let folder = folder::row(
            "Download Folder",
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |folder: Result<PathBuf, &str>| match folder {
                    Ok(folder) => dialog.change(|patch| patch.download_dir = Some(folder)),
                    Err(message) => dialog.show_error(message),
                }
            ),
        );
        let concurrent = self.number_row(
            "Simultaneous Downloads",
            "Further downloads wait in the queue",
            1..=Settings::MAX_CONCURRENT,
            |patch, value| patch.max_concurrent = Some(value),
        );
        let connections = self.number_row(
            "Connections per Download",
            "More can be faster, but some servers allow only a few",
            1..=Settings::MAX_CONNECTIONS,
            |patch, value| patch.connections = Some(value),
        );
        let retries = self.number_row(
            "Retries",
            "Attempts without progress before a download fails",
            0..=Settings::MAX_RETRIES,
            |patch, value| patch.max_retries = Some(value),
        );
        let speed =
            self.speed_limit("Limit Download Speed", "Applies to all downloads together", |patch, limit| {
                patch.speed_limit = Some(limit)
            });

        let page = page("Downloads", "folder-download-symbolic");
        page.add(&group("", "", &[folder.upcast_ref(), concurrent.upcast_ref()]));
        page.add(&group(
            "Speed",
            "",
            &[connections.upcast_ref(), speed.toggle.upcast_ref(), speed.value.upcast_ref()],
        ));
        page.add(&group("Poor Connections", "", &[retries.upcast_ref()]));
        let _ = imp.folder.set(folder);
        let _ = imp.concurrent.set(concurrent);
        let _ = imp.connections.set(connections);
        let _ = imp.retries.set(retries);
        let _ = imp.speed.set(speed);
        page
    }

    fn mirrors_page(&self) -> adw::PreferencesPage {
        let imp = self.imp();
        self.switch(
            &imp.mirrors,
            "Use Mirrors",
            "Fetches parts from several servers at once, if the published checksum can prove the result",
            |patch, active| patch.use_mirrors = Some(active),
        );
        let proxies = Proxies::new(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |proxies| dialog.change(|patch| patch.github_proxies = Some(proxies))
        ));
        imp.mirrors.bind_property("active", &proxies.root, "sensitive").sync_create().build();
        let page = page("Mirrors", "network-server-symbolic");
        page.add(&group("", "", &[imp.mirrors.upcast_ref()]));
        page.add(&proxies.root);
        let _ = imp.proxies.set(proxies);
        page
    }

    fn torrents_page(&self) -> adw::PreferencesPage {
        let imp = self.imp();
        let upload = self.speed_limit(
            "Limit Upload Speed",
            "Applies to everything that torrents send to others",
            |patch, limit| patch.upload_limit = Some(limit),
        );
        let ratio = self.number_row(
            "Send Back",
            "Part of its size that a torrent sends to others before it stops. With 0\u{a0}% it stops at once",
            0..=Settings::MAX_SEED_RATIO,
            |patch, value| patch.seed_ratio = Some(value),
        );
        ratio.adjustment().set_step_increment(10.0);
        with_text(
            &ratio,
            |value| format!("{value}\u{a0}%"),
            |text| text.trim_end_matches(['%', ' ']).parse().ok(),
        );
        self.switch(
            &imp.upnp,
            "Ask the Router to Let Others In",
            "More people can connect to you, which often makes torrents faster",
            |patch, active| patch.torrent_upnp = Some(active),
        );
        let port = self.number_row(
            "Port",
            "Where others connect to. 0 chooses a free one",
            0..=u16::MAX.into(),
            |patch, value| patch.torrent_port = u16::try_from(value).ok(),
        );

        let page = page("Torrents", "network-workgroup-symbolic");
        page.add(&group(
            "Sending",
            "",
            &[ratio.upcast_ref(), upload.toggle.upcast_ref(), upload.value.upcast_ref()],
        ));
        page.add(&group("Incoming Connections", "", &[imp.upnp.upcast_ref(), port.upcast_ref()]));
        let _ = imp.upload.set(upload);
        let _ = imp.seed_ratio.set(ratio);
        let _ = imp.port.set(port);
        page
    }

    fn speed_limit(
        &self,
        title: &str,
        subtitle: &str,
        set: impl Fn(&mut SettingsPatch, u64) + Clone + 'static,
    ) -> SpeedLimit {
        let speed = SpeedLimit::new(title, subtitle);
        speed.connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |speed| {
                let limit = speed.get();
                dialog.change(|patch| set(patch, limit));
            }
        ));
        speed
    }

    fn switch(
        &self,
        row: &adw::SwitchRow,
        title: &str,
        subtitle: &str,
        set: impl Fn(&mut SettingsPatch, bool) + 'static,
    ) {
        row.set_title(title);
        row.set_subtitle(subtitle);
        row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| dialog.change(|patch| set(patch, row.is_active()))
        ));
    }

    fn number_row(
        &self,
        title: &str,
        subtitle: &str,
        range: std::ops::RangeInclusive<u32>,
        set: impl Fn(&mut SettingsPatch, u32) + 'static,
    ) -> adw::SpinRow {
        let (start, end) = (f64::from(*range.start()), f64::from(*range.end()));
        let row = spin_row(title, &gtk::Adjustment::new(start, start, end, 1.0, 10.0, 0.0));
        row.set_subtitle(subtitle);
        row.connect_value_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| dialog.change(|patch| set(patch, row.value() as u32))
        ));
        row
    }

    fn change(&self, edit: impl FnOnce(&mut SettingsPatch)) {
        let imp = self.imp();
        if imp.loading.get() {
            return;
        }
        edit(&mut imp.unsent.borrow_mut());
        if let Some(timer) = imp.timer.take() {
            timer.remove();
        }
        let timer = glib::timeout_add_local_once(
            SETTLE,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || {
                    dialog.imp().timer.take();
                    dialog.send();
                }
            ),
        );
        imp.timer.replace(Some(timer));
    }

    fn send(&self) {
        let imp = self.imp();
        if let Some(timer) = imp.timer.take() {
            timer.remove();
        }
        let patch = imp.unsent.take();
        if patch == SettingsPatch::default() {
            return;
        }
        imp.requests.set(imp.requests.get() + 1);
        let engine = imp.engine.get().unwrap().clone();
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                let result = engine.call::<UpdateSettings>(patch).await;
                let imp = dialog.imp();
                imp.requests.set(imp.requests.get() - 1);
                match result {
                    Ok(settings) => dialog.settings_changed(&settings),
                    Err(message) => {
                        dialog.show_error(&message);
                        let saved = imp.saved.borrow().clone();
                        dialog.settings_changed(&saved);
                    }
                }
            }
        ));
    }

    /// Follows changes made elsewhere, but never while the user's own changes
    /// are on their way: the older value would jump back into the rows.
    pub fn settings_changed(&self, settings: &Settings) {
        let imp = self.imp();
        imp.saved.replace(settings.clone());
        if imp.requests.get() > 0 || imp.timer.borrow().is_some() {
            return;
        }
        imp.loading.set(true);
        imp.folder.get().unwrap().set_subtitle(&folder::display(&settings.download_dir));
        imp.concurrent.get().unwrap().set_value(settings.max_concurrent.into());
        imp.connections.get().unwrap().set_value(settings.connections.into());
        imp.retries.get().unwrap().set_value(settings.max_retries.into());
        imp.speed.get().unwrap().set(settings.speed_limit);
        imp.mirrors.set_active(settings.use_mirrors);
        imp.proxies.get().unwrap().show(&settings.github_proxies);
        imp.upload.get().unwrap().set(settings.upload_limit);
        imp.seed_ratio.get().unwrap().set_value(settings.seed_ratio.into());
        imp.port.get().unwrap().set_value(settings.torrent_port.into());
        imp.upnp.set_active(settings.torrent_upnp);
        imp.loading.set(false);
    }

    fn show_error(&self, message: &str) {
        self.add_toast(adw::Toast::builder().title(message).use_markup(false).build());
    }
}

fn page(title: &str, icon: &str) -> adw::PreferencesPage {
    adw::PreferencesPage::builder().title(title).icon_name(icon).build()
}

fn group(title: &str, description: &str, rows: &[&gtk::Widget]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(title).description(description).build();
    for row in rows {
        group.add(*row);
    }
    group
}

/// Shows and reads a number together with its unit.
fn with_text(row: &adw::SpinRow, show: fn(u32) -> String, read: fn(&str) -> Option<u32>) {
    row.connect_input(move |row| Some(read(row.text().trim()).map(f64::from).ok_or(())));
    row.set_text(&show(row.value() as u32));
    row.connect_output(move |row| {
        let text = show(row.value() as u32);
        if row.text() != text {
            row.set_text(&text);
        }
        true
    });
}

/// Services that pass on files of GitHub, as rows that can be edited.
pub struct Proxies {
    root: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::EntryRow>>,
    add: adw::ButtonRow,
    shown: RefCell<Vec<String>>,
    changed: Box<dyn Fn(Vec<String>)>,
}

impl Proxies {
    fn new(changed: impl Fn(Vec<String>) + 'static) -> Rc<Self> {
        let root = adw::PreferencesGroup::builder()
            .title("GitHub Proxies")
            .description(
                "Release files of GitHub are also fetched through these services. They see which file you \
                 download, but never your login",
            )
            .build();
        let add = adw::ButtonRow::builder().title("Add Proxy").start_icon_name("list-add-symbolic").build();
        root.add(&add);
        let proxies = Rc::new(Self {
            root,
            rows: RefCell::default(),
            add,
            shown: RefCell::default(),
            changed: Box::new(changed),
        });
        proxies.add.connect_activated(glib::clone!(
            #[weak]
            proxies,
            move |_| {
                let row = proxies.add_row("");
                row.grab_focus();
            }
        ));
        proxies
    }

    fn show(self: &Rc<Self>, addresses: &[String]) {
        if *self.shown.borrow() == addresses {
            return;
        }
        for row in self.rows.take() {
            self.root.remove(&row);
        }
        for address in addresses {
            self.add_row(address);
        }
        self.shown.replace(addresses.to_vec());
    }

    fn add_row(self: &Rc<Self>, address: &str) -> adw::EntryRow {
        let row = adw::EntryRow::builder()
            .title("Address")
            .text(address)
            .input_purpose(gtk::InputPurpose::Url)
            .show_apply_button(true)
            .build();
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        row.add_suffix(&remove);
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = proxies)]
            self,
            #[weak]
            row,
            move |_| {
                proxies.rows.borrow_mut().retain(|other| *other != row);
                proxies.root.remove(&row);
                proxies.report();
            }
        ));
        row.connect_changed(|row| row.remove_css_class("error"));
        row.connect_apply(glib::clone!(
            #[weak(rename_to = proxies)]
            self,
            move |row| match is_web_link(row.text().trim()) {
                true => proxies.report(),
                false => row.add_css_class("error"),
            }
        ));
        // Keeps the button for more at the end.
        self.root.remove(&self.add);
        self.root.add(&row);
        self.root.add(&self.add);
        self.rows.borrow_mut().push(row.clone());
        self.add.set_visible(self.rows.borrow().len() < Settings::MAX_GITHUB_PROXIES);
        row
    }

    fn report(&self) {
        let rows = self.rows.borrow();
        self.add.set_visible(rows.len() < Settings::MAX_GITHUB_PROXIES);
        let addresses: Vec<String> = rows
            .iter()
            .map(|row| row.text().trim().trim_end_matches('/').to_owned())
            .filter(|address| is_web_link(address))
            .collect();
        self.shown.replace(addresses.clone());
        (self.changed)(addresses);
    }
}
