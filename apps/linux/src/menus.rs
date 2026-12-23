//! Menus, and what can be done with a download in which state.

use gtk::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, Kind, Priority};

use crate::advice;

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
            let step = advice::on(info.error.as_deref().unwrap_or_default()).steps[0];
            (step.icon(), step.label(), step.action())
        }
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
    let resume = match state {
        DownloadState::Failed => "Retry",
        DownloadState::Cancelled => "Download Again",
        _ => "Resume",
    };
    let pause = if state == DownloadState::Seeding { "Stop Seeding" } else { "Pause" };
    let main = section(&[
        (has_file, "Open", "win.open"),
        (has_file, "Show in Folder", "win.show-in-folder"),
        (state.can_pause(), pause, "win.pause"),
        (state.can_resume(), resume, "win.resume"),
    ]);
    menu.append_section(None, &main);
    if !state.is_finished() && !has_file {
        let section = section(&[(true, "Limit Speed…", "win.limit-speed")]);
        section.insert_submenu(0, Some("Priority"), &priority_menu(info.id));
        menu.append_section(None, &section);
    }
    let copy = if info.kind == Kind::Torrent { "Copy Magnet Link" } else { "Copy Link" };
    let has_link = !info.url.is_empty();
    menu.append_section(None, &section(&[(has_link, copy, "win.copy-link")]));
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
    let menu = gio::Menu::new();
    for entries in [
        &[
            ("Pause All", "win.pause-all"),
            ("Resume All", "win.resume-all"),
            ("Clear Finished", "win.clear-finished"),
            ("Select Several", "win.select"),
        ][..],
        &[
            ("Statistics", "win.statistics"),
            ("Add Torrent File…", "win.add-torrent"),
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
                "Copy Link",
                "Cancel",
                "Remove From List"
            ]
        );
        assert_eq!(
            offers(Completed),
            ["Open", "Show in Folder", "Copy Link", "Remove From List", "Move File to Trash"]
        );
        assert!(offers(Seeding).contains(&"Stop Seeding".to_owned()));
        assert!(offers(Failed).contains(&"Retry".to_owned()));
        assert!(!offers(Cancelled).contains(&"Cancel".to_owned()));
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
