//! The files of a torrent as folders, with sums and check marks for whole folders.

use std::collections::HashMap;

use gtk::glib;
use ldm_ipc::types::TorrentFile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Nothing,
    Some,
    Everything,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    pub children: Vec<usize>,
    parent: Option<usize>,
    /// Index in the torrent; `None` for folders.
    file: Option<u32>,
    selected: bool,
    /// Sums for folders.
    pub size: u64,
    selected_size: u64,
    downloaded: u64,
    files: usize,
    selected_files: usize,
}

impl Node {
    pub fn is_folder(&self) -> bool {
        self.file.is_none()
    }

    pub fn choice(&self) -> Choice {
        match self.selected_files {
            0 => Choice::Nothing,
            count if count == self.files => Choice::Everything,
            _ => Choice::Some,
        }
    }

    /// Of what was chosen, or of the file itself.
    pub fn fraction(&self) -> f64 {
        let size = if self.selected_size > 0 { self.selected_size } else { self.size };
        if size == 0 { 1.0 } else { (self.downloaded as f64 / size as f64).min(1.0) }
    }
}

/// Folders come before what is in them, so sums can be made in one pass from the end.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    roots: Vec<usize>,
    by_file: HashMap<u32, usize>,
}

impl Tree {
    pub fn new(files: &[TorrentFile]) -> Self {
        let mut tree = Self::default();
        let mut folders: HashMap<String, usize> = HashMap::new();
        for file in files {
            let mut parent = None;
            let mut path = String::new();
            let mut parts = file.path.split('/').filter(|part| !part.is_empty()).peekable();
            while let Some(part) = parts.next() {
                path.push('/');
                path.push_str(part);
                if parts.peek().is_none() {
                    let node = tree.add(part, parent);
                    tree.nodes[node].file = Some(file.index);
                    tree.nodes[node].files = 1;
                    tree.by_file.insert(file.index, node);
                } else {
                    parent = Some(match folders.get(&path) {
                        Some(&folder) => folder,
                        None => {
                            let folder = tree.add(part, parent);
                            folders.insert(path.clone(), folder);
                            folder
                        }
                    });
                }
            }
        }
        tree.sort();
        tree.update(files);
        for file in files {
            if let Some(&node) = tree.by_file.get(&file.index) {
                tree.nodes[node].selected = file.selected;
            }
        }
        tree.sum();
        tree
    }

    fn add(&mut self, name: &str, parent: Option<usize>) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node {
            name: name.to_owned(),
            children: Vec::new(),
            parent,
            file: None,
            selected: false,
            size: 0,
            selected_size: 0,
            downloaded: 0,
            files: 0,
            selected_files: 0,
        });
        match parent {
            Some(parent) => self.nodes[parent].children.push(index),
            None => self.roots.push(index),
        }
        index
    }

    /// Folders first, then as in a file manager: "Part 2" before "Part 10".
    fn sort(&mut self) {
        let keys: Vec<_> = self
            .nodes
            .iter()
            .map(|node| (!node.is_folder(), glib::FilenameCollationKey::from(node.name.as_str())))
            .collect();
        self.roots.sort_by(|a, b| keys[*a].cmp(&keys[*b]));
        for node in &mut self.nodes {
            node.children.sort_by(|a, b| keys[*a].cmp(&keys[*b]));
        }
    }

    fn sum(&mut self) {
        for node in self.nodes.iter_mut().filter(|node| node.is_folder()) {
            (node.size, node.selected_size, node.downloaded) = (0, 0, 0);
            (node.files, node.selected_files) = (0, 0);
        }
        for index in (0..self.nodes.len()).rev() {
            let node = &mut self.nodes[index];
            if !node.is_folder() {
                node.selected_files = usize::from(node.selected);
                node.selected_size = if node.selected { node.size } else { 0 };
            }
            let Some(parent) = node.parent else { continue };
            let is_counted = node.is_folder() || node.selected;
            let (size, selected_size, files, selected) =
                (node.size, node.selected_size, node.files, node.selected_files);
            let downloaded = if is_counted { node.downloaded } else { 0 };
            let folder = &mut self.nodes[parent];
            folder.size += size;
            folder.selected_size += selected_size;
            folder.downloaded += downloaded;
            folder.files += files;
            folder.selected_files += selected;
        }
    }

    /// Takes over new progress. Returns false if these are not the same files. Check marks stay as they
    /// are, because the user may be ahead of the engine.
    pub fn update(&mut self, files: &[TorrentFile]) -> bool {
        if files.len() != self.by_file.len() {
            return false;
        }
        for file in files {
            let Some(&node) = self.by_file.get(&file.index) else { return false };
            self.nodes[node].size = file.size;
            self.nodes[node].downloaded = file.downloaded;
        }
        self.sum();
        true
    }

    pub fn choose(&mut self, node: usize, selected: bool) {
        let mut left = vec![node];
        while let Some(node) = left.pop() {
            self.nodes[node].selected = selected;
            left.extend(&self.nodes[node].children);
        }
        self.sum();
    }

    pub fn node(&self, index: usize) -> &Node {
        &self.nodes[index]
    }

    pub fn roots(&self) -> &[usize] {
        &self.roots
    }

    /// Indexes in the torrent, in order.
    pub fn chosen(&self) -> Vec<u32> {
        let mut files: Vec<u32> =
            self.nodes.iter().filter(|node| node.selected).filter_map(|node| node.file).collect();
        files.sort_unstable();
        files
    }

    pub fn chosen_size(&self) -> u64 {
        self.roots.iter().map(|&root| self.nodes[root].selected_size).sum()
    }

    pub fn files(&self) -> usize {
        self.by_file.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(index: u32, path: &str, size: u64) -> TorrentFile {
        TorrentFile { index, path: path.into(), size, downloaded: size / 2, selected: true }
    }

    fn show() -> Vec<TorrentFile> {
        vec![
            file(0, "readme.txt", 10),
            file(1, "Season 1/Part 10.mkv", 100),
            file(2, "Season 1/Part 2.mkv", 200),
            file(3, "Season 1/Subtitles/en.srt", 4),
            file(4, "Extras/clip.mkv", 50),
        ]
    }

    fn names(tree: &Tree, nodes: &[usize]) -> Vec<String> {
        nodes.iter().map(|&node| tree.node(node).name.clone()).collect()
    }

    fn find(tree: &Tree, name: &str) -> usize {
        (0..tree.nodes.len()).find(|&node| tree.node(node).name == name).unwrap()
    }

    #[test]
    fn folders_come_first_and_numbers_count() {
        let tree = Tree::new(&show());
        assert_eq!(names(&tree, tree.roots()), ["Extras", "Season 1", "readme.txt"]);
        let season = tree.node(find(&tree, "Season 1"));
        assert_eq!(names(&tree, &season.children), ["Subtitles", "Part 2.mkv", "Part 10.mkv"]);
    }

    #[test]
    fn folders_have_the_sums_of_their_files() {
        let tree = Tree::new(&show());
        let season = tree.node(find(&tree, "Season 1"));
        assert_eq!((season.size, season.downloaded, season.files), (304, 152, 3));
        assert_eq!((season.fraction(), season.choice()), (0.5, Choice::Everything));
        assert_eq!((tree.files(), tree.chosen_size()), (5, 364));
    }

    #[test]
    fn a_folder_chooses_everything_in_it() {
        let mut tree = Tree::new(&show());
        let (season, part) = (find(&tree, "Season 1"), find(&tree, "Part 2.mkv"));
        tree.choose(season, false);
        assert_eq!(tree.chosen(), [0, 4]);
        assert_eq!(tree.node(season).choice(), Choice::Nothing);
        tree.choose(part, true);
        assert_eq!(tree.node(season).choice(), Choice::Some);
        assert_eq!((tree.chosen(), tree.chosen_size()), (vec![0, 2, 4], 260));
        // Progress only counts what is wanted.
        assert_eq!(tree.node(season).fraction(), 0.5);
    }

    #[test]
    fn new_progress_keeps_the_check_marks() {
        let mut tree = Tree::new(&show());
        let clip = find(&tree, "clip.mkv");
        tree.choose(clip, false);
        let mut files = show();
        files[4].downloaded = 50;
        files[2].downloaded = 200;
        assert!(tree.update(&files));
        assert_eq!(tree.chosen(), [0, 1, 2, 3]);
        assert_eq!(tree.node(clip).fraction(), 1.0);
        assert!(!tree.update(&files[1..]));
        files[0].index = 9;
        assert!(!tree.update(&files));
    }

    #[test]
    fn odd_torrents_do_not_break_it() {
        assert_eq!(Tree::new(&[]).chosen_size(), 0);
        let same_name = [file(0, "a/a", 1), file(1, "a", 2), file(2, "//b//c", 0)];
        let tree = Tree::new(&same_name);
        assert_eq!(names(&tree, tree.roots()), ["a", "b", "a"]);
        assert_eq!(tree.chosen(), [0, 1, 2]);
        assert_eq!(tree.node(find(&tree, "c")).fraction(), 1.0);
        let huge = [TorrentFile { size: u64::MAX / 4, ..file(0, "x/y", 0) }];
        assert_eq!(Tree::new(&huge).node(0).fraction(), 0.0);
    }
}
