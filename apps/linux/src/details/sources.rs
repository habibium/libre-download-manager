use std::cell::RefCell;

use adw::prelude::*;
use gtk::pango;
use ldm_ipc::types::{DownloadDetails, Source, SourceRole, SourceState, format};

use crate::widgets::{set_fraction, set_text};

pub struct SourcesSection {
    pub root: adw::PreferencesGroup,
    rows: RefCell<Vec<SourceRow>>,
}

struct SourceRow {
    root: adw::PreferencesRow,
    icon: gtk::Image,
    host: gtk::Label,
    description: gtk::Label,
    speed: gtk::Label,
    share: gtk::Label,
    bar: gtk::ProgressBar,
}

impl Default for SourcesSection {
    fn default() -> Self {
        let root = adw::PreferencesGroup::builder().title("Sources").build();
        Self { root, rows: RefCell::default() }
    }
}

impl SourcesSection {
    pub fn show(&self, details: &DownloadDetails) {
        let sources: Vec<&Source> = details.sources.iter().filter(|source| !source.host.is_empty()).collect();
        self.root.set_visible(!sources.is_empty());
        let mut rows = self.rows.borrow_mut();
        while rows.len() > sources.len() {
            self.root.remove(&rows.pop().expect("there are too many").root);
        }
        while rows.len() < sources.len() {
            let row = SourceRow::new();
            self.root.add(&row.root);
            rows.push(row);
        }
        let everything = details.sources.iter().map(|source| source.downloaded).sum::<u64>();
        for (row, source) in rows.iter().zip(&sources) {
            // The only source has everything anyway, and one that never worked nothing.
            let has_part = source.downloaded > 0 || source.state == SourceState::Active;
            let share = (sources.len() > 1 && everything > 0 && has_part)
                .then(|| source.downloaded as f64 / everything as f64);
            row.show(source, share);
        }
    }
}

impl SourceRow {
    fn new() -> Self {
        let icon =
            gtk::Image::builder().pixel_size(16).accessible_role(gtk::AccessibleRole::Presentation).build();
        let host =
            gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(pango::EllipsizeMode::Middle).build();
        let description = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .css_classes(["caption", "dimmed"])
            .build();
        let speed = gtk::Label::builder().xalign(1.0).css_classes(["numeric"]).build();
        let share = gtk::Label::builder()
            .xalign(1.0)
            .valign(gtk::Align::Start)
            .css_classes(["caption", "dimmed", "numeric"])
            .build();
        let bar = gtk::ProgressBar::builder()
            .margin_top(6)
            .css_classes(["share"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();

        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(3)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        grid.attach(&icon, 0, 0, 1, 2);
        grid.attach(&host, 1, 0, 1, 1);
        grid.attach(&speed, 2, 0, 1, 1);
        grid.attach(&description, 1, 1, 1, 1);
        grid.attach(&share, 2, 1, 1, 1);
        grid.attach(&bar, 1, 2, 2, 1);
        let root = adw::PreferencesRow::builder().activatable(false).child(&grid).build();
        Self { root, icon, host, description, speed, share, bar }
    }

    fn show(&self, source: &Source, share: Option<f64>) {
        let has_trouble = matches!(source.state, SourceState::Slow | SourceState::Failed);
        let icon = if has_trouble { "dialog-warning-symbolic" } else { "network-server-symbolic" };
        if self.icon.icon_name().as_deref() != Some(icon) {
            self.icon.set_icon_name(Some(icon));
        }
        set_text(&self.host, &source.host);
        self.host.set_tooltip_text(Some(&source.host));
        set_text(&self.description, &describe(source));
        let is_active = source.state == SourceState::Active;
        set_text(&self.speed, &if is_active { format::speed(source.speed) } else { String::new() });
        self.bar.set_visible(share.is_some());
        let percent = share.map(percent);
        set_text(&self.share, percent.as_deref().unwrap_or_default());
        set_fraction(&self.bar, share.unwrap_or(0.0));
        let spoken = [
            source.host.clone(),
            describe(source),
            self.speed.text().into(),
            percent.map(|percent| format!("{percent} of the file")).unwrap_or_default(),
        ];
        let spoken: Vec<String> = spoken.into_iter().filter(|part| !part.is_empty()).collect();
        self.root.set_title(&gtk::glib::markup_escape_text(&source.host));
        self.root
            .upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Label(&spoken.join(", "))]);
    }
}

/// Never "0 %" for something or "100 %" for less than everything.
fn percent(share: f64) -> String {
    match share * 100.0 {
        percent if percent > 0.0 && percent < 1.0 => "under 1\u{a0}%".into(),
        percent => format!("{:.0}\u{a0}%", percent.floor()),
    }
}

fn describe(source: &Source) -> String {
    let role = match source.role {
        SourceRole::Origin => "Original server",
        SourceRole::Mirror => "Mirror",
        SourceRole::Proxy => "Proxy",
    };
    let state = match (source.state, &source.note, source.connections) {
        (SourceState::Slow, note, _) => {
            format!("Not used any more: {}", note.as_deref().unwrap_or("much slower than the others"))
        }
        (SourceState::Failed, Some(note), _) => format!("Not used: {note}"),
        (SourceState::Failed, None, _) => "Not used: it did not work".into(),
        (SourceState::Idle, _, _) if source.downloaded > 0 => "Not in use now".into(),
        (SourceState::Idle, _, _) => "Not needed so far".into(),
        (SourceState::Active, _, 1) => "1 connection".into(),
        (SourceState::Active, _, count) => format!("{count} connections"),
    };
    format!("{role} · {state}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_shares_are_not_nothing() {
        assert_eq!(
            [0.0, 0.004, 0.5, 0.999, 1.0].map(percent).join(" "),
            "0\u{a0}% under 1\u{a0}% 50\u{a0}% 99\u{a0}% 100\u{a0}%"
        );
    }

    #[test]
    fn a_source_says_why_it_is_not_used() {
        let source = |state, note: Option<&str>| {
            describe(&Source {
                state,
                role: SourceRole::Mirror,
                note: note.map(Into::into),
                connections: 2,
                ..Source::default()
            })
        };
        assert_eq!(source(SourceState::Active, None), "Mirror · 2 connections");
        assert_eq!(source(SourceState::Idle, None), "Mirror · Not needed so far");
        assert_eq!(
            source(SourceState::Failed, Some("it has another version")),
            "Mirror · Not used: it has another version"
        );
        assert_eq!(
            source(SourceState::Slow, None),
            "Mirror · Not used any more: much slower than the others"
        );
    }
}
