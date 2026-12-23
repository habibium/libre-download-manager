//! All downloads together: speed, traffic by day, and space on the drive.

mod calendar;
mod total;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::types::{Stats, format};

use crate::chart::{Chart, Day, DaysFigure, KeyFigure, SpeedFigure};
use crate::widgets::{Stat, card, dim_label, scrolling, set_fraction, set_text, wrapping};

pub use total::{Queue, TotalSpeed};

const DAYS: usize = 31;
const WEEK: usize = 7;

mod imp {
    use super::*;

    pub struct StatisticsPage {
        pub close: gtk::Button,
        pub now: Stat,
        pub receiving: Stat,
        pub sending: Stat,
        pub average: Stat,
        pub highest: Stat,
        pub speed: Chart,
        pub today: Stat,
        pub week: Stat,
        pub month: Stat,
        pub sent: Stat,
        pub days: Chart,
        pub space_group: adw::PreferencesGroup,
        pub space: gtk::ProgressBar,
        pub free: Stat,
        pub needed: Stat,
        pub space_note: gtk::Label,
        pub total: Stat,
        pub total_files: Stat,
        pub total_sent: Stat,
    }

    impl Default for StatisticsPage {
        fn default() -> Self {
            let stat = |name| Stat::new(name, None);
            Self {
                close: gtk::Button::default(),
                now: stat("Now"),
                receiving: Stat::new("Receiving", Some(KeyFigure::Received)),
                sending: Stat::new("Sending", Some(KeyFigure::Sent)),
                average: stat("Average"),
                highest: stat("Highest"),
                speed: Chart::default(),
                today: stat("Today"),
                week: stat("7 days"),
                month: stat("31 days"),
                sent: stat("Sent in 31 days"),
                days: Chart::default(),
                space_group: adw::PreferencesGroup::default(),
                space: gtk::ProgressBar::default(),
                free: stat("Free"),
                needed: stat("Still needed by the queue"),
                space_note: dim_label(""),
                total: stat("Downloaded"),
                total_files: stat("Files"),
                total_sent: stat("Sent"),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatisticsPage {
        const NAME: &'static str = "LdmStatisticsPage";
        type Type = super::StatisticsPage;
        type ParentType = adw::NavigationPage;
    }

    impl ObjectImpl for StatisticsPage {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().build();
        }
    }
    impl WidgetImpl for StatisticsPage {}
    impl NavigationPageImpl for StatisticsPage {}
}

glib::wrapper! {
    pub struct StatisticsPage(ObjectSubclass<imp::StatisticsPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for StatisticsPage {
    fn default() -> Self {
        glib::Object::builder().property("title", "Statistics").build()
    }
}

impl StatisticsPage {
    fn build(&self) {
        let imp = self.imp();
        imp.close.set_icon_name("sidebar-show-right-symbolic");
        imp.close.set_tooltip_text(Some("Close Statistics"));
        imp.close.set_action_name(Some("win.close-pane"));
        let header = adw::HeaderBar::new();
        header.pack_start(&imp.close);

        let row = |stats: &[&Stat]| wrapping(stats.iter().map(|stat| stat.root.clone()), 30);
        let group = |title: &str, card: &gtk::Box| {
            let group = adw::PreferencesGroup::builder().title(title).build();
            group.add(card);
            group
        };
        let speeds = row(&[&imp.now, &imp.receiving, &imp.sending, &imp.average, &imp.highest]);
        let traffic = row(&[&imp.today, &imp.week, &imp.month, &imp.sent]);
        let totals = row(&[&imp.total, &imp.total_files, &imp.total_sent]);
        let space = row(&[&imp.free, &imp.needed]);
        imp.space.add_css_class("share");
        imp.space
            .update_property(&[gtk::accessible::Property::Label("Part of the free space that is needed")]);
        imp.space_group.set_title("Free Space");
        imp.space_group.add(&card(&[
            space.upcast_ref(),
            imp.space.upcast_ref(),
            imp.space_note.upcast_ref(),
        ]));

        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(24).build();
        content.append(&group("Speed", &card(&[speeds.upcast_ref(), imp.speed.upcast_ref()])));
        content.append(&group("Downloaded Each Day", &card(&[traffic.upcast_ref(), imp.days.upcast_ref()])));
        content.append(&imp.space_group);
        content.append(&group("Since the First Start", &card(&[totals.upcast_ref()])));

        let view = adw::ToolbarView::builder().content(&scrolling(&content)).build();
        view.add_top_bar(&header);
        self.set_child(Some(&view));
        self.show(&Stats::default(), &Queue::default());
    }

    pub fn set_closable(&self, closable: bool) {
        self.imp().close.set_visible(closable);
    }

    pub fn show(&self, stats: &Stats, queue: &Queue) {
        let imp = self.imp();
        let is_sending = stats.upload_history.iter().any(|&speed| speed > 0);
        let speed = |value: u64, shown: bool| shown.then(|| format::speed(value));
        imp.now.set(speed(stats.speed, !is_sending).as_deref());
        imp.receiving.set(speed(stats.speed, is_sending).as_deref());
        imp.sending.set(speed(stats.upload_speed, is_sending).as_deref());
        let average = average_while_busy(&stats.speed_history);
        imp.average.set(average.map(format::speed).as_deref());
        let highest = stats.speed_history.iter().copied().max().filter(|&highest| highest > 0);
        imp.highest.set(highest.map(format::speed).as_deref());
        imp.speed.show(SpeedFigure {
            received: full_history(&stats.speed_history),
            sent: stats.upload_history.clone(),
            limit: queue.speed_limit,
            average,
            is_live: true,
            is_compact: false,
        });

        let days = glib::DateTime::now_local().map_or_else(
            |_| Vec::new(),
            |now| calendar::days(&stats.hours, now.to_unix(), &glib::TimeZone::local(), DAYS),
        );
        imp.today.set(Some(&downloaded(&days, 1)));
        imp.week.set(Some(&downloaded(&days, WEEK)));
        imp.month.set(Some(&downloaded(&days, DAYS)));
        let sent = days.iter().map(|day| day.uploaded).sum::<u64>();
        imp.sent.set((sent > 0).then(|| format::size(sent)).as_deref());
        imp.days.show(DaysFigure { days });

        imp.total.set(Some(&format::size(stats.total_downloaded)));
        imp.total_files.set(Some(&stats.total_files.to_string()));
        let sent = stats.total_uploaded;
        imp.total_sent.set((sent > 0).then(|| format::size(sent)).as_deref());
        self.show_space(stats.free_space, queue.needed);
    }

    fn show_space(&self, free: Option<u64>, needed: u64) {
        let imp = self.imp();
        imp.space_group.set_visible(free.is_some());
        let Some(free) = free else { return };
        imp.free.set(Some(&format::size(free)));
        imp.needed.set(Some(&format::size(needed)));
        let suffices = needed <= free;
        set_fraction(&imp.space, if needed == 0 { 0.0 } else { (needed as f64 / free as f64).min(1.0) });
        if suffices {
            imp.space.remove_css_class("over");
        } else {
            imp.space.add_css_class("over");
        }
        let missing = format::size(needed.saturating_sub(free));
        let note = format!("{missing} are missing. Free up space or remove downloads from the queue.");
        set_text(&imp.space_note, if suffices { "" } else { &note });
        imp.space_note.set_visible(!suffices);
    }
}

fn downloaded(days: &[Day], count: usize) -> String {
    format::size(days.iter().rev().take(count).map(|day| day.downloaded).sum())
}

/// Pauses say nothing about the speed.
fn average_while_busy(history: &[u64]) -> Option<u64> {
    let busy = history.iter().filter(|&&speed| speed > 0);
    let count = busy.clone().count() as u64;
    busy.sum::<u64>().checked_div(count)
}

/// Before the first download there is a line at zero instead of no graph at all.
fn full_history(history: &[u64]) -> Vec<u64> {
    let missing = ldm_ipc::types::HISTORY_SECONDS.saturating_sub(history.len());
    std::iter::repeat_n(0, missing).chain(history.iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_do_not_lower_the_average() {
        assert_eq!(average_while_busy(&[0, 4, 0, 8, 0]), Some(6));
        assert_eq!(average_while_busy(&[0, 0]), None);
        assert_eq!(average_while_busy(&[]), None);
    }

    #[test]
    fn a_new_engine_has_a_history_of_nothing() {
        let history = full_history(&[7, 8]);
        assert_eq!(history.len(), 300);
        assert_eq!(history[297..], [0, 7, 8]);
        assert_eq!(full_history(&[1; 300]), [1; 300]);
    }

    #[test]
    fn a_week_ends_today() {
        let days: Vec<Day> = (1..=31).map(|n| Day { downloaded: n * 1000, ..Day::default() }).collect();
        assert_eq!(downloaded(&days, 1), "31.0 kB");
        assert_eq!(downloaded(&days, 7), "196.0 kB");
        assert_eq!(downloaded(&days, 31), "496.0 kB");
    }
}
