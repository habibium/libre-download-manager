//! Gives a single child a preferred width that it may shrink below. An `AdwDialog`
//! that follows the height of its content ignores its own `content-width`.

use std::cell::Cell;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PreferredWidth {
        pub width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferredWidth {
        const NAME: &'static str = "LdmPreferredWidth";
        type Type = super::PreferredWidth;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for PreferredWidth {}

    impl LayoutManagerImpl for PreferredWidth {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let Some(child) = widget.first_child() else { return (0, 0, -1, -1) };
            let (minimum, natural, ..) = child.measure(orientation, for_size);
            match orientation {
                gtk::Orientation::Horizontal => (minimum, minimum.max(self.width.get()), -1, -1),
                _ => (minimum, natural, -1, -1),
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, baseline: i32) {
            if let Some(child) = widget.first_child() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct PreferredWidth(ObjectSubclass<imp::PreferredWidth>) @extends gtk::LayoutManager;
}

impl PreferredWidth {
    pub fn new(width: i32) -> Self {
        let layout: Self = glib::Object::new();
        layout.imp().width.set(width);
        layout
    }
}
