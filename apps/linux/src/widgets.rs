//! Small pieces that several views are made of.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib, pango};

use crate::chart::{Chart, KeyFigure};
use crate::links::without_password;

/// How long a button shows that it has copied something.
const CONFIRMATION: Duration = Duration::from_millis(1500);

/// A figure with its meaning below.
#[derive(Clone)]
pub struct Stat {
    pub root: gtk::Box,
    value: gtk::Label,
}

impl Stat {
    pub fn new(name: &str, key: Option<KeyFigure>) -> Self {
        let value = gtk::Label::builder().xalign(0.0).css_classes(["stat-value", "numeric"]).build();
        let label = gtk::Label::builder().label(name).xalign(0.0).css_classes(["caption", "dimmed"]).build();
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if let Some(key) = key {
            line.append(&swatch(key));
        }
        line.append(&label);
        let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).build();
        root.append(&value);
        root.append(&line);
        value.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        Self { root, value }
    }

    /// Hidden without a value.
    pub fn set(&self, value: Option<&str>) {
        self.root.set_visible(value.is_some());
        if let Some(value) = value.filter(|value| self.value.text() != **value) {
            self.value.set_text(value);
        }
    }
}

pub fn swatch(key: KeyFigure) -> Chart {
    let chart = Chart::new(key);
    chart.set_valign(gtk::Align::Center);
    chart.set_can_target(false);
    chart.set_accessible_role(gtk::AccessibleRole::Presentation);
    chart
}

/// Stats or explanations side by side, below each other where there is no room.
pub fn wrapping<W: IsA<gtk::Widget>>(children: impl IntoIterator<Item = W>, spacing: i32) -> adw::WrapBox {
    let row = adw::WrapBox::builder().child_spacing(spacing).line_spacing(12).build();
    for child in children {
        row.append(&child);
    }
    row
}

pub fn card(children: &[&gtk::Widget]) -> gtk::Box {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(15)
        .css_classes(["card", "chart-card"])
        .build();
    for child in children {
        card.append(*child);
    }
    card
}

/// A name and its value, with a button to copy it if that is of use.
#[derive(Clone)]
pub struct Fact {
    pub row: adw::ActionRow,
    /// What the button copies, if it is not what is shown.
    hidden: Rc<RefCell<Option<String>>>,
}

impl Fact {
    pub fn new(name: &str) -> Self {
        let row = adw::ActionRow::builder()
            .title(name)
            .use_markup(false)
            .subtitle_selectable(true)
            .css_classes(["property"])
            .build();
        if let Some(subtitle) = find_label(row.upcast_ref(), "subtitle") {
            without_hyphens(&subtitle);
        }
        Self { row, hidden: Rc::default() }
    }

    pub fn with_copy(name: &str) -> Self {
        let fact = Self::new(name);
        let button = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text(format!("Copy {name}"))
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = row)]
            fact.row,
            #[strong(rename_to = hidden)]
            fact.hidden,
            move |button| {
                let text = hidden.borrow().clone().or_else(|| row.subtitle().map(Into::into));
                button.clipboard().set_text(&text.unwrap_or_default());
                let copied = format!("{} copied", row.title());
                button.announce(&copied, gtk::AccessibleAnnouncementPriority::Medium);
                button.set_icon_name("object-select-symbolic");
                glib::timeout_add_local_once(
                    CONFIRMATION,
                    glib::clone!(
                        #[weak]
                        button,
                        move || button.set_icon_name("edit-copy-symbolic")
                    ),
                );
            }
        ));
        fact.row.add_suffix(&button);
        fact
    }

    pub fn set(&self, value: Option<&str>) {
        self.row.set_visible(value.is_some());
        if let Some(value) = value.filter(|value| self.row.subtitle().as_deref() != Some(*value)) {
            self.row.set_subtitle(value);
        }
    }

    /// Shows an address without the password in it, and copies all of it.
    pub fn set_address(&self, address: Option<&str>) {
        self.set(address.map(without_password).as_deref());
        self.hidden.replace(address.map(str::to_owned));
    }
}

/// libadwaita takes the whole row for decoration, which hides the number from screen readers.
pub fn spin_row(title: &str, adjustment: &gtk::Adjustment) -> adw::SpinRow {
    let row = adw::SpinRow::builder()
        .title(title)
        .adjustment(adjustment)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    let row_widget = row.upcast_ref::<gtk::Widget>();
    row_widget.update_property(&[gtk::accessible::Property::Label(title)]);
    if let Some(number) = find::<gtk::SpinButton>(row_widget, |_| true) {
        number.update_property(&[gtk::accessible::Property::Label(title)]);
    }
    row
}

/// Shows and reads a number together with its unit.
pub fn with_text(row: &adw::SpinRow, show: fn(u32) -> String, read: fn(&str) -> Option<u32>) {
    row.connect_input(move |row| Some(read(row.text().trim()).map(f64::from).ok_or(())));
    row.set_text(&show(row.value() as u32));
    row.connect_output(move |row| {
        let text = show(row.value() as u32);
        if row.text() != text {
            row.set_text(&text);
        }
        true
    });
}

fn find_label(widget: &gtk::Widget, class: &str) -> Option<gtk::Label> {
    find(widget, |label: &gtk::Label| label.has_css_class(class))
}

fn find<W: IsA<gtk::Widget>>(widget: &gtk::Widget, is_wanted: impl Fn(&W) -> bool + Copy) -> Option<W> {
    if let Some(found) = widget.downcast_ref::<W>().filter(|widget| is_wanted(widget)) {
        return Some(found.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if let Some(found) = find(&widget, is_wanted) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// An address or a name must not look as if there was a hyphen in it.
pub fn without_hyphens(label: &gtk::Label) {
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrInt::new_insert_hyphens(false));
    label.set_attributes(Some(&attributes));
}

pub fn dim_label(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .css_classes(["caption", "dimmed"])
        .build()
}

pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Keeps numbers and their units on one line: "220.0 MB", "26 %", "2 min 10 s".
pub fn unbreakable(text: &str) -> String {
    const UNITS: [&str; 11] = ["%", "B", "kB", "MB", "GB", "TB", "PB", "s", "min", "h", "d"];
    let mut result = String::with_capacity(text.len() + 8);
    for (index, word) in text.split(' ').enumerate() {
        if index > 0 {
            let unit = word.trim_end_matches(|c: char| !c.is_alphabetic() && c != '%').trim_end_matches("/s");
            let is_unit = UNITS.contains(&unit) && result.ends_with(|c: char| c.is_ascii_digit());
            result.push(if is_unit { '\u{a0}' } else { ' ' });
        }
        result.push_str(word);
    }
    result
}

pub fn wrapped_label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).build()
}

/// What has gone wrong or is worth knowing, and what can be done about it.
pub struct Notice {
    pub root: gtk::Box,
    icon: gtk::Image,
    reason: gtk::Label,
    hint: gtk::Label,
    pub steps: adw::WrapBox,
}

impl Default for Notice {
    fn default() -> Self {
        let icon = gtk::Image::builder()
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let reason = wrapped_label("");
        reason.set_css_classes(&["heading"]);
        reason.set_selectable(true);
        reason.set_can_focus(false);
        let hint = wrapped_label("");
        let steps = adw::WrapBox::builder().child_spacing(6).line_spacing(6).margin_top(6).build();
        let text =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).hexpand(true).build();
        text.append(&reason);
        text.append(&hint);
        text.append(&steps);
        let root = gtk::Box::builder().spacing(12).css_classes(["notice"]).build();
        root.append(&icon);
        root.append(&text);
        Self { root, icon, reason, hint, steps }
    }
}

impl Notice {
    /// Without a hint, there is only the reason.
    pub fn show(&self, icon: &str, reason: &str, hint: &str) {
        self.icon.set_icon_name(Some(icon));
        set_text(&self.reason, reason);
        set_text(&self.hint, hint);
        self.hint.set_visible(!hint.is_empty());
    }

    pub fn set_is_error(&self, is_error: bool) {
        let classes: &[&str] = if is_error { &["error"] } else { &["warning"] };
        self.icon.set_css_classes(classes);
    }

    pub fn announce(&self) {
        let text = format!("{}. {}", self.reason.text(), self.hint.text());
        self.root.announce(&text, gtk::AccessibleAnnouncementPriority::High);
    }
}

/// Changes a label only if that changes anything, because GTK lays out again in any case.
pub fn set_text(label: &gtk::Label, text: &str) {
    if label.text() != text {
        label.set_text(text);
    }
}

/// Only downloads that are running have a coloured bar.
pub fn set_running(bar: &gtk::ProgressBar, running: bool) {
    if running {
        bar.remove_css_class("resting");
    } else {
        bar.add_css_class("resting");
    }
}

pub fn set_fraction(bar: &gtk::ProgressBar, fraction: f64) {
    if bar.fraction() != fraction {
        bar.set_fraction(fraction);
    }
}

pub fn shortcuts(scope: gtk::ShortcutScope, entries: &[(&str, &str)]) -> gtk::ShortcutController {
    let controller = gtk::ShortcutController::new();
    controller.set_scope(scope);
    for (trigger, action) in entries {
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(trigger),
            Some(gtk::NamedAction::new(action)),
        ));
    }
    controller
}

/// A page of its own next to the list or in place of it, with content of a readable width.
pub fn scrolling(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder()
        .child(content)
        .maximum_size(760)
        .tightening_threshold(600)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    let scroller =
        gtk::ScrolledWindow::builder().child(&clamp).hscrollbar_policy(gtk::PolicyType::Never).build();
    give_natural_height(&scroller);
    scroller
}

/// Lists inside of the content that scroll themselves would otherwise be a single row high.
pub fn give_natural_height(scroller: &gtk::ScrolledWindow) {
    if let Some(viewport) = scroller.child().and_downcast::<gtk::Viewport>() {
        viewport.set_vscroll_policy(gtk::ScrollablePolicy::Natural);
    }
}

pub fn is_enter(key: gdk::Key) -> bool {
    matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_stay_with_their_units() {
        assert_eq!(
            unbreakable("41.0 MB of 220.0 MB · 5.0 MB/s · 2 min 10 s left"),
            "41.0\u{a0}MB of 220.0\u{a0}MB · 5.0\u{a0}MB/s · 2\u{a0}min 10\u{a0}s left"
        );
        assert_eq!(
            unbreakable("Failed: the server answered 403 Forbidden"),
            "Failed: the server answered 403 Forbidden"
        );
        assert_eq!(unbreakable("26 %, then a big d"), "26\u{a0}%, then a big d");
        assert_eq!(unbreakable(""), "");
    }
}
