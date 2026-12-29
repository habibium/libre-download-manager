use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::Settings;

use super::addresses::Addresses;
use super::{PreferencesDialog, group, page as make_page};
use crate::widgets::with_text;

pub fn page(dialog: &PreferencesDialog) -> adw::PreferencesPage {
    let ratio = dialog.number(
        "Send Back",
        "Part of its size that a torrent sends to others before it stops. With 0\u{a0}% it stops at once",
        0..=Settings::MAX_SEED_RATIO,
        |settings| settings.seed_ratio,
        |patch, value| patch.seed_ratio = Some(value),
    );
    ratio.adjustment().set_step_increment(10.0);
    with_text(
        &ratio,
        |value| format!("{value}\u{a0}%"),
        |text| text.trim_end_matches(['%', ' ', '\u{a0}']).parse().ok(),
    );
    let upload = dialog.speed_limit(
        "Limit Upload Speed",
        "Applies to everything that torrents send to others",
        |settings| settings.upload_limit,
        |patch, limit| patch.upload_limit = Some(limit),
    );
    let upnp = dialog.switch(
        "Ask the Router to Let Others In",
        "More people can connect to you, which often makes torrents faster",
        |settings| settings.torrent_upnp,
        |patch, asks| patch.torrent_upnp = Some(asks),
    );
    let port = dialog.number(
        "Port",
        "Where others connect to. 0 chooses a free one",
        0..=u16::MAX.into(),
        |settings| settings.torrent_port.into(),
        |patch, value| patch.torrent_port = u16::try_from(value).ok(),
    );
    let trackers = dialog.switch(
        "Use More Trackers",
        "Finds more people for public torrents. Private ones are left alone",
        |settings| settings.extra_trackers,
        |patch, uses| patch.extra_trackers = Some(uses),
    );
    let lists = Addresses::new(
        "Lists of Trackers",
        "Addresses of lists with one tracker per line, which are fetched once a day",
        "Add List",
        Settings::MAX_TRACKER_LISTS,
        glib::clone!(
            #[weak]
            dialog,
            move |lists| dialog.change(|patch| patch.tracker_lists = Some(lists))
        ),
    );
    trackers.bind_property("active", &lists.root, "sensitive").sync_create().build();
    let lists_root = lists.root.clone();
    dialog.on_load(move |settings| lists.show(&settings.tracker_lists));
    make_page(&[
        &group("Sending", "", &[ratio.upcast_ref(), upload.toggle.upcast_ref(), upload.value.upcast_ref()]),
        &group("Incoming Connections", "", &[upnp.upcast_ref(), port.upcast_ref()]),
        &group("Trackers", "", &[trackers.upcast_ref()]),
        &lists_root,
    ])
}
