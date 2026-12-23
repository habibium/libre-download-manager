//! Charts. One widget does the pointer, the keys, colours and screen readers for all of them; what it
//! shows is a [`Figure`], plain data that knows how to draw itself.

mod canvas;
mod days;
mod key;
mod map;
mod scale;
mod speed;

use std::any::Any;
use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use canvas::Raster;
pub use canvas::{Area, Canvas};
pub use days::{Day, DaysFigure};
pub use key::KeyFigure;
pub use map::MapFigure;
pub use speed::SpeedFigure;

/// What a figure needs to know to choose its size.
#[derive(Clone, Copy)]
pub struct Metrics {
    /// Height of a line of small text.
    pub line_height: f32,
}

pub struct ReadoutRow {
    pub value: String,
    pub label: String,
    pub color: Option<gdk::RGBA>,
}

/// Exact values of one point.
pub struct Readout {
    pub title: String,
    pub rows: Vec<ReadoutRow>,
}

impl Readout {
    fn spoken(&self) -> String {
        let rows = self.rows.iter().map(|row| match row.label.is_empty() {
            true => row.value.clone(),
            false => format!("{} {}", row.value, row.label),
        });
        std::iter::once(self.title.clone()).chain(rows).collect::<Vec<_>>().join(", ")
    }
}

pub trait Figure: 'static {
    fn minimum_width(&self) -> f32 {
        60.0
    }
    fn height(&self, metrics: Metrics, width: f32) -> f32;
    /// Returns where the points are, which `point_at` gets back.
    fn draw(&self, canvas: &Canvas, marked: Option<usize>) -> Area;
    /// How many points have a readout.
    fn points(&self) -> usize;
    fn point_at(&self, plot: Area, x: f32, y: f32) -> Option<usize>;
    /// How many points further the up and down keys go.
    fn row_length(&self, _plot: Area) -> usize {
        10
    }
    fn readout(&self, point: usize) -> Readout;
    /// The essence, for screen readers.
    fn description(&self) -> String;
    fn is_same(&self, other: &dyn Any) -> bool;
    fn as_any(&self) -> &dyn Any;
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Chart {
        pub(super) figure: RefCell<Option<Box<dyn Figure>>>,
        pub(super) plot: Cell<Area>,
        pub(super) pointer: Cell<Option<(f32, f32)>>,
        /// Chosen with the keyboard.
        pub(super) chosen: Cell<Option<usize>>,
        pub(super) description: RefCell<String>,
        pub(super) height: Cell<f32>,
        /// At the time of the last drawing.
        pub(super) raster: Cell<Raster>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Chart {
        const NAME: &'static str = "LdmChart";
        type Type = super::Chart;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("chart");
            class.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for Chart {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_up();
        }
    }

    impl WidgetImpl for Chart {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let figure = self.figure.borrow();
            let minimum = figure.as_ref().map_or(0.0, |figure| figure.minimum_width());
            if orientation == gtk::Orientation::Horizontal {
                return (minimum as i32, minimum as i32, -1, -1);
            }
            let line_height = canvas::caption(self.obj().upcast_ref(), "0").pixel_size().1 as f32;
            let width = if for_size < 0 { minimum } else { for_size as f32 };
            let height = figure.as_ref().map_or(0.0, |figure| figure.height(Metrics { line_height }, width));
            self.height.set(height);
            let height = height.ceil() as i32;
            (height, height, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let chart = self.obj();
            let Some(figure) = &*self.figure.borrow() else { return };
            let canvas = Canvas::new(chart.upcast_ref(), snapshot);
            self.raster.set(Raster::of(chart.upcast_ref()));
            let marked = chart.marked(figure.as_ref());
            self.plot.set(figure.draw(&canvas, marked));
        }
    }
}

glib::wrapper! {
    pub struct Chart(ObjectSubclass<imp::Chart>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Chart {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Chart {
    pub fn new(figure: impl Figure) -> Self {
        let chart = Self::default();
        chart.show(figure);
        chart
    }

    fn set_up(&self) {
        self.set_overflow(gtk::Overflow::Visible);
        let style = adw::StyleManager::for_display(&self.display());
        self.follow_style(&style);
        for property in ["dark", "high-contrast"] {
            style.connect_notify_local(
                Some(property),
                glib::clone!(
                    #[weak(rename_to = chart)]
                    self,
                    move |style, _| chart.follow_style(style)
                ),
            );
        }

        let motion = gtk::EventControllerMotion::new();
        let point = glib::clone!(
            #[weak(rename_to = chart)]
            self,
            move |_: &gtk::EventControllerMotion, x: f64, y: f64| chart.point_to(Some((x as f32, y as f32)))
        );
        motion.connect_enter(point.clone());
        motion.connect_motion(point);
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = chart)]
            self,
            move |_| chart.point_to(None)
        ));
        self.add_controller(motion);

        // Touch has no pointer that hovers.
        let press = gtk::GestureClick::new();
        press.connect_pressed(glib::clone!(
            #[weak(rename_to = chart)]
            self,
            move |_, _, x, y| {
                chart.grab_focus();
                chart.point_to(Some((x as f32, y as f32)));
            }
        ));
        self.add_controller(press);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = chart)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| chart.key_pressed(key)
        ));
        self.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = chart)]
            self,
            move |_| {
                if chart.imp().chosen.take().is_some() {
                    chart.queue_draw();
                }
            }
        ));
        self.add_controller(focus);
    }

    fn follow_style(&self, style: &adw::StyleManager) {
        for (class, active) in [("dark", style.is_dark()), ("high-contrast", style.is_high_contrast())] {
            if active {
                self.add_css_class(class);
            } else {
                self.remove_css_class(class);
            }
        }
        self.queue_draw();
    }

    /// Draws only if something is different.
    pub fn show<F: Figure>(&self, figure: F) {
        let imp = self.imp();
        if imp.figure.borrow().as_ref().is_some_and(|shown| figure.is_same(shown.as_any())) {
            if self.is_mapped() && Raster::of(self.upcast_ref()).is_off(imp.raster.get()) {
                self.queue_draw();
            }
            return;
        }
        let description = figure.description();
        if *imp.description.borrow() != description {
            self.update_property(&[gtk::accessible::Property::Label(&description)]);
            imp.description.replace(description);
        }
        self.set_focusable(figure.points() > 0);
        let line_height = canvas::caption(self.upcast_ref(), "0").pixel_size().1 as f32;
        let height = figure.height(Metrics { line_height }, self.width() as f32);
        imp.figure.replace(Some(Box::new(figure)));
        if height != imp.height.get() {
            self.queue_resize();
        }
        self.queue_draw();
    }

    fn marked(&self, figure: &dyn Figure) -> Option<usize> {
        let (plot, points) = (self.imp().plot.get(), figure.points());
        let pointed = self.imp().pointer.get().and_then(|(x, y)| figure.point_at(plot, x, y));
        pointed.or(self.imp().chosen.get()).filter(|&point| point < points)
    }

    fn point_to(&self, pointer: Option<(f32, f32)>) {
        let imp = self.imp();
        let pointer = pointer.map(|(x, y)| {
            (if self.direction() == gtk::TextDirection::Rtl { self.width() as f32 - x } else { x }, y)
        });
        let Some(figure) = &*imp.figure.borrow() else { return };
        let before = self.marked(figure.as_ref());
        imp.pointer.set(pointer);
        if self.marked(figure.as_ref()) != before {
            self.queue_draw();
        }
    }

    fn key_pressed(&self, key: gdk::Key) -> glib::Propagation {
        let imp = self.imp();
        let Some(figure) = &*imp.figure.borrow() else { return glib::Propagation::Proceed };
        let points = figure.points();
        if points == 0 {
            return glib::Propagation::Proceed;
        }
        let is_rtl = self.direction() == gtk::TextDirection::Rtl;
        let row = figure.row_length(imp.plot.get());
        let chosen = imp.chosen.get();
        let last = points - 1;
        let point = match (key, chosen) {
            (gdk::Key::Escape, Some(_)) => {
                imp.chosen.set(None);
                self.queue_draw();
                return glib::Propagation::Stop;
            }
            (gdk::Key::Home, _) => 0,
            (gdk::Key::End, _) => last,
            (gdk::Key::Left | gdk::Key::Right, None) => last,
            (gdk::Key::Left | gdk::Key::Right, Some(point)) => {
                if (key == gdk::Key::Left) != is_rtl {
                    point.saturating_sub(1)
                } else {
                    (point + 1).min(last)
                }
            }
            (gdk::Key::Page_Up, point) => point.unwrap_or(last).saturating_sub(row),
            (gdk::Key::Page_Down, point) => (point.unwrap_or(last) + row).min(last),
            _ => return glib::Propagation::Proceed,
        };
        imp.chosen.set(Some(point));
        self.announce(&figure.readout(point).spoken(), gtk::AccessibleAnnouncementPriority::Medium);
        self.queue_draw();
        glib::Propagation::Stop
    }
}
