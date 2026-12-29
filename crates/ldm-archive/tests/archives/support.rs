use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use ldm_archive::{Content, Error, Host, Limits, unpack};
use tempfile::TempDir;

pub const LIMITS: Limits = Limits { bytes: 10_000_000, entries: 1000, memory: 64 * 1024 * 1024 };

pub struct Careless {
    pub stops_at: u64,
    pub position: Cell<u64>,
    pub finished: Cell<u64>,
}

impl Default for Careless {
    fn default() -> Self {
        Self { stops_at: u64::MAX, position: Cell::new(0), finished: Cell::new(0) }
    }
}

impl Host for Careless {
    fn clean(&self, name: &str) -> String {
        name.to_owned()
    }

    fn finished(&self, _: &File, path: &Path) -> io::Result<()> {
        assert!(path.is_file());
        self.finished.set(self.finished.get() + 1);
        Ok(())
    }

    fn goes_on(&self, position: u64) -> bool {
        self.position.set(position);
        position < self.stops_at
    }
}

/// A folder with an archive, one to unpack into, and one next to it that has to stay as it is.
pub struct Place {
    pub root: TempDir,
    pub limits: Limits,
    pub host: Careless,
}

impl Place {
    pub fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("out")).unwrap();
        fs::write(root.path().join("precious"), "mine").unwrap();
        Self { root, limits: LIMITS, host: Careless::default() }
    }

    pub fn out(&self) -> PathBuf {
        self.root.path().join("out")
    }

    pub fn unpack_file(&self, archive: &Path) -> Result<Content, Error> {
        let result = unpack(archive, &self.out(), self.limits, &self.host);
        self.assert_nothing_beside();
        result
    }

    pub fn unpack(&self, name: &str, archive: &[u8]) -> Result<Content, Error> {
        let path = self.root.path().join(name);
        fs::write(&path, archive).unwrap();
        let result = self.unpack_file(&path);
        fs::remove_file(path).unwrap();
        result
    }

    #[track_caller]
    fn assert_nothing_beside(&self) {
        assert_eq!(fs::read_to_string(self.root.path().join("precious")).unwrap(), "mine");
        assert!(fs::read_dir(self.root.path()).unwrap().count() <= 3, "something is outside of the folder");
    }
}

/// What is in a folder: content of files, targets of links after "-> ", "/" for folders without anything.
pub fn tree(root: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    collect(root, "", &mut found);
    found
}

fn collect(folder: &Path, prefix: &str, found: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type().unwrap();
        if kind.is_symlink() {
            found.insert(name, format!("-> {}", fs::read_link(entry.path()).unwrap().display()));
        } else if kind.is_dir() {
            if fs::read_dir(entry.path()).unwrap().next().is_none() {
                found.insert(format!("{name}/"), String::new());
            }
            collect(&entry.path(), &format!("{name}/"), found);
        } else {
            let content = fs::read(entry.path()).unwrap();
            found.insert(name, String::from_utf8_lossy(&content).into_owned());
        }
    }
}

pub fn listed(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries.iter().map(|(name, content)| ((*name).to_owned(), (*content).to_owned())).collect()
}
