//! Explains a colour or shape of a chart next to it.

use std::any::Any;

use super::{Area, Canvas, Figure, Metrics, Readout};

const SIZE: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFigure {
    Received,
    Sent,
    /// Of the map.
    There,
    Partly,
    Missing,
    Connection,
}

impl Figure for KeyFigure {
    fn minimum_width(&self) -> f32 {
        SIZE
    }

    fn height(&self, _metrics: Metrics, _width: f32) -> f32 {
        SIZE
    }

    fn draw(&self, canvas: &Canvas, _marked: Option<usize>) -> Area {
        let palette = &canvas.palette;
        let middle = canvas.height / 2.0;
        let line = |color| canvas.stroke(&canvas.line(&[(1.5, middle), (SIZE - 1.5, middle)]), 3.0, color);
        let block = |color| {
            let area = Area { x: 1.0, y: middle - 5.0, width: 10.0, height: 10.0 };
            canvas.fill(&canvas.blocks([area], 2.0, false).expect("one block"), color);
        };
        match self {
            Self::Received => line(&palette.received),
            Self::Sent => line(&palette.sent),
            Self::There => block(&palette.received),
            Self::Partly => block(&palette.partly(0.5)),
            Self::Missing => block(&palette.track()),
            Self::Connection => {
                let area = Area { x: 2.0, y: middle - 4.0, width: 8.0, height: 8.0 };
                canvas.stroke(&canvas.blocks([area], 2.0, false).expect("one block"), 2.0, &palette.text);
            }
        }
        Area::default()
    }

    fn points(&self) -> usize {
        0
    }

    fn point_at(&self, _plot: Area, _x: f32, _y: f32) -> Option<usize> {
        None
    }

    fn readout(&self, _point: usize) -> Readout {
        Readout { title: String::new(), rows: Vec::new() }
    }

    fn description(&self) -> String {
        String::new()
    }

    fn is_same(&self, other: &dyn Any) -> bool {
        other.downcast_ref() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
