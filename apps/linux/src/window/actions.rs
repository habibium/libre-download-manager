//! What menus, buttons and keys do.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::protocol::{
    Empty, Id, Pause, PauseAll, Resume, ResumeAll, SetSpeedLimit, SpeedLimit as SpeedLimitParams,
};
use ldm_ipc::types::{DownloadId, DownloadInfo, Priority};

use super::Window;
use super::messages::Connection;
use super::selection::{higher, lower};
use crate::add::AddDialog;
use crate::links::{self, Offer};
use crate::preferences::PreferencesDialog;
use crate::speed::SpeedLimit;
use crate::{help, menus};

impl Window {
    pub(super) fn set_up_actions(&self) {
        let simple = |name: &str, run: fn(&Self)| {
            gio::ActionEntry::builder(name).activate(move |window: &Self, _, _| run(window)).build()
        };
        self.add_action_entries([
            simple("add", |window| window.open_add_dialog(Offer::default())),
            simple("add-torrent", Self::pick_torrents),
            simple("paste", Self::paste),
            simple("search", |window| {
                window.imp().search_bar.set_search_mode(true);
                window.imp().search_entry.grab_focus();
            }),
            simple("show-menu", |window| window.imp().menu_button.popup()),
            simple("pause-all", |window| window.send::<PauseAll>(Empty {})),
            simple("resume-all", |window| window.send::<ResumeAll>(Empty {})),
            simple("clear-finished", Self::clear_finished),
            simple("preferences", Self::open_preferences),
            simple("shortcuts", |window| help::shortcuts_dialog().present(Some(window))),
            simple("about", |window| help::about_dialog().present(Some(window))),
            simple("browser-help", |window| help::browser_dialog().present(Some(window))),
            simple("forget-browser-hint", Self::forget_browser_hint),
            simple("stop-engine", Self::stop_engine),
            simple("statistics", Self::open_statistics),
            simple("close-pane", Self::close_pane),
            simple("undo", Self::undo_removal),
            simple("free-up-space", Self::free_up_space),
        ]);
        self.add_action_entries([
            simple("select", Self::start_selecting),
            simple("stop-selecting", Self::stop_selecting),
            simple("select-all", Self::select_all),
            simple("pause-selected", Self::pause_current),
            simple("resume-selected", Self::resume_current),
            simple("toggle-current", Self::toggle_current),
            simple("remove-current", |window| window.remove(&window.current())),
            simple("raise-priority", |window| window.set_priority_of_current(higher)),
            simple("lower-priority", |window| window.set_priority_of_current(lower)),
            simple("open-current", |window| {
                if let [info] = &*window.current()
                    && info.state.has_file()
                {
                    window.open_file(info);
                }
            }),
            simple("current-menu", |window| {
                if let Some(row) = window.focused_row() {
                    row.open_context_menu(None);
                }
            }),
            simple("escape", |window| {
                if window.selecting() {
                    window.stop_selecting();
                } else {
                    window.close_pane();
                }
            }),
        ]);

        let on_download = |name: &str, run: fn(&Self, &Rc<DownloadInfo>)| {
            gio::ActionEntry::builder(name)
                .parameter_type(Some(&DownloadId::static_variant_type()))
                .activate(move |window: &Self, _, id| {
                    let id = id.and_then(|id| id.get::<DownloadId>());
                    if let Some(info) = id.and_then(|id| window.imp().downloads.get(id)) {
                        run(window, &info);
                    }
                })
                .build()
        };
        self.add_action_entries([
            on_download("details", |window, info| window.open_details(info.id)),
            on_download("pause", |window, info| window.send::<Pause>(Id { id: info.id })),
            on_download("resume", |window, info| window.send::<Resume>(Id { id: info.id })),
            on_download("start-over", |window, info| window.start_over(info)),
            on_download("cancel", |window, info| window.cancel(info)),
            on_download("remove", |window, info| window.remove(std::slice::from_ref(info))),
            on_download("trash", Self::trash),
            on_download("open", |window, info| window.open_file(info)),
            on_download("show-in-folder", |window, info| window.show_in_folder(info)),
            on_download("open-folder", |window, info| window.open_folder(info)),
            on_download("choose-folder", |window, info| window.choose_folder(info)),
            on_download("free-space", |window, _| window.free_up_space()),
            on_download("open-page", |window, info| window.open_page(info)),
            on_download("limit-speed", |window, info| window.limit_speed(info)),
            on_download("copy-link", |window, info| {
                window.clipboard().set_text(&info.url);
                window.show_message("Link copied");
            }),
        ]);

        let text = Some(glib::VariantTy::STRING);
        self.add_action_entries([
            gio::ActionEntry::builder("say")
                .parameter_type(text)
                .activate(|window: &Self, _, message| {
                    window.show_message(message.and_then(|message| message.str()).unwrap_or_default());
                })
                .build(),
            gio::ActionEntry::builder("selected-priority")
                .parameter_type(text)
                .activate(|window: &Self, _, name| window.change_selected_priority(name))
                .build(),
            gio::ActionEntry::builder("priority")
                .parameter_type(Some(&<(DownloadId, String)>::static_variant_type()))
                .state(menus::priority_target(0, Priority::Normal))
                .activate(|window: &Self, _, target| {
                    if let Some((id, priority)) = target.and_then(menus::read_priority_target) {
                        window.set_priority(id, priority);
                    }
                })
                .build(),
        ]);
    }

    pub fn open_add_dialog(&self, offer: Offer) {
        let imp = self.imp();
        if let Some(dialog) = imp.add_dialog.upgrade().filter(|dialog| dialog.parent().is_some()) {
            dialog.add(offer);
            return;
        }
        let settings = imp.settings.borrow().clone();
        let Some(settings) = settings.filter(|_| imp.connection.get() == Connection::Connected) else {
            imp.waiting.replace(Some(offer));
            return;
        };
        let dialog = AddDialog::new(self, self.engine(), &settings, offer);
        imp.add_dialog.set(Some(&dialog));
        dialog.present(Some(self));
    }

    fn paste(&self) {
        if self.visible_dialog().is_some() {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let text = window.clipboard().read_text_future().await.ok().flatten().unwrap_or_default();
                window.offer(links::find(&text).into(), "There is no link in the clipboard");
            }
        ));
    }

    pub(super) fn offer(&self, offer: Offer, otherwise: &str) -> bool {
        let is_empty = offer.is_empty();
        if is_empty {
            self.show_message(otherwise);
        } else {
            self.open_add_dialog(offer);
        }
        !is_empty
    }

    fn pick_torrents(&self) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if let Some(offer) = links::pick_torrents(&window).await {
                    window.offer(offer, "This is not a torrent file");
                }
            }
        ));
    }

    fn open_preferences(&self) {
        let imp = self.imp();
        let Some(settings) = imp.settings.borrow().clone() else { return };
        let dialog = PreferencesDialog::new(self.engine(), &settings);
        imp.preferences.set(Some(&dialog));
        dialog.present(Some(self));
    }

    fn stop_engine(&self) {
        self.commit_removal();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                match window.engine().clone().shut_down().await {
                    Ok(()) => window.application().expect("set by new()").quit(),
                    Err(message) => window.show_message(&message),
                }
            }
        ));
    }

    fn limit_speed(&self, info: &DownloadInfo) {
        let id = info.id;
        let speed = SpeedLimit::new("Limit Speed", "");
        speed.set(info.speed_limit);
        let rows = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        rows.append(&speed.toggle);
        rows.append(&speed.value);

        let dialog = adw::AlertDialog::new(Some("Speed Limit"), Some(&info.filename));
        dialog.set_extra_child(Some(&rows));
        dialog.add_responses(&[("cancel", "_Cancel"), ("apply", "_Apply")]);
        dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("apply"));
        dialog.set_close_response("cancel");
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if dialog.choose_future(Some(&window)).await == "apply" {
                    speed.commit();
                    window.send::<SetSpeedLimit>(SpeedLimitParams { id, speed_limit: speed.get() });
                }
            }
        ));
    }
}
