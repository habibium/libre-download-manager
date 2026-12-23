//! Drawing in a chart: colours of the theme, whole device pixels, and right-to-left layouts.
//!
//! Figures use coordinates in the reading direction, with 0 where a line of text begins.

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk, pango};

use super::Readout;

/// Share of a normal letter, like the `caption` style of libadwaita.
const CAPTION: f64 = 0.82;
const BUBBLE_PADDING: f32 = 8.0;
const BUBBLE_DISTANCE: f32 = 10.0;

#[derive(Clone, Copy)]
pub struct Palette {
    pub received: gdk::RGBA,
    pub sent: gdk::RGBA,
    pub text: gdk::RGBA,
    pub surface: gdk::RGBA,
    is_high_contrast: bool,
}

impl Palette {
    /// The style sheet gives charts the accent colour as their own, so that a theme can change it.
    pub fn of(chart: &gtk::Widget) -> Self {
        let style = adw::StyleManager::for_display(&chart.display());
        let received = chart.color();
        Self {
            received,
            sent: partner(received, style.is_dark()),
            text: chart.parent().map_or(received, |parent| parent.color()),
            surface: if style.is_dark() { rgb(0x36363a) } else { rgb(0xffffff) },
            is_high_contrast: style.is_high_contrast(),
        }
    }

    pub fn dim_text(&self) -> gdk::RGBA {
        self.text.with_alpha(if self.is_high_contrast { 0.9 } else { 0.6 })
    }

    pub fn grid(&self) -> gdk::RGBA {
        self.text.with_alpha(if self.is_high_contrast { 0.4 } else { 0.1 })
    }

    /// Where something is missing.
    pub fn track(&self) -> gdk::RGBA {
        self.text.with_alpha(if self.is_high_contrast { 0.25 } else { 0.1 })
    }

    /// A stretch that has arrived in part, from 0 to 1. Clearly less than a complete one.
    pub fn partly(&self, fraction: f32) -> gdk::RGBA {
        self.received.with_alpha(0.25 + 0.5 * fraction)
    }

    pub fn wash(&self) -> gdk::RGBA {
        self.received.with_alpha(if self.is_high_contrast { 0.25 } else { 0.14 })
    }
}

/// Tells sent from received for every accent colour of the system, also with colour blindness: another
/// hue, and darker on light ground or lighter on dark ground.
fn partner(accent: gdk::RGBA, is_dark: bool) -> gdk::RGBA {
    let is_cool = (170.0..=315.0).contains(&hue(accent));
    rgb(match (is_cool, is_dark) {
        (true, false) => 0xc64600,
        (true, true) => 0xffa348,
        (false, false) => 0x1a5fb4,
        (false, true) => 0x99c1f1,
    })
}

/// For the dark ground of a bubble.
fn lighter(color: gdk::RGBA) -> gdk::RGBA {
    let part = |value: f32| value + (1.0 - value) * 0.35;
    gdk::RGBA::new(part(color.red()), part(color.green()), part(color.blue()), 1.0)
}

/// In degrees.
fn hue(color: gdk::RGBA) -> f32 {
    let (red, green, blue) = (color.red(), color.green(), color.blue());
    let highest = red.max(green).max(blue);
    let range = highest - red.min(green).min(blue);
    if range == 0.0 {
        return 0.0;
    }
    let sector = if highest == red {
        (green - blue) / range
    } else if highest == green {
        (blue - red) / range + 2.0
    } else {
        (red - green) / range + 4.0
    };
    (sector * 60.0).rem_euclid(360.0)
}

fn rgb(hex: u32) -> gdk::RGBA {
    let part = |shift: u32| (hex >> shift & 0xff) as f32 / 255.0;
    gdk::RGBA::new(part(16), part(8), part(0), 1.0)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
}

pub struct Text {
    layout: pango::Layout,
    pub width: f32,
    pub height: f32,
}

/// Where the pixels of the screen are. A chart that is moved, as by scrolling, may be between them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Raster {
    scale: f64,
    origin: (f64, f64),
}

impl Raster {
    pub fn of(chart: &gtk::Widget) -> Self {
        let Some(native) = chart.native() else { return Self { scale: 1.0, origin: (0.0, 0.0) } };
        let scale = native.surface().map_or(1.0, |surface| surface.scale());
        let (x, y) = native.surface_transform();
        let point = chart.compute_point(&native, &graphene::Point::zero()).unwrap_or(graphene::Point::zero());
        Self { scale, origin: (x + f64::from(point.x()), y + f64::from(point.y())) }
    }

    /// Whether lines that are sharp on one are blurred on the other.
    pub fn is_off(self, other: Self) -> bool {
        let shift = |a: f64, b: f64| ((a - b) * self.scale - ((a - b) * self.scale).round()).abs() > 0.1;
        self.scale != other.scale
            || shift(self.origin.0, other.origin.0)
            || shift(self.origin.1, other.origin.1)
    }
}

pub struct Canvas<'a> {
    snapshot: &'a gtk::Snapshot,
    chart: &'a gtk::Widget,
    pub width: f32,
    pub height: f32,
    pub palette: Palette,
    is_rtl: bool,
    /// Device pixels per unit, and where the chart begins on the screen.
    scale: f64,
    origin: (f64, f64),
}

impl<'a> Canvas<'a> {
    pub fn new(chart: &'a gtk::Widget, snapshot: &'a gtk::Snapshot) -> Self {
        let Raster { scale, origin } = Raster::of(chart);
        Self {
            snapshot,
            chart,
            width: chart.width() as f32,
            height: chart.height() as f32,
            palette: Palette::of(chart),
            is_rtl: chart.direction() == gtk::TextDirection::Rtl,
            scale,
            origin,
        }
    }

    /// The nearest edge between two device pixels.
    fn snap(&self, value: f32, origin: f64) -> f32 {
        (((f64::from(value) + origin) * self.scale).round() / self.scale - origin) as f32
    }

    pub fn snap_y(&self, y: f32) -> f32 {
        self.snap(y, self.origin.1)
    }

    /// A line of one unit, but of whole device pixels.
    fn hairline(&self) -> f32 {
        (self.scale.floor().max(1.0) / self.scale) as f32
    }

    /// In widget coordinates.
    fn mirrored(&self, x: f32) -> f32 {
        if self.is_rtl { self.width - x } else { x }
    }

    fn rect(&self, area: Area) -> graphene::Rect {
        let x = if self.is_rtl { self.width - area.right() } else { area.x };
        let (left, right) = (self.snap(x, self.origin.0), self.snap(x + area.width, self.origin.0));
        let (top, bottom) = (self.snap_y(area.y), self.snap_y(area.bottom()));
        graphene::Rect::new(left, top, right - left, bottom - top)
    }

    pub fn horizontal_line(&self, y: f32, area: Area, color: &gdk::RGBA) {
        let line = Area { y: self.snap_y(y), height: self.hairline(), ..area };
        self.snapshot.append_color(color, &self.rect(line));
    }

    pub fn vertical_line(&self, x: f32, area: Area, color: &gdk::RGBA) {
        let line = Area { x, width: self.hairline(), ..area };
        self.snapshot.append_color(color, &self.rect(line));
    }

    pub fn dashed_line(&self, y: f32, area: Area, color: &gdk::RGBA) {
        let y = self.snap_y(y) + self.hairline() / 2.0;
        let path = self.line(&[(area.x, y), (area.right(), y)]);
        let stroke = gsk::Stroke::builder(1.5).dash(&[6.0, 4.0]).build();
        self.snapshot.append_stroke(&path, &stroke, color);
    }

    pub fn line(&self, points: &[(f32, f32)]) -> gsk::Path {
        let builder = gsk::PathBuilder::new();
        self.add_line(&builder, points);
        builder.to_path()
    }

    fn add_line(&self, builder: &gsk::PathBuilder, points: &[(f32, f32)]) {
        for (index, &(x, y)) in points.iter().enumerate() {
            if index == 0 {
                builder.move_to(self.mirrored(x), y);
            } else {
                builder.line_to(self.mirrored(x), y);
            }
        }
    }

    /// Everything between the line and `bottom`.
    pub fn below(&self, points: &[(f32, f32)], bottom: f32) -> gsk::Path {
        let builder = gsk::PathBuilder::new();
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            self.add_line(&builder, points);
            builder.line_to(self.mirrored(last.0), bottom);
            builder.line_to(self.mirrored(first.0), bottom);
            builder.close();
        }
        builder.to_path()
    }

    /// With round corners, for `fill`. `flat_bottom` is for bars that stand on a baseline.
    pub fn blocks(
        &self,
        areas: impl IntoIterator<Item = Area>,
        radius: f32,
        flat_bottom: bool,
    ) -> Option<gsk::Path> {
        let builder = gsk::PathBuilder::new();
        let mut any = false;
        for area in areas {
            let rect = self.rect(area);
            let round = radius.min(rect.width() / 2.0).min(rect.height()).max(0.0);
            let (top, bottom) = (graphene::Size::new(round, round), if flat_bottom { 0.0 } else { round });
            let bottom = graphene::Size::new(bottom, bottom);
            builder.add_rounded_rect(&gsk::RoundedRect::new(rect, top, top, bottom, bottom));
            any = true;
        }
        any.then(|| builder.to_path())
    }

    pub fn fill(&self, path: &gsk::Path, color: &gdk::RGBA) {
        self.snapshot.append_fill(path, gsk::FillRule::Winding, color);
    }

    pub fn stroke(&self, path: &gsk::Path, width: f32, color: &gdk::RGBA) {
        let stroke =
            gsk::Stroke::builder(width).line_join(gsk::LineJoin::Round).line_cap(gsk::LineCap::Round).build();
        self.snapshot.append_stroke(path, &stroke, color);
    }

    /// With a ring in the colour of the background, so that it stands out from the line it is on.
    pub fn dot(&self, (x, y): (f32, f32), color: &gdk::RGBA) {
        for (radius, color) in [(6.0, &self.palette.surface), (4.0, color)] {
            let builder = gsk::PathBuilder::new();
            builder.add_circle(&graphene::Point::new(self.mirrored(x), y), radius);
            self.fill(&builder.to_path(), color);
        }
    }

    pub fn text(&self, text: &str) -> Text {
        self.styled_text(text, pango::Weight::Normal)
    }

    fn styled_text(&self, text: &str, weight: pango::Weight) -> Text {
        let layout = caption(self.chart, text);
        if weight != pango::Weight::Normal {
            let attributes = layout.attributes().unwrap_or_default();
            attributes.insert(pango::AttrInt::new_weight(weight));
            layout.set_attributes(Some(&attributes));
        }
        let (width, height) = layout.pixel_size();
        Text { layout, width: width as f32, height: height as f32 }
    }

    pub fn put(&self, text: &Text, x: f32, y: f32, color: &gdk::RGBA) {
        let left = if self.is_rtl { self.width - x - text.width } else { x };
        self.snapshot.save();
        self.snapshot.translate(&graphene::Point::new(left.round(), y.round()));
        self.snapshot.append_layout(&text.layout, color);
        self.snapshot.restore();
    }

    /// Looks like a tooltip of the system, but is there at once and follows the pointer.
    pub fn bubble(&self, readout: &Readout, x: f32, within: Area) {
        const LINE_WIDTH: f32 = 10.0;
        let (white, dim) = (rgb(0xffffff), rgb(0xffffff).with_alpha(0.75));
        let title = self.text(&readout.title);
        let rows: Vec<(Text, Text, Option<gdk::RGBA>)> = readout
            .rows
            .iter()
            .map(|row| (self.styled_text(&row.value, pango::Weight::Bold), self.text(&row.label), row.color))
            .collect();
        let indent = if rows.iter().any(|(.., color)| color.is_some()) { LINE_WIDTH + 6.0 } else { 0.0 };
        let gap = |label: &Text| if label.width > 0.0 { 6.0 } else { 0.0 };
        let content = rows
            .iter()
            .map(|(value, label, _)| indent + value.width + gap(label) + label.width)
            .fold(title.width, f32::max);
        let size = (
            content + 2.0 * BUBBLE_PADDING,
            title.height + rows.iter().map(|(value, ..)| value.height).sum::<f32>() + 2.0 * BUBBLE_PADDING,
        );
        let after = x + BUBBLE_DISTANCE;
        let x = if after + size.0 <= self.width { after } else { (x - BUBBLE_DISTANCE - size.0).max(0.0) };
        let y = within.y.min((self.height - size.1).max(0.0));

        let area = Area { x, y, width: size.0, height: size.1 };
        if let Some(path) = self.blocks([area], 9.0, false) {
            self.fill(&path, &gdk::RGBA::new(0.0, 0.0, 0.02, 0.85));
            self.stroke(&path, self.hairline(), &white.with_alpha(0.1));
        }
        let (x, mut y) = (x + BUBBLE_PADDING, y + BUBBLE_PADDING);
        self.put(&title, x, y, &dim);
        y += title.height;
        for (value, label, color) in &rows {
            if let Some(color) = color {
                let middle = y + value.height / 2.0;
                self.stroke(&self.line(&[(x, middle), (x + LINE_WIDTH, middle)]), 3.0, &lighter(*color));
            }
            self.put(value, x + indent, y, &white);
            self.put(label, x + indent + value.width + gap(label), y, &dim);
            y += value.height;
        }
    }
}

/// Digits have the same width, so that labels do not tremble.
pub fn caption(widget: &gtk::Widget, text: &str) -> pango::Layout {
    let layout = widget.create_pango_layout(Some(text));
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrFloat::new_scale(CAPTION));
    attributes.insert(pango::AttrFontFeatures::new("tnum"));
    layout.set_attributes(Some(&attributes));
    layout
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_never_has_the_colour_family_of_received() {
        // The accent colours of libadwaita: background, on light and on dark ground.
        let cool = [
            [0x3584e4, 0x0461be, 0x81d0ff],
            [0x2190a4, 0x007184, 0x7bdff4],
            [0x9141ac, 0x8939a4, 0xfba7ff],
            [0x6f8396, 0x526678, 0xbbd1e5],
        ];
        let warm = [
            [0x3a944a, 0x15772e, 0x8de698],
            [0xc88800, 0x905300, 0xffc057],
            [0xed5b00, 0xb62200, 0xff9c5b],
            [0xe62d42, 0xc00023, 0xff888c],
            [0xd56199, 0xa2326c, 0xffa0d8],
        ];
        for color in cool.as_flattened() {
            assert_eq!(partner(rgb(*color), false), rgb(0xc64600), "{color:06x}");
        }
        for color in warm.as_flattened() {
            assert_eq!(partner(rgb(*color), true), rgb(0x99c1f1), "{color:06x}");
        }
    }

    #[test]
    fn only_a_move_by_part_of_a_pixel_blurs() {
        let at = |scale, x| Raster { scale, origin: (x, 0.0) };
        assert!(!at(1.0, 5.0).is_off(at(1.0, 900.0)));
        assert!(at(1.5, 5.0).is_off(at(1.5, 6.0)));
        assert!(!at(1.5, 5.0).is_off(at(1.5, 7.0)));
        assert!(at(2.0, 5.0).is_off(at(1.0, 5.0)));
    }

    #[test]
    fn hues() {
        assert_eq!(hue(rgb(0xff0000)), 0.0);
        assert_eq!(hue(rgb(0x00ff00)), 120.0);
        assert_eq!(hue(rgb(0x0000ff)), 240.0);
        assert_eq!(hue(rgb(0x808080)), 0.0);
    }
}
