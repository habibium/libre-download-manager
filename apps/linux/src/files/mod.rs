//! The files of a torrent as a tree with check boxes.

mod tree;

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib::subclass::Signal;
use gtk::{gio, glib, pango};
use ldm_ipc::types::{TorrentFile, format};

use crate::row::icon_for;
use crate::widgets::{set_fraction, set_text};
use tree::{Choice, Node, Tree};

const TALLEST: i32 = 340;

mod imp {
    use super::*;

    /// A file or folder in the list.
    #[derive(Default)]
    pub struct FileNode {
        pub node: Cell<usize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileNode {
        const NAME: &'static str = "LdmFileNode";
        type Type = super::FileNode;
    }

    impl ObjectImpl for FileNode {}

    #[derive(Default)]
    pub struct FileTree {
        pub tree: Rc<RefCell<Tree>>,
        pub list: OnceCell<gtk::ListView>,
        pub shows_progress: Cell<bool>,
        /// Those on the screen.
        pub rows: RefCell<Vec<super::FileRow>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileTree {
        const NAME: &'static str = "LdmFileTree";
        type Type = super::FileTree;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for FileTree {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("chosen").build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.obj().build();
        }
    }
    impl WidgetImpl for FileTree {}
    impl BoxImpl for FileTree {}

    #[derive(Default)]
    pub struct FileRow {
        pub list_item: glib::WeakRef<gtk::ListItem>,
        pub expander: gtk::TreeExpander,
        pub check: gtk::CheckButton,
        pub icon: gtk::Image,
        pub name: gtk::Label,
        pub size: gtk::Label,
        pub bar: gtk::ProgressBar,
        /// Set while the check mark follows the tree, so that this does not count as a choice.
        pub loading: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileRow {
        const NAME: &'static str = "LdmFileRow";
        type Type = super::FileRow;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for FileRow {}
    impl WidgetImpl for FileRow {}
    impl BinImpl for FileRow {}
}

glib::wrapper! {
    pub struct FileNode(ObjectSubclass<imp::FileNode>);
}

impl FileNode {
    fn new(node: usize) -> Self {
        let object: Self = glib::Object::new();
        object.imp().node.set(node);
        object
    }

    fn node(&self) -> usize {
        self.imp().node.get()
    }
}

glib::wrapper! {
    pub struct FileTree(ObjectSubclass<imp::FileTree>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

glib::wrapper! {
    pub struct FileRow(ObjectSubclass<imp::FileRow>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl FileTree {
    pub fn new(shows_progress: bool) -> Self {
        let tree: Self = glib::Object::new();
        tree.imp().shows_progress.set(shows_progress);
        tree
    }

    fn build(&self) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = files)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                item.set_child(Some(&FileRow::new(item, &files)));
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = files)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                let row = item.child().and_downcast::<FileRow>().expect("set in setup");
                row.imp().expander.set_list_row(item.item().and_downcast_ref::<gtk::TreeListRow>());
                files.show_row(&row);
                files.imp().rows.borrow_mut().push(row);
            }
        ));
        factory.connect_unbind(glib::clone!(
            #[weak(rename_to = files)]
            self,
            move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
                let row = item.child().and_downcast::<FileRow>().expect("set in setup");
                row.imp().expander.set_list_row(None);
                files.imp().rows.borrow_mut().retain(|shown| *shown != row);
            }
        ));

        let list = gtk::ListView::builder()
            .factory(&factory)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .css_classes(["file-tree"])
            .build();
        list.update_property(&[gtk::accessible::Property::Label("Files")]);
        list.connect_activate(glib::clone!(
            #[weak(rename_to = files)]
            self,
            move |list, position| {
                let item = list.model().and_then(|model| model.item(position));
                let node = item.as_ref().and_then(node_of);
                if let Some(node) = node {
                    let is_chosen = files.imp().tree.borrow().node(node).choice() == Choice::Everything;
                    files.choose(node, !is_chosen);
                }
            }
        ));
        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .max_content_height(TALLEST)
            .propagate_natural_height(true)
            .hexpand(true)
            .build();
        self.append(&scroller);
        let _ = self.imp().list.set(list);
    }

    fn choose(&self, node: usize, chosen: bool) {
        self.imp().tree.borrow_mut().choose(node, chosen);
        self.refresh();
        self.emit_by_name::<()>("chosen", &[]);
    }

    pub fn choose_all(&self, chosen: bool) {
        let roots = self.imp().tree.borrow().roots().to_vec();
        for root in roots {
            self.imp().tree.borrow_mut().choose(root, chosen);
        }
        self.refresh();
        self.emit_by_name::<()>("chosen", &[]);
    }

    pub fn connect_chosen(&self, f: impl Fn(&Self) + 'static) {
        self.connect_closure("chosen", false, glib::closure_local!(move |files: Self| f(&files)));
    }

    /// Keeps rows, open folders and check marks if these are the same files as before.
    pub fn show(&self, files: &[TorrentFile]) {
        if self.imp().tree.borrow_mut().update(files) {
            return self.refresh();
        }
        self.reset(files);
    }

    /// Takes over the check marks, too.
    pub fn reset(&self, files: &[TorrentFile]) {
        let tree = self.imp().tree.clone();
        tree.replace(Tree::new(files));
        let roots = nodes(tree.borrow().roots());
        // A single folder has nothing to compare it with.
        let opens = tree.borrow().roots().len() == 1;
        let model = gtk::TreeListModel::new(roots, false, false, move |item| {
            let node = item.downcast_ref::<FileNode>()?.node();
            let tree = tree.borrow();
            let node = tree.node(node);
            node.is_folder().then(|| nodes(&node.children).upcast())
        });
        if opens && let Some(row) = model.row(0) {
            row.set_expanded(true);
        }
        let list = self.imp().list.get().expect("set by build()");
        list.set_model(Some(&gtk::NoSelection::new(Some(model))));
    }

    fn refresh(&self) {
        for row in &*self.imp().rows.borrow() {
            self.show_row(row);
        }
    }

    fn show_row(&self, row: &FileRow) {
        if let Some(node) = row.node() {
            row.show(self.imp().tree.borrow().node(node), self.imp().shows_progress.get());
        }
    }

    pub fn chosen(&self) -> Vec<u32> {
        self.imp().tree.borrow().chosen()
    }

    pub fn chosen_size(&self) -> u64 {
        self.imp().tree.borrow().chosen_size()
    }

    /// "3 of 5 files, 1.2 GB"
    pub fn summary(&self) -> String {
        let tree = self.imp().tree.borrow();
        let (chosen, files) = (tree.chosen().len(), tree.files());
        let size = format::size(tree.chosen_size());
        match files {
            1 => size,
            _ if chosen == files => format!("{files} files, {size}"),
            _ => format!("{chosen} of {files} files, {size}"),
        }
    }
}

fn nodes(indexes: &[usize]) -> gio::ListStore {
    indexes.iter().map(|&index| FileNode::new(index)).collect()
}

fn node_of(item: &glib::Object) -> Option<usize> {
    Some(item.downcast_ref::<gtk::TreeListRow>()?.item().and_downcast::<FileNode>()?.node())
}

impl FileRow {
    fn new(item: &gtk::ListItem, files: &FileTree) -> Self {
        let row: Self = glib::Object::new();
        let imp = row.imp();
        imp.list_item.set(Some(item));
        imp.icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        imp.name.set_xalign(0.0);
        imp.name.set_hexpand(true);
        imp.name.set_ellipsize(pango::EllipsizeMode::Middle);
        imp.name.set_has_tooltip(true);
        imp.name.connect_query_tooltip(|name, _, _, _, tooltip| {
            tooltip.set_text(Some(&name.text()));
            name.layout().is_ellipsized()
        });
        imp.size.set_css_classes(&["caption", "dimmed", "numeric"]);
        imp.bar.add_css_class("share");
        imp.bar.set_accessible_role(gtk::AccessibleRole::Presentation);
        imp.check.connect_toggled(glib::clone!(
            #[weak]
            row,
            #[weak]
            files,
            move |check| {
                if let Some(node) = row.node().filter(|_| !row.imp().loading.get()) {
                    files.choose(node, check.is_active());
                }
            }
        ));

        let line = gtk::Box::new(gtk::Orientation::Horizontal, 9);
        line.append(&imp.icon);
        line.append(&imp.name);
        line.append(&imp.size);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .valign(gtk::Align::Center)
            .build();
        text.append(&line);
        text.append(&imp.bar);
        let content = gtk::Box::builder().spacing(6).margin_top(6).margin_bottom(6).margin_end(6).build();
        content.append(&imp.check);
        content.append(&text);
        imp.expander.set_child(Some(&content));
        row.set_child(Some(&imp.expander));
        row
    }

    fn node(&self) -> Option<usize> {
        self.imp().list_item.upgrade()?.item().as_ref().and_then(node_of)
    }

    fn show(&self, node: &Node, shows_progress: bool) {
        let imp = self.imp();
        imp.loading.set(true);
        imp.check.set_active(node.choice() == Choice::Everything);
        imp.check.set_inconsistent(node.choice() == Choice::Some);
        imp.loading.set(false);
        if imp.name.text() != node.name {
            imp.name.set_text(&node.name);
            imp.check.update_property(&[gtk::accessible::Property::Label(&node.name)]);
            if node.is_folder() {
                imp.icon.set_icon_name(Some("folder-symbolic"));
            } else {
                imp.icon.set_from_gicon(&icon_for(&node.name));
            }
        }
        let is_chosen = node.choice() != Choice::Nothing;
        let shows_progress = shows_progress && is_chosen;
        let size = format::size(node.size);
        let text = match (shows_progress, (node.fraction() * 100.0) as u32) {
            (false, _) | (true, 100..) => size,
            (true, percent) => format!("{percent}\u{a0}% of {size}"),
        };
        set_text(&imp.size, &text);
        imp.bar.set_visible(shows_progress && node.fraction() < 1.0);
        set_fraction(&imp.bar, node.fraction());
        if let Some(item) = imp.list_item.upgrade() {
            item.set_accessible_label(&node.name);
            item.set_accessible_description(&if is_chosen { text } else { format!("{text}, not chosen") });
        }
    }
}
