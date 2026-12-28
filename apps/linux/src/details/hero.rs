//! What a download is, how far it is, and what can be done now.

use std::cell::RefCell;

use adw::prelude::*;
use gtk::pango;
use ldm_ipc::types::{DownloadInfo, DownloadState, Priority};

use crate::advice::{self, Step};
use crate::menus::{self, MainAction};
use crate::row::{CLICK_AGAIN, file_icon};
use crate::widgets::{
    Notice, capitalized, set_fraction, set_running, set_text, unbreakable, without_hyphens, wrapped_label,
};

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

#[derive(Default)]
struct ErrorCard {
    notice: Notice,
    shown: RefCell<Option<Shown>>,
}

/// What decides about the text and the buttons of an error.
#[derive(PartialEq)]
struct Shown {
    id: u64,
    error: String,
    has_file: bool,
    awaits_link: bool,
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
        error.notice.root.add_css_class("card");
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        root.append(&top);
        root.append(&error.notice.root);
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
    let label = wrapped_label("");
    label.set_hexpand(true);
    label.set_css_classes(classes);
    label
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
    let suggested = |action| Button { action, is_suggested: true };
    let main = menus::main_action(info);
    let open = MainAction { icon: "document-open-symbolic", label: "Open", action: "win.open" };
    let stop =
        MainAction { icon: "media-playback-stop-symbolic", label: "Stop Seeding", action: "win.pause" };
    match info.state {
        DownloadState::Failed => Vec::new(),
        DownloadState::Completed | DownloadState::Seeding => {
            let mut buttons = vec![suggested(open), quiet(main)];
            if info.is_page {
                let icon = "video-x-generic-symbolic";
                let look = MainAction { icon, label: "Look for a Video", action: "win.look-for-video" };
                // There is little to see in the page itself.
                buttons = vec![suggested(look), quiet(open), quiet(main)];
            } else if info.unpacked.is_some() {
                let (icon, label) = ("folder-open-symbolic", "Open Unpacked Folder");
                buttons =
                    vec![suggested(MainAction { icon, label, action: "win.open-unpacked" }), quiet(main)];
            } else if menus::is_archive(&info.filename) && info.error.is_none() {
                let icon = "package-x-generic-symbolic";
                buttons.push(quiet(MainAction { icon, label: "Unpack", action: "win.unpack" }));
            }
            if info.state == DownloadState::Seeding {
                buttons.push(quiet(stop));
            }
            buttons
        }
        DownloadState::Queued if info.start_at.is_some() => {
            let change =
                MainAction { icon: "alarm-symbolic", label: "Change Time…", action: "win.start-later" };
            vec![quiet(main), quiet(change)]
        }
        DownloadState::Queued => {
            let (icon, label) = ("media-playback-start-symbolic", "Start Now");
            vec![quiet(MainAction { icon, label, action: "win.resume" }), quiet(main)]
        }
        _ => vec![quiet(main)],
    }
}

fn status(info: &DownloadInfo) -> String {
    let mut parts = vec![match info.state {
        DownloadState::Failed if info.awaits_link => "Waits for a new link".to_owned(),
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

impl ErrorCard {
    fn show(&self, info: &DownloadInfo) {
        let has_file = info.state.has_file();
        let has_failed = info.state == DownloadState::Failed;
        // Unpacking may fail although the download is complete.
        let is_shown = has_failed || has_file && info.error.is_some();
        self.notice.root.set_visible(is_shown);
        let error = info.error.clone().unwrap_or_else(|| "it is not known why".into());
        let wanted = Shown { id: info.id, error, has_file, awaits_link: info.awaits_link };
        if !is_shown || self.shown.borrow().as_ref() == Some(&wanted) {
            return;
        }
        let reason = sentence(&wanted.error);
        if has_file {
            self.notice.show("dialog-warning-symbolic", &reason, "The file itself is complete.");
        } else if info.awaits_link {
            let hint =
                "The download goes on as soon as the browser has the new link. This works for ten minutes.";
            self.notice.show("web-browser-symbolic", CLICK_AGAIN, hint);
        } else {
            self.notice.show("dialog-error-symbolic", &reason, advice::for_download(info).0);
        }
        let is_calm = has_file || info.awaits_link;
        self.notice.set_is_error(!is_calm);
        if is_calm {
            self.notice.root.remove_css_class("error-card");
        } else {
            self.notice.root.add_css_class("error-card");
        }
        self.notice.steps.remove_all();
        for (index, action) in steps(info).into_iter().enumerate() {
            self.notice.steps.append(&labelled_button(action, index == 0 && !has_file, info));
        }
        self.shown.replace(Some(wanted));
    }
}

fn steps(info: &DownloadInfo) -> Vec<MainAction> {
    let action = |step: Step| MainAction { icon: step.icon(), label: step.label(), action: step.action() };
    if info.state.has_file() {
        let icon = "package-x-generic-symbolic";
        let again = MainAction { icon, label: "Unpack Again", action: "win.unpack" };
        return if menus::is_archive(&info.filename) { vec![again] } else { Vec::new() };
    }
    if info.awaits_link {
        let icon = "media-playback-stop-symbolic";
        let stop = MainAction { icon, label: "Stop Waiting", action: "win.stop-waiting" };
        let again = MainAction { label: "Open the Page Again", ..action(Step::GetNewLink) };
        return vec![again, action(Step::EnterNewLink), stop];
    }
    advice::for_download(info).1.into_iter().map(action).collect()
}

/// The engine writes reasons for the middle of a sentence.
fn sentence(reason: &str) -> String {
    capitalized(&advice::plain(reason))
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
        assert_eq!(actions(DownloadState::Queued), ["win.resume", "win.pause"]);
        assert!(actions(DownloadState::Failed).is_empty());
    }
    #[test]
    fn what_can_be_opened_comes_first() {
        let first = |info: DownloadInfo| buttons(&info)[0].action.action;
        let completed = info(1, DownloadState::Completed);
        assert_eq!(first(DownloadInfo { is_page: true, ..completed.clone() }), "win.look-for-video");
        let unpacked = DownloadInfo { unpacked: Some("/a".into()), ..completed.clone() };
        assert_eq!(first(unpacked), "win.open-unpacked");
        let archive = DownloadInfo { filename: "a.zip".into(), ..completed };
        assert_eq!(buttons(&archive)[2].action.action, "win.unpack");
        // An error has this button already.
        let failed = DownloadInfo { error: Some("Not unpacked: it is damaged".into()), ..archive };
        assert_eq!((buttons(&failed).len(), steps(&failed)[0].label), (2, "Unpack Again"));
    }

    #[test]
    fn a_download_that_waits_for_a_link_can_stop_that() {
        let info = DownloadInfo { awaits_link: true, ..info(1, DownloadState::Failed) };
        assert_eq!(steps(&info).last().unwrap().action, "win.stop-waiting");
    }
}
