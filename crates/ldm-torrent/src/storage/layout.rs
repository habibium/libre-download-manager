//! Which name every file gets. The torrent suggests them, and nothing in there is trusted.

use std::collections::{HashMap, HashSet};

use ldm_engine::files;

use crate::metainfo::Metainfo;

/// Within the limits of all systems, with room for the download folder. What is longer goes to the
/// top folder.
const MAX_PATH: usize = 700;
const MAX_FOLDERS: usize = 16;

/// Relative to the folder of the torrent, with `/` between the parts. A single file is called `name`.
pub fn names(meta: &Metainfo, name: &str) -> Vec<String> {
    if meta.is_file {
        return vec![name.to_owned()];
    }
    let mut layout = Layout::default();
    meta.files
        .iter()
        .map(|file| {
            let (name, folders) = file.path.split_last().expect("checked by the parser");
            let folder = layout.folder(folders);
            let folder = if folder.len() > MAX_PATH || folders.len() > MAX_FOLDERS { "" } else { &folder };
            layout.unique(folder, name)
        })
        .collect()
}

#[derive(Default)]
struct Layout {
    /// In lower case, since not every drive distinguishes that.
    used: HashSet<String>,
    folders: HashMap<Vec<String>, String>,
    /// Where to go on counting, so that a million equal names stay cheap.
    numbers: HashMap<String, u32>,
}

impl Layout {
    fn folder(&mut self, path: &[String]) -> String {
        let Some((name, parents)) = path.split_last() else { return String::new() };
        if let Some(known) = self.folders.get(path) {
            return known.clone();
        }
        if path.len() > MAX_FOLDERS {
            return String::new();
        }
        let parent = self.folder(parents);
        let folder = self.unique(&parent, name);
        self.folders.insert(path.to_vec(), folder.clone());
        folder
    }

    /// Leaves room for the partial file, which must not have the name of another file.
    fn unique(&mut self, folder: &str, name: &str) -> String {
        let name = files::sanitize(name).unwrap_or_else(|| "_".into());
        let base = join(folder, &name).to_lowercase();
        let mut number = self.numbers.get(&base).copied().unwrap_or(0);
        loop {
            let path = join(folder, &files::numbered(&name, number));
            let (key, part) = (path.to_lowercase(), files::part_name(&path).to_lowercase());
            number += 1;
            if !self.used.contains(&key) && !self.used.contains(&part) {
                self.used.extend([key, part]);
                self.numbers.insert(base, number);
                return path;
            }
        }
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(paths: &[&[&str]]) -> Vec<String> {
        let mut layout = Layout::default();
        paths
            .iter()
            .map(|path| {
                let path: Vec<String> = path.iter().map(|part| part.to_string()).collect();
                let (name, folders) = path.split_last().unwrap();
                let folder = layout.folder(folders);
                layout.unique(&folder, name)
            })
            .collect()
    }

    #[test]
    fn nothing_leaves_the_folder() {
        assert_eq!(
            layout(&[
                &["..", "..", "etc", "passwd"],
                &["/etc/passwd"],
                &["C:\\Windows\\evil.exe"],
                &["a/../../b"],
                &["."],
                &[""],
                &[".bashrc"],
                &["nul", "con.txt"],
            ]),
            ["_/_/etc/passwd", "passwd", "evil.exe", "b", "_ (1)", "_ (2)", "_bashrc", "_nul/_con.txt"]
        );
    }

    #[test]
    fn names_are_unique_on_every_drive() {
        assert_eq!(
            layout(&[&["a"], &["A"], &["a", "b"], &["a.part"], &["x", "y"], &["X", "y"], &["x"]]),
            ["a", "A (1)", "a (2)/b", "a (3).part", "x/y", "X (1)/y", "x (2)"]
        );
    }

    #[test]
    fn endless_paths_are_cut() {
        let deep = vec!["f"; 5000];
        assert_eq!(layout(&[&deep]), ["f"]);
        let started = std::time::Instant::now();
        let same: Vec<&[&str]> = vec![&["a"]; 100_000];
        assert_eq!(layout(&same).last().unwrap(), "a (99999)");
        assert!(started.elapsed().as_secs() < 10);
    }
}
