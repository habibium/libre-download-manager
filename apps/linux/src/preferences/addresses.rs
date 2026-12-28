//! Addresses as rows that can be edited, added and removed.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::links::is_page;

pub struct Addresses {
    pub root: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::EntryRow>>,
    add: adw::ButtonRow,
    shown: RefCell<Vec<String>>,
    changed: Box<dyn Fn(Vec<String>)>,
    most: usize,
}

impl Addresses {
    pub fn new(
        title: &str,
        description: &str,
        add: &str,
        most: usize,
        changed: impl Fn(Vec<String>) + 'static,
    ) -> Rc<Self> {
        let root = adw::PreferencesGroup::builder().title(title).description(description).build();
        let add = adw::ButtonRow::builder().title(add).start_icon_name("list-add-symbolic").build();
        root.add(&add);
        let addresses = Rc::new(Self {
            root,
            rows: RefCell::default(),
            add,
            shown: RefCell::default(),
            changed: Box::new(changed),
            most,
        });
        addresses.add.connect_activated(glib::clone!(
            #[weak]
            addresses,
            move |_| {
                let row = addresses.add_row("");
                row.grab_focus();
            }
        ));
        addresses
    }

    pub fn show(self: &Rc<Self>, wanted: &[String]) {
        if *self.shown.borrow() == wanted {
            return;
        }
        for row in self.rows.take() {
            self.root.remove(&row);
        }
        for address in wanted {
            self.add_row(address);
        }
        self.shown.replace(wanted.to_vec());
    }

    fn add_row(self: &Rc<Self>, address: &str) -> adw::EntryRow {
        let row = adw::EntryRow::builder()
            .title("Address")
            .text(address)
            .input_purpose(gtk::InputPurpose::Url)
            .show_apply_button(true)
            .build();
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        row.add_suffix(&remove);
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = addresses)]
            self,
            #[weak]
            row,
            move |_| {
                addresses.rows.borrow_mut().retain(|other| *other != row);
                addresses.root.remove(&row);
                addresses.report();
            }
        ));
        row.connect_changed(|row| row.remove_css_class("error"));
        row.connect_apply(glib::clone!(
            #[weak(rename_to = addresses)]
            self,
            move |row| match is_page(row.text().trim()) {
                true => addresses.report(),
                false => row.add_css_class("error"),
            }
        ));
        // Keeps the button for more at the end.
        self.root.remove(&self.add);
        self.root.add(&row);
        self.root.add(&self.add);
        self.rows.borrow_mut().push(row.clone());
        self.add.set_visible(self.rows.borrow().len() < self.most);
        row
    }

    fn report(&self) {
        let rows = self.rows.borrow();
        self.add.set_visible(rows.len() < self.most);
        let addresses: Vec<String> = rows
            .iter()
            .map(|row| row.text().trim().to_owned())
            .filter(|address| is_page(address))
            .collect();
        self.shown.replace(addresses.clone());
        (self.changed)(addresses);
    }
}
