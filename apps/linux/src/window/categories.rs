//! Only one kind of file in the list, next to the choice between all, active and finished ones.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

use super::Window;
use super::layout::Room;
use crate::category;

/// A category with downloads.
struct Present {
    id: String,
    name: String,
    count: usize,
}

impl Window {
    pub(super) fn build_category_button(&self) {
        let imp = self.imp();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&imp.category_icon);
        content.append(&imp.category_label);
        imp.category_button.set_child(Some(&content));
        imp.category_button.set_always_show_arrow(true);
        imp.category_button.set_valign(gtk::Align::Center);
        let list = &imp.category_list;
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("category-list");
        list.upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Label("Kinds of files")]);
        let scroller = gtk::ScrolledWindow::builder()
            .child(list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .max_content_height(420)
            .propagate_natural_height(true)
            .build();
        let popover = gtk::Popover::builder().child(&scroller).css_classes(["menu"]).build();
        // Before it appears, so that it has its size from the start.
        imp.category_button.set_create_popup_func(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.fill_categories()
        ));
        list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            popover,
            move |_, row| {
                popover.popdown();
                // The first one is for all.
                let id = usize::try_from(row.index() - 1).ok();
                let id = id.and_then(|index| window.present_categories().into_iter().nth(index));
                window.set_category(id.map(|present| present.id));
            }
        ));
        imp.category_button.set_popover(Some(&popover));
    }

    /// In the order of the settings.
    fn present_categories(&self) -> Vec<Present> {
        let settings = self.imp().settings.borrow();
        let infos = self.visible_infos();
        let categories = settings.iter().flat_map(|settings| &settings.categories);
        categories
            .map(|category| Present {
                id: category.id.clone(),
                name: category.name.clone(),
                count: infos.iter().filter(|info| info.category.as_ref() == Some(&category.id)).count(),
            })
            .filter(|present| present.count > 0)
            .collect()
    }

    fn fill_categories(&self) {
        let imp = self.imp();
        imp.category_list.remove_all();
        let chosen = imp.category.borrow().clone();
        let everything = self.visible_infos().len();
        let all = [(None, "All Kinds".to_owned(), "view-list-symbolic", everything)];
        let others = self.present_categories();
        let others = others.into_iter().map(|present| {
            (Some(present.id.clone()), present.name, category::icon(&present.id), present.count)
        });
        for (id, name, icon, count) in all.into_iter().chain(others) {
            let is_chosen = id == chosen;
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let icon = gtk::Image::from_icon_name(icon);
            icon.set_accessible_role(gtk::AccessibleRole::Presentation);
            line.append(&icon);
            line.append(&gtk::Label::builder().label(&name).xalign(0.0).hexpand(true).build());
            line.append(
                &gtk::Label::builder().label(count.to_string()).css_classes(["dimmed", "numeric"]).build(),
            );
            let mark = gtk::Image::from_icon_name("object-select-symbolic");
            mark.set_opacity(if is_chosen { 1.0 } else { 0.0 });
            mark.set_accessible_role(gtk::AccessibleRole::Presentation);
            line.append(&mark);
            let row = gtk::ListBoxRow::builder().child(&line).build();
            let state = if is_chosen { ", chosen" } else { "" };
            row.update_property(&[gtk::accessible::Property::Label(&format!("{name}, {count}{state}"))]);
            imp.category_list.append(&row);
        }
    }

    pub(super) fn set_category(&self, id: Option<String>) {
        self.imp().category.replace(id);
        self.refilter();
    }

    /// Call after the list or the settings have changed.
    pub(super) fn show_category(&self) {
        let imp = self.imp();
        let present = self.present_categories();
        let chosen = imp.category.borrow().clone();
        let current = chosen.as_ref().and_then(|id| present.iter().find(|present| present.id == *id));
        if chosen.is_some() && current.is_none() && imp.settings.borrow().is_some() {
            // The last one of its kind is gone.
            imp.category.take();
            imp.filter.get().unwrap().changed(gtk::FilterChange::LessStrict);
        }
        imp.category_button.set_visible(!present.is_empty());
        let (name, icon) = match current {
            Some(present) => (present.name.as_str(), category::icon(&present.id)),
            None => ("All Kinds", "view-list-symbolic"),
        };
        if imp.category_label.text() != name {
            imp.category_label.set_text(name);
        }
        if imp.category_icon.icon_name().as_deref() != Some(icon) {
            imp.category_icon.set_icon_name(Some(icon));
        }
        let has_label = imp.room.get() != Room::Narrow && !self.is_split();
        imp.category_label.set_visible(has_label);
        let label = format!("Kind of file: {name}");
        imp.category_button.set_tooltip_text((!has_label).then_some(label.as_str()));
        imp.category_button.update_property(&[gtk::accessible::Property::Label(&label)]);
        // A filter that is easy to forget has to be seen.
        if current.is_some() {
            imp.category_button.remove_css_class("flat");
        } else {
            imp.category_button.add_css_class("flat");
        }
    }
}
