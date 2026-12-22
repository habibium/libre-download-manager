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
use crate::speed::SpeedLimit;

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
            for row in [&self.concurrent, &self.connections, &self.retries] {
                row.get().unwrap().update();
            }
            self.speed.get().unwrap().commit();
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
        let speed = SpeedLimit::new("Applies to all downloads together");
        speed.connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |speed| {
                let limit = speed.get();
                dialog.change(|patch| patch.speed_limit = Some(limit));
            }
        ));

        let downloads = adw::PreferencesGroup::builder().title("Downloads").build();
        downloads.add(&folder);
        downloads.add(&concurrent);
        downloads.add(&connections);
        downloads.add(&retries);
        let bandwidth = adw::PreferencesGroup::builder().title("Bandwidth").build();
        bandwidth.add(&speed.toggle);
        bandwidth.add(&speed.value);
        let page = adw::PreferencesPage::new();
        page.add(&downloads);
        page.add(&bandwidth);
        self.add(&page);

        let _ = imp.folder.set(folder);
        let _ = imp.concurrent.set(concurrent);
        let _ = imp.connections.set(connections);
        let _ = imp.retries.set(retries);
        let _ = imp.speed.set(speed);
    }

    fn number_row(
        &self,
        title: &str,
        subtitle: &str,
        range: std::ops::RangeInclusive<u32>,
        set: impl Fn(&mut SettingsPatch, u32) + 'static,
    ) -> adw::SpinRow {
        let row = adw::SpinRow::with_range((*range.start()).into(), (*range.end()).into(), 1.0);
        row.set_title(title);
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
        imp.loading.set(false);
    }

    fn show_error(&self, message: &str) {
        self.add_toast(adw::Toast::builder().title(message).use_markup(false).build());
    }
}
