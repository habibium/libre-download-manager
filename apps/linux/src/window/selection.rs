//! Doing something with several downloads at once.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{glib, pango};
use ldm_ipc::protocol::{Id, Pause, Resume, SetPriority, SetPriorityParams};
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, Priority};

use std::rc::Rc;

use super::Window;
use super::pane::Pane;
use crate::menus;

impl Window {
    pub(super) fn build_selection_header(&self) {
        let imp = self.imp();
        let cancel = gtk::Button::builder().label("Cancel").action_name("win.stop-selecting").build();
        let all = gtk::Button::builder()
            .icon_name("edit-select-all-symbolic")
            .tooltip_text("Select All")
            .action_name("win.select-all")
            .build();
        imp.selection_header.set_title_widget(Some(&imp.selection_title));
        imp.selection_header.set_show_start_title_buttons(false);
        imp.selection_header.set_show_end_title_buttons(false);
        imp.selection_header.pack_start(&cancel);
        imp.selection_header.pack_end(&all);
        imp.selection_header.set_visible(false);

        let content = |icon: &str, label: &str| {
            // Not an `AdwButtonContent`: its label names the button, also when it is empty.
            let text = gtk::Label::builder().label(label).ellipsize(pango::EllipsizeMode::End).build();
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            content.append(&gtk::Image::from_icon_name(icon));
            content.append(&text);
            imp.selection_labels.borrow_mut().push(text);
            content
        };
        let button = |icon: &str, label: &str, action: &str| {
            let button =
                gtk::Button::builder().child(&content(icon, label)).action_name(action).tooltip_text(label);
            let button = button.css_classes(["flat"]).build();
            button.update_property(&[gtk::accessible::Property::Label(label)]);
            button
        };
        let priority = gtk::MenuButton::builder()
            .child(&content("priority-high-symbolic", "Priority"))
            .menu_model(&menus::selected_priority_menu())
            .tooltip_text("Priority")
            .direction(gtk::ArrowType::Up)
            .css_classes(["flat"])
            .build();
        priority.update_property(&[gtk::accessible::Property::Label("Priority")]);
        let bar = &imp.selection_bar;
        bar.pack_start(&button("media-playback-start-symbolic", "Resume", "win.resume-selected"));
        bar.pack_start(&button("media-playback-pause-symbolic", "Pause", "win.pause-selected"));
        bar.pack_start(&priority);
        bar.pack_end(&button("user-trash-symbolic", "Remove", "win.remove-current"));
        bar.pack_end(&button("folder-symbolic", "Move", "win.move-current"));
    }

    fn selected_ids(&self) -> Vec<DownloadId> {
        let selected = self.selection().selection();
        (0..selected.size())
            .filter_map(|index| self.download_at(selected.nth(index as u32)))
            .map(|download| download.info().id)
            .collect()
    }

    /// Everything that is selected, or else what has the focus or is shown next to the list.
    pub(super) fn current(&self) -> Vec<Rc<DownloadInfo>> {
        let imp = self.imp();
        let ids = if self.selecting() {
            self.selected_ids()
        } else if let Some(info) = self.focused_row().and_then(|row| row.info()) {
            vec![info.id]
        } else if let Some(Pane::Details(id)) = imp.pane.get() {
            vec![id]
        } else {
            Vec::new()
        };
        ids.into_iter().filter_map(|id| imp.downloads.get(id)).collect()
    }

    pub(super) fn start_selecting(&self) {
        if !self.selecting() {
            // A row that was only highlighted was not chosen for this.
            self.selection().unselect_all();
            self.set_selecting(true);
            self.selecting_changed();
        }
    }

    pub(super) fn stop_selecting(&self) {
        if self.selecting() {
            self.set_selecting(false);
            self.selection().unselect_all();
            self.selecting_changed();
        }
    }

    pub(super) fn select_all(&self) {
        self.set_selecting(true);
        self.selection().select_all();
        self.selecting_changed();
    }

    fn selecting_changed(&self) {
        let imp = self.imp();
        let selecting = self.selecting();
        imp.header.set_visible(!selecting);
        imp.selection_header.set_visible(selecting);
        imp.view.set_reveal_bottom_bars(selecting);
        self.place_buttons();
        self.show_browser_hint(!self.visible_infos().is_empty());
        self.show_selection();
        self.list().grab_focus();
    }

    pub(super) fn selection_changed(&self) {
        let selected = self.selection().selection().size();
        if self.selecting() {
            return self.show_selection();
        }
        if selected > 1 {
            // With Ctrl or Shift and a click or an arrow key.
            self.set_selecting(true);
            return self.selecting_changed();
        }
        let is_showing_details = matches!(self.imp().pane.get(), Some(Pane::Details(_)));
        if selected == 1 && is_showing_details && self.is_split() {
            // The arrow keys leaf through the details.
            let id = self.selected_ids()[0];
            if self.imp().pane.get() != Some(Pane::Details(id)) {
                self.open_details(id);
            }
        }
    }

    pub(super) fn show_selection(&self) {
        let infos = if self.selecting() { self.current() } else { Vec::new() };
        let title = match infos.len() {
            0 => "Select Downloads".to_owned(),
            1 => "1 Selected".into(),
            count => format!("{count} Selected"),
        };
        self.imp().selection_title.set_title(&title);
        let any = |test: fn(&DownloadInfo) -> bool| infos.iter().any(|info| test(info));
        self.enable("pause-selected", any(|info| info.state.can_pause()));
        self.enable("resume-selected", any(|info| info.state.can_resume()));
        self.enable("selected-priority", any(can_have_priority));
        self.enable("remove-current", !self.selecting() || !infos.is_empty());
        self.enable("move-current", any(menus::can_move));
    }

    pub(super) fn pause_current(&self) {
        for info in self.current().iter().filter(|info| info.state.can_pause()) {
            self.send::<Pause>(Id { id: info.id });
        }
    }

    pub(super) fn resume_current(&self) {
        for info in self.current().iter().filter(|info| info.state.can_resume()) {
            self.send::<Resume>(Id { id: info.id });
        }
    }

    /// One key for both.
    pub(super) fn toggle_current(&self) {
        if self.current().iter().any(|info| info.state.can_pause()) {
            self.pause_current();
        } else {
            self.resume_current();
        }
    }

    pub(super) fn set_priority_of_current(&self, change: impl Fn(Priority) -> Priority) {
        for info in self.current().iter().filter(|info| can_have_priority(info)) {
            let priority = change(info.priority);
            if priority != info.priority {
                self.set_priority(info.id, priority);
            }
        }
    }

    pub(super) fn set_priority(&self, id: DownloadId, priority: Priority) {
        self.send::<SetPriority>(SetPriorityParams { id, priority });
    }

    pub(super) fn change_selected_priority(&self, name: Option<&glib::Variant>) {
        if let Some(priority) = name.and_then(menus::read_priority) {
            self.set_priority_of_current(|_| priority);
        }
    }
}

fn can_have_priority(info: &DownloadInfo) -> bool {
    !info.state.is_finished() && info.state != DownloadState::Seeding
}

pub fn higher(priority: Priority) -> Priority {
    match priority {
        Priority::Low => Priority::Normal,
        _ => Priority::High,
    }
}

pub fn lower(priority: Priority) -> Priority {
    match priority {
        Priority::High => Priority::Normal,
        _ => Priority::Low,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priorities_have_ends() {
        use Priority::*;
        assert_eq!([Low, Normal, High].map(higher), [Normal, High, High]);
        assert_eq!([Low, Normal, High].map(lower), [Low, Low, Normal]);
    }
}
