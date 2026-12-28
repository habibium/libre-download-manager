//! Why nothing runs, why it is slow, and what happens when everything is done.

use std::time::{SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::protocol::{SetWhenDone, UpdateSettings, WhenDoneParams};
use ldm_ipc::types::{DownloadState, EngineStatus, Settings, SettingsPatch, WhenDone, format};

use super::Window;
use crate::times::moment_name;
use crate::widgets::unbreakable;

/// What the button of the banner does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Remedy {
    /// Nothing happens at the end.
    CallOff,
    FullSpeed,
    ShowHours,
}

impl Remedy {
    fn label(self) -> &'static str {
        match self {
            Self::CallOff => "_Cancel",
            Self::FullSpeed => "_Turn Off",
            Self::ShowHours => "_Change…",
        }
    }
}

/// The names in menus and in their targets.
pub const WHEN_DONE: [(WhenDone, &str, &str); 3] = [
    (WhenDone::Nothing, "nothing", "Do Nothing"),
    (WhenDone::Sleep, "sleep", "Sleep"),
    (WhenDone::ShutDown, "shut-down", "Shut Down"),
];

fn when_done_name(action: WhenDone) -> &'static str {
    WHEN_DONE.iter().find(|(known, ..)| *known == action).map_or("nothing", |(_, name, _)| name)
}

/// The most urgent one, if there is anything to say.
fn notice(
    status: &EngineStatus,
    settings: &Settings,
    queued: usize,
    running: usize,
    now: u64,
) -> Option<(String, Remedy)> {
    if let Some(at) = status.when_done_at.filter(|_| status.when_done != WhenDone::Nothing) {
        let seconds = match at.saturating_sub(now) {
            1 => "1\u{a0}second".to_owned(),
            seconds => format!("{seconds}\u{a0}seconds"),
        };
        let event = if status.when_done == WhenDone::Sleep { "Goes to sleep" } else { "Shuts down" };
        return Some((format!("{event} in {seconds}"), Remedy::CallOff));
    }
    if let Some(until) = status.waits_until.filter(|&until| until > now && queued > 0) {
        return Some((format!("Downloads wait until {}", moment_name(until)), Remedy::ShowHours));
    }
    if status.is_slow && running > 0 {
        let limit = match settings.slow_limit {
            0 => String::new(),
            limit => format!(": at most {}", unbreakable(&format::speed(limit))),
        };
        let remedy = if settings.slow_now { Remedy::FullSpeed } else { Remedy::ShowHours };
        return Some((format!("Slow mode is on{limit}"), remedy));
    }
    None
}

/// Below the title, as long as the countdown has not begun.
fn outlook(status: &EngineStatus) -> &'static str {
    match status.when_done {
        _ if status.when_done_at.is_some() => "",
        WhenDone::Nothing => "",
        WhenDone::Sleep => "Sleeps when done",
        WhenDone::ShutDown => "Shuts down when done",
    }
}

/// One that is only folded away can still be read by screen readers.
fn reveal(banner: &adw::Banner, is_shown: bool) {
    banner.set_visible(is_shown);
    banner.set_revealed(is_shown);
}

impl Window {
    pub(super) fn build_plan_banner(&self) -> adw::Banner {
        let banner = adw::Banner::builder().use_markup(false).build();
        banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |banner| {
                let is = |remedy: Remedy| banner.button_label().as_deref() == Some(remedy.label());
                if is(Remedy::CallOff) {
                    window.set_when_done(WhenDone::Nothing);
                } else if is(Remedy::FullSpeed) {
                    window.set_slow_mode(false);
                } else {
                    window.open_preferences_at("speed");
                }
            }
        ));
        banner
    }

    pub(super) fn plan_actions(&self) {
        let slow = gio::SimpleAction::new_stateful("slow-mode", None, &false.to_variant());
        slow.connect_change_state(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, state| window.set_slow_mode(state.and_then(|state| state.get()).unwrap_or(false))
        ));
        self.add_action(&slow);
        let text = Some(glib::VariantTy::STRING);
        let when_done = gio::SimpleAction::new_stateful("when-done", text, &"nothing".to_variant());
        when_done.connect_change_state(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, state| {
                let name = state.and_then(|state| state.str());
                let action = WHEN_DONE.iter().find(|(_, known, _)| Some(*known) == name);
                window.set_when_done(action.map_or(WhenDone::Nothing, |(action, ..)| *action));
            }
        ));
        self.add_action(&when_done);
    }

    fn set_slow_mode(&self, is_on: bool) {
        self.send::<UpdateSettings>(SettingsPatch { slow_now: Some(is_on), ..SettingsPatch::default() });
    }

    fn set_when_done(&self, action: WhenDone) {
        self.send::<SetWhenDone>(WhenDoneParams { action });
    }

    pub(super) fn status_changed(&self, status: EngineStatus) {
        let state = when_done_name(status.when_done).to_variant();
        self.set_action_state("when-done", &state);
        self.imp().title.set_subtitle(outlook(&status));
        let was_counting = self.imp().status.replace(status).when_done_at.is_some();
        self.show_plans();
        let banner = self.imp().plan_banner.get().unwrap();
        if !was_counting && self.imp().status.borrow().when_done_at.is_some() {
            self.imp().pages.announce(&banner.title(), gtk::AccessibleAnnouncementPriority::High);
        }
    }

    pub(super) fn set_action_state(&self, action: &str, state: &glib::Variant) {
        let action = self.lookup_action(action).and_downcast::<gio::SimpleAction>();
        action.expect("registered in set_up_actions()").set_state(state);
    }

    /// Also once a second, for the countdown.
    pub(super) fn show_plans(&self) {
        let imp = self.imp();
        let banner = imp.plan_banner.get().expect("set by build()");
        let settings = imp.settings.borrow();
        let is_connected = imp.connection.get() == super::messages::Connection::Connected;
        let Some(settings) = settings.as_ref().filter(|_| is_connected) else {
            return reveal(banner, false);
        };
        let infos = self.visible_infos();
        let count = |test: fn(DownloadState) -> bool| infos.iter().filter(|info| test(info.state)).count();
        let queued = count(|state| state == DownloadState::Queued);
        let running = count(DownloadState::is_active);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
        match notice(&imp.status.borrow(), settings, queued, running, now) {
            Some((text, remedy)) => {
                if banner.title() != text {
                    banner.set_title(&text);
                }
                banner.set_button_label(Some(remedy.label()));
                reveal(banner, true);
            }
            None => reveal(banner, false),
        }
    }

    pub(super) fn count_down(&self) {
        if self.imp().status.borrow().when_done_at.is_some() {
            self.show_plans();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn text(status: EngineStatus, queued: usize, running: usize) -> Option<(String, Remedy)> {
        notice(&status, &Settings { slow_now: true, ..Settings::default() }, queued, running, NOW)
    }

    #[test]
    fn the_countdown_is_the_most_urgent() {
        let status = |when_done, seconds| EngineStatus {
            when_done,
            when_done_at: Some(NOW + seconds),
            is_slow: true,
            waits_until: Some(NOW + 90),
        };
        let shown = |status| text(status, 1, 1).unwrap();
        assert_eq!(
            shown(status(WhenDone::ShutDown, 43)),
            ("Shuts down in 43\u{a0}seconds".into(), Remedy::CallOff)
        );
        assert_eq!(shown(status(WhenDone::Sleep, 1)).0, "Goes to sleep in 1\u{a0}second");
    }

    #[test]
    fn plans_only_matter_to_what_they_hold_up() {
        let waits = EngineStatus { waits_until: Some(NOW + 60), ..EngineStatus::default() };
        assert!(text(waits.clone(), 1, 0).unwrap().0.starts_with("Downloads wait until "));
        assert_eq!(text(waits, 0, 0), None);
        let slow = EngineStatus { is_slow: true, ..EngineStatus::default() };
        assert_eq!(
            text(slow.clone(), 0, 1),
            Some(("Slow mode is on: at most 1.0\u{a0}MB/s".into(), Remedy::FullSpeed))
        );
        assert_eq!(text(slow.clone(), 3, 0), None);
        let by_the_clock = notice(&slow, &Settings::default(), 0, 1, NOW);
        assert_eq!(by_the_clock.unwrap().1, Remedy::ShowHours);
    }

    #[test]
    fn the_title_says_what_comes_at_the_end() {
        let later = EngineStatus { when_done: WhenDone::Sleep, ..EngineStatus::default() };
        assert_eq!(outlook(&later), "Sleeps when done");
        assert_eq!(outlook(&EngineStatus { when_done_at: Some(1), ..later }), "");
        assert_eq!(when_done_name(WhenDone::ShutDown), "shut-down");
    }
}
