//! Menus, and what can be done with a download in which state.

use gtk::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, Kind, Priority, QueueMove};

use crate::advice;
use crate::window::WHEN_DONE;

pub const PRIORITIES: [Priority; 3] = [Priority::High, Priority::Normal, Priority::Low];

pub fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::High => "High",
        Priority::Normal => "Normal",
        Priority::Low => "Low",
    }
}

fn priority_name(priority: Priority) -> &'static str {
    match priority {
        Priority::High => "high",
        Priority::Normal => "normal",
        Priority::Low => "low",
    }
}

/// Parameter and state of `win.priority`. The state is the priority of the download whose menu is open,
/// so that the menu shows it.
pub fn priority_target(id: DownloadId, priority: Priority) -> glib::Variant {
    (id, priority_name(priority)).to_variant()
}

pub fn read_priority_target(target: &glib::Variant) -> Option<(DownloadId, Priority)> {
    let (id, name) = target.get::<(DownloadId, String)>()?;
    let priority = PRIORITIES.into_iter().find(|&priority| priority_name(priority) == name)?;
    Some((id, priority))
}

pub const QUEUE_MOVES: [(QueueMove, &str, &str); 4] = [
    (QueueMove::First, "first", "To the Top"),
    (QueueMove::Earlier, "earlier", "Move Up"),
    (QueueMove::Later, "later", "Move Down"),
    (QueueMove::Last, "last", "To the End"),
];

pub fn read_queue_move(target: &glib::Variant) -> Option<(DownloadId, QueueMove)> {
    let (id, name) = target.get::<(DownloadId, String)>()?;
    let (to, ..) = QUEUE_MOVES.into_iter().find(|(_, known, _)| *known == name)?;
    Some((id, to))
}

/// The engine reads these. It goes by the name as well, because many other files are archives inside.
pub fn is_archive(filename: &str) -> bool {
    const ENDINGS: [&str; 12] =
        [".zip", ".7z", ".tar", ".gz", ".tgz", ".bz2", ".tbz", ".tbz2", ".xz", ".txz", ".zst", ".tzst"];
    let name = filename.to_ascii_lowercase();
    ENDINGS.iter().any(|ending| name.len() > ending.len() && name.ends_with(ending))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainAction {
    pub icon: &'static str,
    pub label: &'static str,
    pub action: &'static str,
}

/// For the button that is always in reach.
pub fn main_action(info: &DownloadInfo) -> MainAction {
    let (icon, label, action) = match info.state {
        DownloadState::Completed | DownloadState::Seeding => {
            ("folder-open-symbolic", "Show in Folder", "win.show-in-folder")
        }
        DownloadState::Paused => ("media-playback-start-symbolic", "Resume", "win.resume"),
        DownloadState::Cancelled => ("view-refresh-symbolic", "Download Again", "win.resume"),
        DownloadState::Failed => {
            let (_, steps) = advice::for_download(info);
            let step = steps.first().copied().unwrap_or(advice::Step::Retry);
            (step.icon(), step.label(), step.action())
        }
        DownloadState::Queued if info.start_at.is_some() => {
            ("media-playback-start-symbolic", "Start Now", "win.resume")
        }
        DownloadState::Processing => ("media-playback-stop-symbolic", "Stop", "win.pause"),
        _ if is_live(info) => ("media-playback-stop-symbolic", "Finish Recording", "win.pause"),
        _ => ("media-playback-pause-symbolic", "Pause", "win.pause"),
    };
    MainAction { icon, label, action }
}

/// Call right before it opens.
pub fn for_download(widget: &impl IsA<gtk::Widget>, info: &DownloadInfo) -> gio::Menu {
    let action = widget
        .root()
        .and_dynamic_cast::<gio::ActionMap>()
        .ok()
        .and_then(|window| window.lookup_action("priority"))
        .and_downcast::<gio::SimpleAction>();
    if let Some(action) = action {
        action.set_state(&priority_target(info.id, info.priority));
    }
    download_menu(info)
}

pub fn download_menu(info: &DownloadInfo) -> gio::Menu {
    let state = info.state;
    let menu = gio::Menu::new();
    let section = |entries: &[(bool, &str, &str)]| {
        let section = gio::Menu::new();
        for (_, label, action) in entries.iter().filter(|(shown, ..)| *shown) {
            section.append_item(&item(label, action, &info.id.to_variant()));
        }
        section
    };

    let has_file = state.has_file();
    let is_queued = state == DownloadState::Queued;
    let resume = match state {
        DownloadState::Failed => "Retry",
        DownloadState::Cancelled => "Download Again",
        _ => "Resume",
    };
    let pause = match state {
        DownloadState::Seeding => "Stop Seeding",
        DownloadState::Processing => "Stop",
        _ if is_live(info) => "Finish Recording",
        _ => "Pause",
    };
    let can_unpack = has_file && info.unpacked.is_none() && is_archive(&info.filename);
    menu.append_section(
        None,
        &section(&[
            (has_file, "Open", "win.open"),
            (info.unpacked.is_some(), "Open Unpacked Folder", "win.open-unpacked"),
            (has_file, "Show in Folder", "win.show-in-folder"),
            (can_unpack, "Unpack", "win.unpack"),
            (info.is_page && has_file, "Look for a Video", "win.look-for-video"),
            (info.needs_new_link && !info.awaits_link, "Get New Link", "win.get-new-link"),
            (info.awaits_link, "Stop Waiting for a Link", "win.stop-waiting"),
            (is_queued, "Start Now", "win.resume"),
            (state.can_pause(), pause, "win.pause"),
            (state.can_resume(), resume, "win.resume"),
        ]),
    );
    if !has_file && state != DownloadState::Cancelled {
        let is_waiting_or_running = !state.is_finished();
        let time = if info.start_at.is_some() { "Change Time…" } else { "Start Later…" };
        let section = section(&[
            (is_waiting_or_running, "Limit Speed…", "win.limit-speed"),
            (state != DownloadState::Processing, time, "win.start-later"),
        ]);
        if is_queued {
            section.insert_submenu(0, Some("Place in the Queue"), &queue_menu(info.id));
        }
        if is_waiting_or_running {
            section.insert_submenu(0, Some("Priority"), &priority_menu(info.id));
        }
        menu.append_section(None, &section);
    }
    let copy = if info.kind == Kind::Torrent { "Copy Magnet Link" } else { "Copy Link" };
    let can_move = can_move(info);
    let can_have_other_link = info.kind == Kind::Http && !has_file && state != DownloadState::Processing;
    menu.append_section(
        None,
        &section(&[
            (can_move, "Rename…", "win.rename"),
            (can_move, "Move to Folder…", "win.move"),
            (can_have_other_link, "Enter New Link…", "win.enter-new-link"),
            (!info.url.is_empty(), copy, "win.copy-link"),
        ]),
    );
    menu.append_section(
        None,
        &section(&[
            (state.can_cancel(), "Cancel", "win.cancel"),
            (true, "Remove From List", "win.remove"),
            (has_file, "Move File to Trash", "win.trash"),
        ]),
    );
    menu
}

/// Only the length of a live stream stays unknown. Pausing it ends the recording with a finished file.
fn is_live(info: &DownloadInfo) -> bool {
    info.kind == Kind::Media && info.total.is_none() && info.state == DownloadState::Downloading
}

/// The engine only moves a video when it is there.
pub fn can_move(info: &DownloadInfo) -> bool {
    info.kind != Kind::Media || info.state.has_file()
}

fn queue_menu(id: DownloadId) -> gio::Menu {
    let menu = gio::Menu::new();
    for (_, name, label) in QUEUE_MOVES {
        menu.append_item(&item(label, "win.move-in-queue", &(id, name).to_variant()));
    }
    menu
}

fn priority_menu(id: DownloadId) -> gio::Menu {
    let menu = gio::Menu::new();
    for priority in PRIORITIES {
        menu.append_item(&item(priority_label(priority), "win.priority", &priority_target(id, priority)));
    }
    menu
}

/// For everything that is selected.
pub fn selected_priority_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for priority in PRIORITIES {
        let target = priority_name(priority).to_variant();
        menu.append_item(&item(priority_label(priority), "win.selected-priority", &target));
    }
    menu
}

pub fn read_priority(name: &glib::Variant) -> Option<Priority> {
    let name = name.str()?;
    PRIORITIES.into_iter().find(|&priority| priority_name(priority) == name)
}

fn item(label: &str, action: &str, target: &glib::Variant) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(target));
    item
}

pub fn main_menu() -> gio::Menu {
    let when_done = gio::Menu::new();
    for (_, name, label) in WHEN_DONE {
        when_done.append_item(&item(label, "win.when-done", &name.to_variant()));
    }
    let menu = gio::Menu::new();
    for entries in [
        &[
            ("Pause All", "win.pause-all"),
            ("Resume All", "win.resume-all"),
            ("Clear Finished", "win.clear-finished"),
            ("Select Several", "win.select"),
        ][..],
        &[("Slow Mode", "win.slow-mode")],
        &[
            ("Links on a Page…", "win.page-links"),
            ("Add Torrent File…", "win.add-torrent"),
            ("Statistics", "win.statistics"),
            ("Take Over Browser Downloads", "win.browser-help"),
        ],
        &[
            ("Preferences", "win.preferences"),
            ("Keyboard Shortcuts", "win.shortcuts"),
            ("About Libre Download Manager", "win.about"),
        ],
        &[("Quit and Stop Downloads", "win.stop-engine")],
    ] {
        let section = gio::Menu::new();
        for (label, action) in entries {
            section.append(Some(label), Some(action));
        }
        if entries[0].1 == "win.slow-mode" {
            section.append_submenu(Some("When Everything Is Done"), &when_done);
        }
        menu.append_section(None, &section);
    }
    menu
}

#[cfg(test)]
mod tests {
    use DownloadState::*;

    use super::*;
    use crate::model::tests::info;

    fn labels(menu: &gio::MenuModel) -> Vec<String> {
        (0..menu.n_items())
            .flat_map(|index| {
                let label = menu.item_attribute_value(index, gio::MENU_ATTRIBUTE_LABEL, None);
                let linked = [gio::MENU_LINK_SECTION, gio::MENU_LINK_SUBMENU]
                    .into_iter()
                    .filter_map(move |link| menu.item_link(index, link))
                    .flat_map(|menu| labels(&menu));
                label.and_then(|label| label.get()).into_iter().chain(linked).collect::<Vec<String>>()
            })
            .collect()
    }

    #[test]
    fn menus_offer_what_is_possible() {
        let offers = |state| labels(download_menu(&info(1, state)).upcast_ref());
        assert_eq!(
            offers(Downloading),
            [
                "Pause",
                "Priority",
                "High",
                "Normal",
                "Low",
                "Limit Speed…",
                "Start Later…",
                "Rename…",
                "Move to Folder…",
                "Enter New Link…",
                "Copy Link",
                "Cancel",
                "Remove From List"
            ]
        );
        assert_eq!(
            offers(Completed),
            [
                "Open",
                "Show in Folder",
                "Rename…",
                "Move to Folder…",
                "Copy Link",
                "Remove From List",
                "Move File to Trash"
            ]
        );
        assert!(offers(Seeding).contains(&"Stop Seeding".to_owned()));
        assert!(offers(Failed).contains(&"Retry".to_owned()));
        assert!(!offers(Cancelled).contains(&"Cancel".to_owned()));
    }

    #[test]
    fn what_is_known_of_a_download_decides_what_it_offers() {
        let offers = |info: DownloadInfo| labels(download_menu(&info).upcast_ref());
        let has = |info: DownloadInfo, label: &str| offers(info).iter().any(|offer| offer == label);

        let archive = |state| DownloadInfo { filename: "photos.tar.gz".into(), ..info(1, state) };
        assert!(has(archive(Completed), "Unpack") && !has(archive(Paused), "Unpack"));
        let unpacked = DownloadInfo { unpacked: Some("/downloads/photos".into()), ..archive(Completed) };
        assert!(has(unpacked.clone(), "Open Unpacked Folder") && !has(unpacked, "Unpack"));

        let planned = DownloadInfo { start_at: Some(1), ..info(1, Queued) };
        assert_eq!(main_action(&planned).label, "Start Now");
        for label in ["Start Now", "Change Time…", "Place in the Queue", "Move Up", "To the End"] {
            assert!(has(planned.clone(), label), "{label}");
        }
        assert!(!has(info(1, Paused), "Place in the Queue") && has(info(1, Paused), "Start Later…"));

        let expired = DownloadInfo { needs_new_link: true, ..info(1, Failed) };
        assert!(has(expired.clone(), "Get New Link"));
        assert!(has(DownloadInfo { awaits_link: true, ..expired }, "Stop Waiting for a Link"));
        assert!(has(DownloadInfo { is_page: true, ..info(1, Completed) }, "Look for a Video"));

        let video = |state| DownloadInfo { kind: Kind::Media, ..info(1, state) };
        assert!(!has(video(Downloading), "Rename…") && has(video(Completed), "Rename…"));
        assert!(!has(video(Failed), "Enter New Link…"));
        assert_eq!(main_action(&video(Downloading)).label, "Pause");
        let live = DownloadInfo { total: None, ..video(Downloading) };
        assert!(main_action(&live).label == "Finish Recording" && !has(live, "Pause"));
    }

    #[test]
    fn archives_are_known_by_their_ending() {
        for name in ["a.zip", "A.TAR.XZ", "a.7z", "a.tgz", "notes.txt.gz"] {
            assert!(is_archive(name), "{name}");
        }
        for name in ["a.rar", "a.docx", "zip", ".zip", "a.iso", ""] {
            assert!(!is_archive(name), "{name}");
        }
    }

    #[test]
    fn places_in_the_queue_survive_the_way_through_a_menu() {
        assert_eq!(read_queue_move(&(7u64, "later").to_variant()), Some((7, QueueMove::Later)));
        assert_eq!(read_queue_move(&(7u64, "never").to_variant()), None);
    }

    #[test]
    fn the_button_of_a_failed_download_helps_with_its_error() {
        let failed = |error: &str| DownloadInfo { error: Some(error.into()), ..info(1, Failed) };
        assert_eq!(main_action(&failed("No space left on device")).action, "win.free-space");
        assert_eq!(main_action(&failed("the server answered 403 Forbidden")).action, "win.open-page");
        assert_eq!(main_action(&info(1, Failed)).action, "win.resume");
        assert_eq!(main_action(&info(1, Checking)).action, "win.pause");
    }

    #[test]
    fn priorities_survive_the_way_through_a_menu() {
        for priority in PRIORITIES {
            assert_eq!(read_priority_target(&priority_target(7, priority)), Some((7, priority)));
            assert_eq!(read_priority(&priority_name(priority).to_variant()), Some(priority));
        }
        assert_eq!(read_priority_target(&(7u64, "urgent").to_variant()), None);
    }
}
