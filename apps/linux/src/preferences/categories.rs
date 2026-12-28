//! Which files belong together, and into which folder they go.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::UpdateSettings;
use ldm_ipc::types::{Category, Settings, SettingsPatch};

use super::PreferencesDialog;
use crate::category;
use crate::engine::Engine;

/// A dialog of its own, because the list is long and seldom needed.
pub fn open(parent: &PreferencesDialog) {
    let editor = Editor::new(parent.engine(), &parent.imp().saved.borrow().categories);
    parent.on_load({
        let editor = Rc::downgrade(&editor);
        move |settings| {
            if let Some(editor) = editor.upgrade() {
                editor.follow(&settings.categories);
            }
        }
    });
    editor.dialog.present(Some(parent));
}

struct Editor {
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    engine: Rc<Engine>,
    page: adw::PreferencesPage,
    list: RefCell<adw::PreferencesGroup>,
    add: adw::ButtonRow,
    categories: RefCell<Vec<Category>>,
    /// As the engine has them, as far as we know.
    saved: RefCell<Vec<Category>>,
    /// Counts changes, so that an old answer does not undo a new one.
    round: Cell<u32>,
    /// How many of them the engine has not answered yet.
    unanswered: Cell<u32>,
}

impl Editor {
    fn new(engine: &Rc<Engine>, categories: &[Category]) -> Rc<Self> {
        let page = adw::PreferencesPage::new();
        let add =
            adw::ButtonRow::builder().title("Add Category").start_icon_name("list-add-symbolic").build();
        let restore = adw::ButtonRow::builder().title("Restore Defaults").build();
        let list = adw::PreferencesGroup::new();
        page.add(&list);
        let below = adw::PreferencesGroup::new();
        below.add(&add);
        below.add(&restore);
        page.add(&below);
        let view = adw::ToolbarView::builder().content(&page).build();
        view.add_top_bar(&adw::HeaderBar::new());
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&view));
        let dialog = adw::Dialog::builder()
            .title("Categories")
            .content_width(520)
            .content_height(600)
            .child(&toasts)
            .build();
        let editor = Rc::new(Self {
            dialog,
            toasts,
            engine: engine.clone(),
            page,
            list: RefCell::new(list),
            add,
            categories: RefCell::new(categories.to_vec()),
            saved: RefCell::new(categories.to_vec()),
            round: Cell::default(),
            unanswered: Cell::default(),
        });
        // The dialog keeps its editor until it is closed.
        let keeper = RefCell::new(Some(editor.clone()));
        editor.dialog.connect_closed(move |_| {
            keeper.take();
        });
        editor.add.connect_activated(glib::clone!(
            #[weak]
            editor,
            move |_| {
                let new = Category { id: new_id(&editor.categories.borrow()), ..Category::default() };
                editor.categories.borrow_mut().push(new);
                editor.show(Some(editor.categories.borrow().len() - 1));
            }
        ));
        restore.connect_activated(glib::clone!(
            #[weak]
            editor,
            move |_| {
                let before = editor.categories.replace(Category::defaults());
                editor.show(None);
                editor.save();
                editor.offer_undo("Categories restored", before);
            }
        ));
        editor.show(None);
        editor
    }

    /// Takes over what was changed elsewhere, because every change here is sent together with all the others.
    fn follow(self: &Rc<Self>, categories: &[Category]) {
        if self.unanswered.get() > 0 || *self.saved.borrow() == categories {
            return;
        }
        self.saved.replace(categories.to_vec());
        self.categories.replace(categories.to_vec());
        self.show(None);
    }

    fn show(self: &Rc<Self>, open: Option<usize>) {
        let list = adw::PreferencesGroup::builder()
            .description(
                "The first category that has the ending of a file gets it. Folders are inside of the download \
                 folder",
            )
            .build();
        let categories = self.categories.borrow().clone();
        for (index, category) in categories.iter().enumerate() {
            let row = self.row(index, category);
            list.add(&row);
            if open == Some(index) {
                row.set_expanded(true);
                glib::idle_add_local_once(move || {
                    row.child_focus(gtk::DirectionType::TabForward);
                });
            }
        }
        // A page has its groups in the order in which they were added.
        let old = self.list.replace(list.clone());
        self.page.remove(&old);
        self.page.insert(&list, 0);
        list.set_visible(!categories.is_empty());
        self.add.set_sensitive(categories.len() < Settings::MAX_CATEGORIES);
    }

    fn row(self: &Rc<Self>, index: usize, category: &Category) -> adw::ExpanderRow {
        let row = adw::ExpanderRow::builder().use_markup(false).build();
        let icon = gtk::Image::from_icon_name(category::icon(&category.id));
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        row.add_prefix(&icon);
        describe(&row, category);
        let entry = |title: &str, text: &str| {
            adw::EntryRow::builder().title(title).text(text).show_apply_button(true).build()
        };
        let name = entry("Name", &category.name);
        let folder = entry("Folder", &category.folder);
        let types = entry("Types of Files", &category.extensions.join(", "));
        types.set_tooltip_text(Some("Endings such as mp4, mkv"));
        for entry in [&name, &folder, &types] {
            entry.connect_apply(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                #[weak]
                row,
                #[weak]
                name,
                #[weak]
                folder,
                #[weak]
                types,
                move |_| {
                    if name.text().trim().is_empty() {
                        return;
                    }
                    if folder.text().trim().is_empty() {
                        folder.set_text(name.text().trim());
                    }
                    let edited = {
                        let mut categories = editor.categories.borrow_mut();
                        let category = &mut categories[index];
                        category.name = name.text().trim().to_owned();
                        category.folder = folder.text().trim().to_owned();
                        category.extensions = read_types(&types.text());
                        category.clone()
                    };
                    describe(&row, &edited);
                    editor.save();
                }
            ));
            row.add_row(entry);
        }
        let remove = adw::ButtonRow::builder()
            .title("Remove Category")
            .start_icon_name("user-trash-symbolic")
            .css_classes(["destructive-action"])
            .build();
        remove.connect_activated(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                let before = editor.categories.borrow().clone();
                let removed = editor.categories.borrow_mut().remove(index);
                // The button that has the focus goes away.
                editor.dialog.set_focus(gtk::Widget::NONE);
                editor.show(None);
                editor.save();
                if !removed.name.is_empty() {
                    editor.offer_undo(&format!("“{}” removed", removed.name), before);
                }
            }
        ));
        row.add_row(&remove);
        row
    }

    fn offer_undo(self: &Rc<Self>, title: &str, before: Vec<Category>) {
        let toast = adw::Toast::builder().title(title).use_markup(false).button_label("_Undo").build();
        toast.connect_button_clicked(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |_| {
                editor.categories.replace(before.clone());
                editor.show(None);
                editor.save();
            }
        ));
        self.toasts.add_toast(toast);
    }

    fn save(self: &Rc<Self>) {
        // One that has just been added gets its name first.
        let categories: Vec<Category> =
            self.categories.borrow().iter().filter(|category| !category.name.is_empty()).cloned().collect();
        self.round.set(self.round.get() + 1);
        self.unanswered.set(self.unanswered.get() + 1);
        let (editor, round) = (self.clone(), self.round.get());
        glib::spawn_future_local(async move {
            let patch = SettingsPatch { categories: Some(categories), ..SettingsPatch::default() };
            let answer = editor.engine.call::<UpdateSettings>(patch).await;
            editor.unanswered.set(editor.unanswered.get() - 1);
            match answer {
                // As the engine has written them.
                Ok(settings) => drop(editor.saved.replace(settings.categories)),
                Err(message) if editor.round.get() == round => {
                    editor.toasts.add_toast(adw::Toast::builder().title(&message).use_markup(false).build());
                }
                Err(_) => {}
            }
        });
    }
}

fn describe(row: &adw::ExpanderRow, category: &Category) {
    row.set_title(if category.name.is_empty() { "New Category" } else { &category.name });
    row.set_subtitle(&category.extensions.join(", "));
    row.set_subtitle_lines(2);
}

/// "mp4, .MKV webm"
fn read_types(text: &str) -> Vec<String> {
    let mut types: Vec<String> = Vec::new();
    for part in text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let part = part.trim_start_matches(['*', '.']).to_lowercase();
        if !part.is_empty() && !types.contains(&part) {
            types.push(part);
        }
    }
    types
}

fn new_id(categories: &[Category]) -> String {
    let ids = (1..).map(|number| format!("own-{number}"));
    ids.into_iter()
        .find(|id| !categories.iter().any(|category| category.id == *id))
        .expect("there are fewer categories than numbers")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_read_in_many_ways() {
        assert_eq!(read_types(" mp4, .MKV;*.webm\nmp4 "), ["mp4", "mkv", "webm"]);
        assert!(read_types(" , ").is_empty());
    }

    #[test]
    fn new_categories_get_an_id_of_their_own() {
        let mut categories = Category::defaults();
        categories.push(Category { id: new_id(&categories), ..Category::default() });
        assert_eq!(new_id(&categories), "own-2");
    }
}
