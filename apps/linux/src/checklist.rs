//! A long list with check boxes and a search: videos of a playlist, languages, links.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::{gio, glib, pango};

use crate::widgets::set_text;

/// Fewer are found faster with the eyes.
const WORTH_SEARCHING: usize = 13;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub title: String,
    pub subtitle: String,
    /// At the end of the line.
    pub note: String,
    pub icon: &'static str,
    /// For [`CheckList::show_group`].
    pub group: String,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct CheckItem {
        pub entry: RefCell<Entry>,
        pub index: Cell<usize>,
        pub is_chosen: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CheckItem {
        const NAME: &'static str = "LdmCheckItem";
        type Type = super::CheckItem;
    }

    impl ObjectImpl for CheckItem {}

    #[derive(Default)]
    pub struct CheckList {
        pub items: OnceCell<gio::ListStore>,
        pub filter: OnceCell<gtk::CustomFilter>,
        pub visible: OnceCell<gtk::FilterListModel>,
        pub search: RefCell<String>,
        pub group: RefCell<Option<String>>,
        /// "3 of 24 videos"
        pub nouns: Cell<(&'static str, &'static str)>,

        pub entry: gtk::SearchEntry,
        pub all: gtk::CheckButton,
        pub summary: gtk::Label,
        pub list: gtk::ListView,
        pub scroller: gtk::ScrolledWindow,
        pub nothing: gtk::Label,
        /// Those on the screen.
        pub rows: RefCell<Vec<super::CheckRow>>,
        /// Set while check marks follow the choice, so that this does not count as one.
        pub loading: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CheckList {
        const NAME: &'static str = "LdmCheckList";
        type Type = super::CheckList;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for CheckList {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("chosen").build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.obj().build();
        }
    }
    impl WidgetImpl for CheckList {}
    impl BoxImpl for CheckList {}

    #[derive(Default)]
    pub struct CheckRow {
        pub list_item: glib::WeakRef<gtk::ListItem>,
        pub check: gtk::CheckButton,
        pub icon: gtk::Image,
        pub title: gtk::Label,
        pub subtitle: gtk::Label,
        pub note: gtk::Label,
        pub loading: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CheckRow {
        const NAME: &'static str = "LdmCheckRow";
        type Type = super::CheckRow;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for CheckRow {}
    impl WidgetImpl for CheckRow {}
    impl BoxImpl for CheckRow {}
}

glib::wrapper! {
    pub struct CheckItem(ObjectSubclass<imp::CheckItem>);
}

glib::wrapper! {
    pub struct CheckList(ObjectSubclass<imp::CheckList>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

glib::wrapper! {
    pub struct CheckRow(ObjectSubclass<imp::CheckRow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl CheckList {
    /// `nouns` are one and several of what is listed. Without `tallest`, the list takes the room there is.
    pub fn new(label: &str, nouns: (&'static str, &'static str), tallest: Option<i32>) -> Self {
        let checklist: Self = glib::Object::new();
        let imp = checklist.imp();
        imp.nouns.set(nouns);
        imp.list.update_property(&[gtk::accessible::Property::Label(label)]);
        match tallest {
            Some(height) => {
                imp.scroller.set_max_content_height(height);
                imp.scroller.set_propagate_natural_height(true);
            }
            None => imp.scroller.set_vexpand(true),
        }
        checklist
    }

    fn build(&self) {
        let imp = self.imp();
        self.set_orientation(gtk::Orientation::Vertical);
        let items = gio::ListStore::new::<CheckItem>();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            #[upgrade_or]
            false,
            move |item| checklist.accepts(item.downcast_ref::<CheckItem>().expect("the store holds items"))
        ));
        let visible = gtk::FilterListModel::new(Some(items.clone()), Some(filter.clone()));

        imp.entry.set_placeholder_text(Some("Search"));
        imp.entry.update_property(&[gtk::accessible::Property::Label("Search")]);
        imp.entry.set_hexpand(true);
        imp.entry.set_margin_top(9);
        imp.entry.set_margin_start(12);
        imp.entry.set_margin_end(12);
        imp.entry.set_visible(false);
        imp.entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            move |entry| {
                checklist.imp().search.replace(entry.text().trim().to_lowercase());
                checklist.refilter();
            }
        ));

        imp.all.set_margin_top(9);
        imp.all.set_margin_bottom(6);
        imp.all.set_margin_start(11);
        imp.all.set_margin_end(12);
        imp.all.set_halign(gtk::Align::Start);
        imp.summary.set_xalign(0.0);
        imp.summary.set_wrap(true);
        imp.summary.set_margin_start(8);
        // The label of a check box itself never wraps.
        imp.all.set_child(Some(&imp.summary));
        imp.all.connect_toggled(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            move |all| {
                if !checklist.imp().loading.get() {
                    checklist.choose_visible(all.is_active());
                }
            }
        ));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                item.set_child(Some(&CheckRow::new(item, &checklist)));
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            move |_, item| {
                let row = CheckRow::of(item);
                row.show();
                checklist.imp().rows.borrow_mut().push(row);
            }
        ));
        factory.connect_unbind(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            move |_, item| {
                let row = CheckRow::of(item);
                checklist.imp().rows.borrow_mut().retain(|shown| *shown != row);
            }
        ));
        imp.list.set_factory(Some(&factory));
        imp.list.set_model(Some(&gtk::NoSelection::new(Some(visible.clone()))));
        imp.list.set_tab_behavior(gtk::ListTabBehavior::Item);
        imp.list.set_single_click_activate(true);
        imp.list.add_css_class("check-list");
        imp.list.connect_activate(glib::clone!(
            #[weak(rename_to = checklist)]
            self,
            move |_, position| {
                let item = checklist.visible().item(position).and_downcast::<CheckItem>();
                if let Some(item) = item {
                    checklist.choose(&item, !item.imp().is_chosen.get());
                }
            }
        ));
        imp.scroller.set_child(Some(&imp.list));
        imp.scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
        imp.nothing.set_text("No results found");
        imp.nothing.set_css_classes(&["dimmed"]);
        imp.nothing.set_margin_top(18);
        imp.nothing.set_margin_bottom(18);
        imp.nothing.set_visible(false);

        self.append(&imp.entry);
        self.append(&imp.all);
        self.append(&imp.nothing);
        self.append(&imp.scroller);
        let _ = imp.items.set(items);
        let _ = imp.filter.set(filter);
        let _ = imp.visible.set(visible);
    }

    fn items(&self) -> &gio::ListStore {
        self.imp().items.get().expect("set by build()")
    }

    fn visible(&self) -> &gtk::FilterListModel {
        self.imp().visible.get().expect("set by build()")
    }

    /// Everything from the start.
    pub fn set(&self, entries: Vec<Entry>, is_chosen: impl Fn(usize) -> bool) {
        let imp = self.imp();
        imp.group.take();
        imp.entry.set_text("");
        imp.search.take();
        imp.entry.set_visible(entries.len() >= WORTH_SEARCHING);
        let items: Vec<CheckItem> = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let item: CheckItem = glib::Object::new();
                item.imp().entry.replace(entry);
                item.imp().index.set(index);
                item.imp().is_chosen.set(is_chosen(index));
                item
            })
            .collect();
        self.items().splice(0, self.items().n_items(), &items);
        self.refilter();
    }

    /// `None` for all.
    pub fn show_group(&self, group: Option<&str>) {
        self.imp().group.replace(group.map(str::to_owned));
        self.refilter();
    }

    fn accepts(&self, item: &CheckItem) -> bool {
        let entry = item.imp().entry.borrow();
        let search = self.imp().search.borrow();
        self.imp().group.borrow().as_ref().is_none_or(|group| entry.group == *group)
            && (search.is_empty()
                || entry.title.to_lowercase().contains(search.as_str())
                || entry.subtitle.to_lowercase().contains(search.as_str()))
    }

    fn refilter(&self) {
        self.imp().filter.get().expect("set by build()").changed(gtk::FilterChange::Different);
        let is_empty = self.visible().n_items() == 0;
        self.imp().nothing.set_visible(is_empty && self.items().n_items() > 0);
        self.imp().scroller.set_visible(!is_empty);
        self.summarize();
    }

    fn choose(&self, item: &CheckItem, is_chosen: bool) {
        item.imp().is_chosen.set(is_chosen);
        self.choice_changed();
    }

    fn choose_visible(&self, are_chosen: bool) {
        for item in items_of(self.visible().upcast_ref()) {
            item.imp().is_chosen.set(are_chosen);
        }
        self.choice_changed();
    }

    fn choice_changed(&self) {
        for row in &*self.imp().rows.borrow() {
            row.show();
        }
        self.summarize();
        self.emit_by_name::<()>("chosen", &[]);
    }

    fn summarize(&self) {
        let imp = self.imp();
        let count = |model| items_of(model).filter(|item| item.imp().is_chosen.get()).count();
        let (chosen, all) = (count(self.items().upcast_ref()), self.items().n_items() as usize);
        let visible = self.visible();
        let visibly_chosen = count(visible.upcast_ref());
        imp.loading.set(true);
        imp.all.set_active(visibly_chosen > 0 && visibly_chosen == visible.n_items() as usize);
        imp.all.set_inconsistent(visibly_chosen > 0 && visibly_chosen < visible.n_items() as usize);
        imp.loading.set(false);
        imp.all.set_sensitive(visible.n_items() > 0);
        let summary = summary(chosen, all, imp.nouns.get());
        set_text(&imp.summary, &summary);
        imp.all.update_property(&[gtk::accessible::Property::Label(&summary)]);
    }

    /// Indexes of the entries, in their order.
    pub fn chosen(&self) -> Vec<usize> {
        let chosen = items_of(self.items().upcast_ref()).filter(|item| item.imp().is_chosen.get());
        chosen.map(|item| item.imp().index.get()).collect()
    }

    pub fn connect_chosen(&self, f: impl Fn(&Self) + 'static) {
        self.connect_closure("chosen", false, glib::closure_local!(move |checklist: Self| f(&checklist)));
    }
}

/// A filtered list does not tell the type of its items.
fn items_of(model: &gio::ListModel) -> impl Iterator<Item = CheckItem> {
    (0..model.n_items()).filter_map(|position| model.item(position).and_downcast())
}

/// "3 of 24 videos chosen", "24 videos chosen"
fn summary(chosen: usize, all: usize, (one, several): (&str, &str)) -> String {
    let noun = if all == 1 { one } else { several };
    match chosen {
        0 => format!("None of {all} {noun} chosen"),
        _ if chosen == all => format!("{all} {noun} chosen"),
        _ => format!("{chosen} of {all} {noun} chosen"),
    }
}

impl CheckRow {
    fn new(item: &gtk::ListItem, checklist: &CheckList) -> Self {
        let row: Self = glib::Object::new();
        let imp = row.imp();
        imp.list_item.set(Some(item));
        row.set_spacing(12);
        row.add_css_class("check-row");
        imp.icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        for label in [&imp.title, &imp.subtitle] {
            label.set_xalign(0.0);
            label.set_ellipsize(pango::EllipsizeMode::Middle);
            label.set_has_tooltip(true);
            label.connect_query_tooltip(|label, _, _, _, tooltip| {
                tooltip.set_text(Some(&label.text()));
                label.layout().is_ellipsized()
            });
        }
        imp.subtitle.set_css_classes(&["caption", "dimmed"]);
        imp.note.set_css_classes(&["caption", "dimmed", "numeric"]);
        imp.check.set_valign(gtk::Align::Center);
        imp.check.connect_toggled(glib::clone!(
            #[weak]
            row,
            #[weak]
            checklist,
            move |check| {
                if let Some(item) = row.item().filter(|_| !row.imp().loading.get()) {
                    checklist.choose(&item, check.is_active());
                }
            }
        ));
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&imp.title);
        text.append(&imp.subtitle);
        row.append(&imp.check);
        row.append(&imp.icon);
        row.append(&text);
        row.append(&imp.note);
        row
    }

    fn of(item: &glib::Object) -> Self {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        item.child().and_downcast().expect("set in setup")
    }

    fn item(&self) -> Option<CheckItem> {
        self.imp().list_item.upgrade()?.item().and_downcast()
    }

    fn show(&self) {
        let Some(item) = self.item() else { return };
        let imp = self.imp();
        let entry = item.imp().entry.borrow();
        imp.loading.set(true);
        imp.check.set_active(item.imp().is_chosen.get());
        imp.loading.set(false);
        imp.check.update_property(&[gtk::accessible::Property::Label(&entry.title)]);
        set_text(&imp.title, &entry.title);
        set_text(&imp.subtitle, &entry.subtitle);
        imp.subtitle.set_visible(!entry.subtitle.is_empty());
        set_text(&imp.note, &entry.note);
        imp.note.set_visible(!entry.note.is_empty());
        imp.icon.set_visible(!entry.icon.is_empty());
        if !entry.icon.is_empty() {
            imp.icon.set_icon_name(Some(entry.icon));
        }
        if let Some(list_item) = imp.list_item.upgrade() {
            let state = if item.imp().is_chosen.get() { "chosen" } else { "not chosen" };
            let parts = [state, &entry.note, &entry.subtitle];
            let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
            list_item.set_accessible_label(&entry.title);
            list_item.set_accessible_description(&parts.join(", "));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_choice_in_words() {
        let summary = |chosen, all| super::summary(chosen, all, ("video", "videos"));
        assert_eq!(summary(24, 24), "24 videos chosen");
        assert_eq!(summary(3, 24), "3 of 24 videos chosen");
        assert_eq!(summary(1, 1), "1 video chosen");
        assert_eq!(summary(0, 24), "None of 24 videos chosen");
    }
}
