//! What a download is, how far it is, and what can be done now.

use std::cell::RefCell;

use adw::prelude::*;
use gtk::pango;
use ldm_ipc::types::{DownloadInfo, DownloadState, Priority};

use crate::advice::{self, Step};
use crate::menus::{self, MainAction};
use crate::row::file_icon;
use crate::widgets::{set_fraction, set_running, set_text, unbreakable, without_hyphens};

pub struct Hero {
    pub root: gtk::Box,
    icon: gtk::Image,
    name: gtk::Label,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    numbers: gtk::Box,
    amount: gtk::Label,
    time_left: gtk::Label,
    buttons: adw::WrapBox,
    shown_buttons: RefCell<Vec<Button>>,
    error: ErrorCard,
}

#[derive(Clone, Copy, PartialEq)]
struct Button {
    action: MainAction,
    is_suggested: bool,
}

struct ErrorCard {
    root: gtk::Box,
    reason: gtk::Label,
    hint: gtk::Label,
    steps: adw::WrapBox,
    shown: RefCell<Option<(u64, String)>>,
}

impl Default for Hero {
    fn default() -> Self {
        let icon = gtk::Image::builder()
            .pixel_size(32)
            .valign(gtk::Align::Start)
            .css_classes(["file-tile"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let name = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .lines(4)
            .ellipsize(pango::EllipsizeMode::Middle)
            .selectable(true)
            .css_classes(["title-3"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        without_hyphens(&name);
        // A selectable label is the first to get the focus and then selects all of its text.
        name.set_can_focus(false);
        let status = line(&["dimmed"]);
        let titles = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(3)
            .valign(gtk::Align::Center)
            .build();
        titles.append(&name);
        titles.append(&status);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        top.append(&icon);
        top.append(&titles);

        let progress = gtk::ProgressBar::new();
        progress.update_property(&[gtk::accessible::Property::Label("Progress")]);
        let amount = line(&["numeric"]);
        let time_left = line(&["numeric", "dimmed"]);
        time_left.set_xalign(1.0);
        let numbers = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        numbers.append(&amount);
        numbers.append(&time_left);

        let buttons = adw::WrapBox::builder().child_spacing(6).line_spacing(6).build();
        let error = ErrorCard::default();
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        root.append(&top);
        root.append(&error.root);
        root.append(&progress);
        root.append(&numbers);
        root.append(&buttons);
        Self {
            root,
            icon,
            name,
            status,
            progress,
            numbers,
            amount,
            time_left,
            buttons,
            shown_buttons: RefCell::default(),
            error,
        }
    }
}

fn line(classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .css_classes(classes.to_vec())
        .build()
}

impl Hero {
    pub fn show(&self, info: &DownloadInfo) {
        if self.name.text() != info.filename {
            self.name.set_text(&info.filename);
            self.icon.set_from_gicon(&file_icon(info));
        }
        set_text(&self.status, &status(info));
        self.error.show(info);

        let is_over = info.state.has_file() || info.state.is_finished();
        self.progress.set_visible(!is_over && info.fraction().is_some());
        set_fraction(&self.progress, info.fraction().unwrap_or(0.0));
        set_running(&self.progress, info.state.is_active());
        set_text(&self.amount, &unbreakable(&amount(info)));
        set_text(&self.time_left, &unbreakable(&info.text.eta));
        self.numbers.set_visible(!self.amount.text().is_empty());
        self.show_buttons(info);
    }

    fn show_buttons(&self, info: &DownloadInfo) {
        let buttons = buttons(info);
        if *self.shown_buttons.borrow() != buttons {
            self.buttons.remove_all();
            for button in &buttons {
                self.buttons.append(&labelled_button(button.action, button.is_suggested, info));
            }
            self.buttons.set_visible(!buttons.is_empty());
            self.shown_buttons.replace(buttons);
        }
        let mut child = self.buttons.first_child();
        while let Some(button) = child {
            if let Some(button) = button.downcast_ref::<gtk::Button>() {
                button.set_action_target_value(Some(&info.id.to_variant()));
            }
            child = button.next_sibling();
        }
    }
}

fn labelled_button(action: MainAction, is_suggested: bool, info: &DownloadInfo) -> gtk::Button {
    let content = adw::ButtonContent::builder().icon_name(action.icon).label(action.label).build();
    let button = gtk::Button::builder().child(&content).build();
    // The target comes first, because an action does not accept a missing one.
    button.set_action_target_value(Some(&info.id.to_variant()));
    button.set_action_name(Some(action.action));
    if is_suggested {
        button.add_css_class("suggested-action");
    }
    button
}

/// Those that help with an error are next to it.
fn buttons(info: &DownloadInfo) -> Vec<Button> {
    let quiet = |action| Button { action, is_suggested: false };
    let main = menus::main_action(info);
    let open = MainAction { icon: "document-open-symbolic", label: "Open", action: "win.open" };
    let stop =
        MainAction { icon: "media-playback-stop-symbolic", label: "Stop Seeding", action: "win.pause" };
    match info.state {
        DownloadState::Failed => Vec::new(),
        DownloadState::Completed => vec![Button { action: open, is_suggested: true }, quiet(main)],
        DownloadState::Seeding => {
            vec![Button { action: open, is_suggested: true }, quiet(main), quiet(stop)]
        }
        _ => vec![quiet(main)],
    }
}

fn status(info: &DownloadInfo) -> String {
    let mut parts = vec![match info.state {
        DownloadState::Failed => "Failed".to_owned(),
        _ => advice::plain(&info.text.status),
    }];
    match info.priority {
        _ if info.state.has_file() || info.state.is_finished() => {}
        Priority::High => parts.push("High priority".into()),
        Priority::Normal => {}
        Priority::Low => parts.push("Low priority".into()),
    }
    if info.verified {
        parts.push("Verified".into());
    }
    parts.join(" · ")
}

/// "1.2 GB of 4.7 GB · 26 %"
fn amount(info: &DownloadInfo) -> String {
    let mut text = info.text.size.clone();
    let is_over = info.state.has_file() || info.state == DownloadState::Cancelled;
    if let Some(fraction) = info.fraction().filter(|_| !is_over && !text.is_empty()) {
        // Never 100 % before it really is complete.
        text.push_str(&format!(" · {:.0}\u{a0}%", (fraction * 100.0).floor()));
    }
    text
}

impl Default for ErrorCard {
    fn default() -> Self {
        let icon = gtk::Image::builder()
            .icon_name("dialog-error-symbolic")
            .valign(gtk::Align::Start)
            .css_classes(["error"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let reason = line(&["heading"]);
        reason.set_selectable(true);
        reason.set_can_focus(false);
        let hint = line(&[]);
        let steps = adw::WrapBox::builder().child_spacing(6).line_spacing(6).margin_top(6).build();
        let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        text.append(&reason);
        text.append(&hint);
        text.append(&steps);
        let root = gtk::Box::builder().spacing(12).css_classes(["card", "error-card"]).build();
        root.append(&icon);
        root.append(&text);
        Self { root, reason, hint, steps, shown: RefCell::default() }
    }
}

impl ErrorCard {
    fn show(&self, info: &DownloadInfo) {
        let failed = info.state == DownloadState::Failed;
        self.root.set_visible(failed);
        let error = info.error.clone().unwrap_or_else(|| "it is not known why".into());
        let wanted = (info.id, error);
        if !failed || self.shown.borrow().as_ref() == Some(&wanted) {
            return;
        }
        let advice = advice::on(&wanted.1);
        self.reason.set_text(&sentence(&wanted.1));
        self.hint.set_text(advice.hint);
        self.hint.set_visible(!advice.hint.is_empty());
        self.steps.remove_all();
        for (index, &step) in advice.steps.iter().filter(|step| is_possible(**step, info)).enumerate() {
            let action = MainAction { icon: step.icon(), label: step.label(), action: step.action() };
            self.steps.append(&labelled_button(action, index == 0, info));
        }
        self.shown.replace(Some(wanted));
    }
}

/// Only web pages can be opened in a browser.
fn is_possible(step: Step, info: &DownloadInfo) -> bool {
    step != Step::OpenPage || info.url.starts_with("http")
}

/// The engine writes reasons for the middle of a sentence.
fn sentence(reason: &str) -> String {
    let reason = advice::plain(reason);
    let mut chars = reason.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::info;

    #[test]
    fn reasons_read_like_sentences() {
        assert_eq!(sentence("the server answered 404"), "The server answered 404");
        assert_eq!(sentence("No space left on device (os error 28)"), "No space left on device");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn it_is_not_complete_before_it_is() {
        let mut info =
            DownloadInfo { total: Some(1000), downloaded: 999, ..info(1, DownloadState::Downloading) };
        info.text.size = "999 B of 1.0 kB".into();
        assert_eq!(amount(&info), "999 B of 1.0 kB · 99\u{a0}%");
        info.state = DownloadState::Completed;
        assert_eq!(amount(&info), "999 B of 1.0 kB");
    }

    #[test]
    fn a_priority_only_matters_while_it_changes_something() {
        let mut info = DownloadInfo { priority: Priority::High, ..info(1, DownloadState::Downloading) };
        info.text.status = "Downloading".into();
        assert_eq!(status(&info), "Downloading · High priority");
        info.state = DownloadState::Completed;
        info.text.status = "Completed".into();
        info.verified = true;
        assert_eq!(status(&info), "Completed · Verified");
    }

    #[test]
    fn finished_downloads_are_there_to_be_opened() {
        let actions = |state| -> Vec<&str> {
            buttons(&info(1, state)).iter().map(|button| button.action.action).collect()
        };
        assert_eq!(actions(DownloadState::Completed), ["win.open", "win.show-in-folder"]);
        assert_eq!(actions(DownloadState::Seeding), ["win.open", "win.show-in-folder", "win.pause"]);
        assert_eq!(actions(DownloadState::Paused), ["win.resume"]);
        assert!(actions(DownloadState::Failed).is_empty());
    }
}
