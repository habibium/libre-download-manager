use adw::prelude::*;
use ldm_ipc::types::{DownloadDetails, DownloadInfo, format};

use crate::chart::{Chart, KeyFigure, MapFigure};
use crate::widgets::{card, dim_label, set_text, swatch, wrapping};

pub struct PartsSection {
    pub root: adw::PreferencesGroup,
    chart: Chart,
    connections: gtk::Label,
    keys: Vec<(KeyFigure, gtk::Box)>,
}

impl Default for PartsSection {
    fn default() -> Self {
        let chart = Chart::default();
        let connections = dim_label("");
        connections.remove_css_class("dimmed");
        connections.add_css_class("numeric");
        let keys: Vec<_> = [
            (KeyFigure::There, "There"),
            (KeyFigure::Partly, "In part"),
            (KeyFigure::Missing, "Missing"),
            (KeyFigure::Connection, "Connection"),
        ]
        .map(|(key, name)| {
            let item = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            item.append(&swatch(key));
            item.append(&dim_label(name));
            (key, item)
        })
        .into();
        let legend = wrapping(keys.iter().map(|(_, item)| item.clone()), 18);
        let root = adw::PreferencesGroup::builder().title("Parts").build();
        root.add(&card(&[chart.upcast_ref(), legend.upcast_ref(), connections.upcast_ref()]));
        Self { root, chart, connections, keys }
    }
}

impl PartsSection {
    pub fn show(&self, info: &DownloadInfo, details: &DownloadDetails) {
        let total = info.total.unwrap_or(0);
        let is_over = details.map.iter().all(|&percent| percent == 100);
        // A complete map tells nothing that the list does not.
        self.root.set_visible(total > 0 && !is_over);
        if is_over {
            return;
        }
        let connections = &details.connections;
        self.chart.show(MapFigure { cells: details.map.clone(), total, connections: connections.clone() });
        for (key, item) in &self.keys {
            item.set_visible(match key {
                KeyFigure::Partly => details.map.iter().any(|percent| (1..100).contains(percent)),
                KeyFigure::Connection => !connections.is_empty(),
                _ => true,
            });
        }
        self.connections.set_visible(!connections.is_empty());
        set_text(&self.connections, &describe(connections.iter().map(|connection| connection.speed)));
    }
}

/// "4 connections with 900.0 kB/s to 1.2 MB/s each"
fn describe(speeds: impl Iterator<Item = u64> + Clone) -> String {
    let count = speeds.clone().count();
    let (slowest, fastest) = (speeds.clone().min().unwrap_or(0), speeds.max().unwrap_or(0));
    let (slowest, fastest) = (format::speed(slowest), format::speed(fastest));
    match count {
        1 => format!("1 connection with {fastest}"),
        _ if slowest == fastest => format!("{count} connections with {fastest} each"),
        _ => format!("{count} connections with {slowest} to {fastest} each"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_are_summed_up() {
        assert_eq!(describe([5000].into_iter()), "1 connection with 5.0 kB/s");
        assert_eq!(describe([5000, 5000].into_iter()), "2 connections with 5.0 kB/s each");
        assert_eq!(describe([9000, 5000].into_iter()), "2 connections with 5.0 kB/s to 9.0 kB/s each");
    }
}
