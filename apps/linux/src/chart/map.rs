//! Map of a file: which stretches are there, and where the connections work.

use std::any::Any;

use ldm_ipc::types::{Connection, format};

use super::{Area, Canvas, Figure, Metrics, Readout, ReadoutRow};

const GAP: f32 = 2.0;
/// Leaves room for the outline of a connection.
const MARGIN: f32 = 2.0;
const SMALLEST_PITCH: f32 = 9.0;
/// Shades between nothing and everything.
const SHADES: usize = 8;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MapFigure {
    /// Percent, all stretches have the same length.
    pub cells: Vec<u8>,
    pub total: u64,
    pub connections: Vec<Connection>,
}

struct Grid {
    columns: usize,
    rows: usize,
    pitch: f32,
}

impl Grid {
    fn new(width: f32, cells: usize) -> Self {
        let pitch = |columns: usize| (width - 2.0 * MARGIN + GAP) / columns as f32;
        let columns = [64, 32].into_iter().find(|&columns| pitch(columns) >= SMALLEST_PITCH).unwrap_or(16);
        Self { columns, rows: cells.div_ceil(columns), pitch: pitch(columns) }
    }

    fn cell(&self, index: usize) -> Area {
        let size = self.pitch - GAP;
        Area {
            x: MARGIN + (index % self.columns) as f32 * self.pitch,
            y: MARGIN + (index / self.columns) as f32 * self.pitch,
            width: size,
            height: size,
        }
    }

    fn height(&self) -> f32 {
        self.rows as f32 * self.pitch - GAP + 2.0 * MARGIN
    }
}

impl MapFigure {
    fn cell_of(&self, position: u64) -> usize {
        let last = self.cells.len().saturating_sub(1);
        let cell = u128::from(position) * self.cells.len() as u128 / u128::from(self.total.max(1));
        (cell as usize).min(last)
    }

    fn stretch(&self, cell: usize) -> (u64, u64) {
        let edge =
            |cell: usize| (u128::from(self.total) * cell as u128 / self.cells.len().max(1) as u128) as u64;
        (edge(cell), edge(cell + 1))
    }

    /// Missing stretches between or after those that are there.
    fn gaps(&self) -> usize {
        self.cells.chunk_by(|a, b| (*a == 100) == (*b == 100)).filter(|run| run[0] < 100).count()
    }

    fn marks(&self) -> Vec<usize> {
        let mut cells: Vec<usize> =
            self.connections.iter().map(|connection| self.cell_of(connection.position)).collect();
        cells.sort_unstable();
        cells.dedup();
        cells
    }
}

fn shade(percent: u8) -> usize {
    match percent {
        0 => 0,
        100.. => SHADES,
        _ => 1 + usize::from(percent) * (SHADES - 1) / 100,
    }
}

impl Figure for MapFigure {
    fn height(&self, _metrics: Metrics, width: f32) -> f32 {
        if self.cells.is_empty() { 0.0 } else { Grid::new(width, self.cells.len()).height() }
    }

    fn draw(&self, canvas: &Canvas, marked: Option<usize>) -> Area {
        let palette = &canvas.palette;
        let grid = Grid::new(canvas.width, self.cells.len());
        let radius = (grid.pitch / 5.0).min(4.0);
        let areas = |shown: usize| {
            let cells = self.cells.iter().enumerate();
            cells.filter(move |&(_, &percent)| shade(percent) == shown).map(|(index, _)| grid.cell(index))
        };
        for shown in 0..=SHADES {
            let color = match shown {
                0 => palette.track(),
                SHADES => palette.received,
                _ => palette.partly(shown as f32 / SHADES as f32),
            };
            if let Some(path) = canvas.blocks(areas(shown), radius, false) {
                canvas.fill(&path, &color);
            }
        }
        let around = |index: usize| {
            let area = grid.cell(index);
            Area { x: area.x - 1.0, y: area.y - 1.0, width: area.width + 2.0, height: area.height + 2.0 }
        };
        if let Some(path) = canvas.blocks(self.marks().into_iter().map(around), radius + 1.0, false) {
            canvas.stroke(&path, 2.0, &palette.text);
        }
        let plot = Area { x: 0.0, y: 0.0, width: canvas.width, height: grid.height() };
        if let Some(cell) = marked {
            if let Some(path) = canvas.blocks([around(cell)], radius + 1.0, false) {
                canvas.stroke(&path, 2.0, &palette.dim_text());
            }
            let area = grid.cell(cell);
            canvas.bubble(&self.readout(cell), area.x + area.width / 2.0, plot);
        }
        plot
    }

    fn points(&self) -> usize {
        self.cells.len()
    }

    fn point_at(&self, plot: Area, x: f32, y: f32) -> Option<usize> {
        let grid = Grid::new(plot.width, self.cells.len());
        let (column, row) = ((x - MARGIN) / grid.pitch, (y - MARGIN) / grid.pitch);
        if column < 0.0 || row < 0.0 || column as usize >= grid.columns {
            return None;
        }
        Some(row as usize * grid.columns + column as usize).filter(|&cell| cell < self.cells.len())
    }

    fn row_length(&self, plot: Area) -> usize {
        Grid::new(plot.width, self.cells.len()).columns
    }

    fn readout(&self, cell: usize) -> Readout {
        let (start, end) = self.stretch(cell);
        let mut rows = vec![ReadoutRow {
            value: format!("{}\u{a0}%", self.cells[cell]),
            label: "there".into(),
            color: None,
        }];
        let here = self.connections.iter().filter(|connection| self.cell_of(connection.position) == cell);
        rows.extend(here.map(|connection| ReadoutRow {
            value: format::speed(connection.speed),
            label: "connection".into(),
            color: None,
        }));
        Readout { title: format!("{} to {}", format::size(start), format::size(end)), rows }
    }

    fn description(&self) -> String {
        let cells = self.cells.len().max(1);
        let percent = self.cells.iter().map(|&percent| usize::from(percent)).sum::<usize>() / cells;
        let mut parts = vec![format!("{percent}\u{a0}% there")];
        match self.gaps() {
            0 => {}
            1 => parts.push("1 gap".into()),
            gaps => parts.push(format!("{gaps} gaps")),
        }
        match self.connections.len() {
            0 => {}
            1 => parts.push("1 connection".into()),
            count => parts.push(format!("{count} connections")),
        }
        format!("Map of the file: {}", parts.join(", "))
    }

    fn is_same(&self, other: &dyn Any) -> bool {
        other.downcast_ref() == Some(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(position: u64) -> Connection {
        Connection { position, ..Connection::default() }
    }

    fn map(cells: Vec<u8>, total: u64, positions: &[u64]) -> MapFigure {
        MapFigure { cells, total, connections: positions.iter().map(|&position| at(position)).collect() }
    }

    #[test]
    fn a_wide_map_has_longer_rows() {
        let shape = |width| {
            let grid = Grid::new(width, 256);
            (grid.columns, grid.rows)
        };
        assert_eq!(shape(280.0), (16, 16));
        assert_eq!(shape(312.0), (32, 8));
        assert_eq!(shape(760.0), (64, 4));
        assert_eq!(shape(4000.0), (64, 4));
    }

    #[test]
    fn cells_fill_the_width() {
        for width in [300.0, 459.0, 760.0] {
            let grid = Grid::new(width, 256);
            assert!((grid.cell(grid.columns - 1).right() - (width - MARGIN)).abs() < 0.01, "{width}");
            assert!((grid.cell(255).bottom() + MARGIN - grid.height()).abs() < 0.01, "{width}");
        }
    }

    #[test]
    fn the_pointer_finds_the_cell_it_is_on() {
        let map = map(vec![0; 256], 256_000, &[]);
        let width = 760.0;
        let grid = Grid::new(width, 256);
        let plot = Area { x: 0.0, y: 0.0, width, height: grid.height() };
        for cell in [0, 1, 63, 64, 200, 255] {
            let area = grid.cell(cell);
            assert_eq!(map.point_at(plot, area.x + 2.0, area.y + 2.0), Some(cell));
        }
        assert_eq!(map.point_at(plot, -5.0, 5.0), None);
        assert_eq!(map.point_at(plot, 5.0, 500.0), None);
    }

    #[test]
    fn positions_belong_to_the_stretch_they_are_in() {
        let huge = map(vec![0; 256], 5_000_000_000_000, &[0, 4_999_999_999_999, 5_000_000_000_000]);
        assert_eq!(huge.marks(), [0, 255]);
        let (start, end) = huge.stretch(255);
        assert_eq!((start, end), (4_980_468_750_000, 5_000_000_000_000));
        let tiny = map(vec![100; 256], 3, &[1]);
        assert_eq!(tiny.marks(), [85]);
        assert_eq!(map(vec![0; 256], 0, &[7]).marks(), [255]);
    }

    #[test]
    fn beginnings_are_visible_and_only_complete_cells_look_complete() {
        assert_eq!((shade(0), shade(1), shade(99), shade(100)), (0, 1, SHADES - 1, SHADES));
    }

    #[test]
    fn the_description_counts_gaps_and_connections() {
        let mut cells = vec![100; 4];
        assert_eq!(map(cells.clone(), 100, &[]).description(), "Map of the file: 100\u{a0}% there");
        cells[1] = 0;
        assert_eq!(
            map(cells.clone(), 100, &[30]).description(),
            "Map of the file: 75\u{a0}% there, 1 gap, 1 connection"
        );
        cells[3] = 20;
        assert_eq!(
            map(cells, 100, &[30, 80]).description(),
            "Map of the file: 55\u{a0}% there, 2 gaps, 2 connections"
        );
    }

    #[test]
    fn a_readout_names_the_stretch_and_the_connections_in_it() {
        let mut map = map(vec![50; 4], 4_000_000, &[1_200_000]);
        map.connections[0].speed = 3_000_000;
        assert_eq!(map.readout(1).spoken(), "1.0 MB to 2.0 MB, 50\u{a0}% there, 3.0 MB/s connection");
        assert_eq!(map.readout(0).rows.len(), 1);
    }
}
