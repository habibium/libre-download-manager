use std::cell::OnceCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};

use crate::engine::Engine;
use crate::links::{self, Offer};
use crate::window::Window;
use crate::{APP_ID, renderer};

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Application {
        pub engine: OnceCell<Rc<Engine>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Application {
        const NAME: &'static str = "LdmApplication";
        type Type = super::Application;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for Application {}

    impl ApplicationImpl for Application {
        fn startup(&self) {
            self.parent_startup();
            self.obj().set_up_actions();
        }

        fn activate(&self) {
            self.parent_activate();
            self.obj().open_offer(Offer::default());
        }

        /// Reached through D-Bus. Links from the command line arrive in `command_line`,
        /// because a `GFile` may not keep every character of a link.
        fn open(&self, files: &[gio::File], _hint: &str) {
            self.obj().open_offer(Offer::from_files(files.iter().cloned()));
        }

        fn command_line(&self, command_line: &gio::ApplicationCommandLine) -> glib::ExitCode {
            let mut offer = Offer::default();
            let mut exit_code = glib::ExitCode::SUCCESS;
            let options = command_line.options_dict();
            let arguments = options.lookup::<Vec<String>>(glib::OPTION_REMAINING).ok().flatten();
            for argument in arguments.unwrap_or_default() {
                if links::is_link(&argument) {
                    // The browser extension opens a page this way to have its video looked at.
                    offer.is_for_video = links::is_page(&argument);
                    offer.links.push(argument);
                    continue;
                }
                let torrents = Offer::from_files([command_line.create_file_for_arg(&argument)]).torrents;
                if torrents.is_empty() {
                    command_line
                        .printerr_literal(&format!("Neither a link nor a torrent file: {argument}\n"));
                    exit_code = glib::ExitCode::from(2);
                }
                offer.torrents.extend(torrents);
            }
            if exit_code == glib::ExitCode::SUCCESS || !offer.is_empty() {
                self.obj().open_offer(offer);
            }
            exit_code
        }

        fn shutdown(&self) {
            if let Some(window) = self.obj().windows().into_iter().find_map(|it| it.downcast::<Window>().ok())
            {
                window.remember();
            }
            if let Some(engine) = self.engine.get() {
                engine.finish();
            }
            self.parent_shutdown();
        }
    }

    impl GtkApplicationImpl for Application {}
    impl AdwApplicationImpl for Application {}
}

glib::wrapper! {
    pub struct Application(ObjectSubclass<imp::Application>)
        @extends adw::Application, gtk::Application, gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl Default for Application {
    fn default() -> Self {
        let app: Self = glib::Object::builder()
            .property("application-id", APP_ID)
            .property(
                "flags",
                gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE,
            )
            .build();
        app.set_version(env!("CARGO_PKG_VERSION"));
        // Also what makes GLib handle `--help` instead of passing it on.
        app.add_main_option(
            glib::OPTION_REMAINING,
            glib::Char::from(0),
            glib::OptionFlags::NONE,
            glib::OptionArg::StringArray,
            "",
            Some("[LINK OR TORRENT FILE…]"),
        );
        app
    }
}

impl Application {
    fn window(&self) -> Window {
        if let Some(window) = self.active_window().and_downcast() {
            return window;
        }
        let (engine, messages) = Engine::start();
        let engine = Rc::new(engine);
        let _ = self.imp().engine.set(engine.clone());
        Window::new(self, engine, messages)
    }

    fn open_offer(&self, offer: Offer) {
        let window = self.window();
        window.present();
        window.reconnect_if_lost();
        renderer::forget_preference();
        if !offer.is_empty() {
            window.open_add_dialog(offer);
        }
    }

    fn set_up_actions(&self) {
        self.add_action_entries([gio::ActionEntry::builder("quit")
            .activate(|app: &Self, _, _| app.quit())
            .build()]);
        for (action, accels) in [
            ("app.quit", &["<Control>q"][..]),
            ("window.close", &["<Control>w"]),
            ("win.add", &["<Control>n"]),
            ("win.add-torrent", &["<Control>o"]),
            ("win.page-links", &["<Control>l"]),
            ("win.search", &["<Control>f"]),
            ("win.statistics", &["<Control>t"]),
            ("win.toggle-current", &["<Control>p"]),
            ("win.open-current", &["<Control>Return", "<Control>KP_Enter"]),
            ("win.raise-priority", &["<Control>plus", "<Control>equal", "<Control>KP_Add"]),
            ("win.lower-priority", &["<Control>minus", "<Control>KP_Subtract"]),
            ("win.undo", &["<Control>z"]),
            ("win.preferences", &["<Control>comma"]),
            ("win.shortcuts", &["<Control>question"]),
            ("win.show-menu", &["F10"]),
        ] {
            self.set_accels_for_action(action, accels);
        }
    }
}
