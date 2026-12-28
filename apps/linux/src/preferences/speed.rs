use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::{Settings, SettingsPatch, TimeWindow};

use super::hours::HoursRows;
use super::{PreferencesDialog, group, page as make_page};

pub fn page(dialog: &PreferencesDialog) -> adw::PreferencesPage {
    let limit = dialog.speed_limit(
        "Limit Download Speed",
        "Applies to all downloads together",
        |settings| settings.speed_limit,
        |patch, limit| patch.speed_limit = Some(limit),
    );
    let slow = dialog.switch(
        "Slow Mode Now",
        "Leaves the line to others. Also in the main menu",
        |settings| settings.slow_now,
        |patch, is_slow| patch.slow_now = Some(is_slow),
    );
    let slow_limit = dialog.speed_limit(
        "Limit in Slow Mode",
        "Takes the place of the usual limit",
        |settings| settings.slow_limit,
        |patch, limit| patch.slow_limit = Some(limit),
    );
    // Slow mode without a limit would be none.
    slow_limit.toggle.set_visible(false);
    slow_limit.value.set_title("Slow Speed");
    let slow_hours = hours(
        dialog,
        "Slow Mode at Certain Times",
        "Such as while you work",
        |settings| settings.slow_hours,
        |patch, hours| patch.slow_hours = Some(hours),
    );
    let download_hours = hours(
        dialog,
        "Only Download at Certain Times",
        "Otherwise downloads wait, except for those that you start by hand",
        |settings| settings.download_hours,
        |patch, hours| patch.download_hours = Some(hours),
    );
    let rows = |first: &[&gtk::Widget], hours: &HoursRows| -> Vec<gtk::Widget> {
        first.iter().map(|&row| row.clone()).chain(hours.rows()).collect()
    };
    let slow_rows = rows(&[slow.upcast_ref(), slow_limit.value.upcast_ref()], &slow_hours);
    let download_rows = rows(&[], &download_hours);
    make_page(&[
        &group("Limit", "", &[limit.toggle.upcast_ref(), limit.value.upcast_ref()]),
        &group(
            "Slow Mode",
            "Its speed takes the place of the usual limit",
            &slow_rows.iter().collect::<Vec<_>>(),
        ),
        &group("Hours for Downloads", "", &download_rows.iter().collect::<Vec<_>>()),
    ])
}

fn hours(
    dialog: &PreferencesDialog,
    title: &str,
    subtitle: &str,
    get: fn(&Settings) -> TimeWindow,
    set: fn(&mut SettingsPatch, TimeWindow),
) -> HoursRows {
    let rows = HoursRows::new(
        title,
        subtitle,
        glib::clone!(
            #[weak]
            dialog,
            move |hours| dialog.change(|patch| set(patch, hours))
        ),
    );
    dialog.on_load({
        let rows = rows.clone();
        move |settings| rows.show(&get(settings))
    });
    dialog.on_close({
        let rows = rows.clone();
        move || rows.commit()
    });
    rows
}
