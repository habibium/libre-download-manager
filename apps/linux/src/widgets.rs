//! Small pieces that several views are made of.

use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib, pango};

use crate::chart::{Chart, KeyFigure};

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
}

impl Fact {
    pub fn new(name: &str) -> Self {
        let row = adw::ActionRow::builder()
            .title(name)
            .use_markup(false)
            .subtitle_selectable(true)
            .css_classes(["property"])
            .build();
        Self { row }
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
            move |button| {
                button.clipboard().set_text(&row.subtitle().unwrap_or_default());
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
