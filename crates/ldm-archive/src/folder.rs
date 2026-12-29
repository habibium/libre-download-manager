//! Where the content goes. All that an archive says about places passes through here.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::{Content, Error, Host, Limits, decoding};

const BUFFER: usize = 128 * 1024;
const MAX_DEPTH: usize = 64;
/// Systems have a limit of 4096 for the whole path.
const MAX_PATH: usize = 3000;
/// Of a single name. Leaves room for a number.
const MAX_NAME: usize = 200;
const MAX_TARGET: usize = 4096;

#[derive(Debug, Clone, Copy, Default)]
pub struct Traits {
    pub is_executable: bool,
    /// Unix seconds.
    pub modified: Option<i64>,
}

pub struct Folder<'a> {
    root: PathBuf,
    limits: Limits,
    pub host: &'a dyn Host,
    pub is_stopped: &'a Cell<bool>,
    bytes: u64,
    entries: u64,
    left_out: u64,
    /// Made at the very end, so that nothing can be written through one of them.
    links: HashMap<PathBuf, PathBuf>,
    /// The next number for a name that is there several times, whatever its case.
    numbers: HashMap<String, u32>,
    buffer: Vec<u8>,
}

impl<'a> Folder<'a> {
    pub fn new(root: &Path, limits: Limits, host: &'a dyn Host, is_stopped: &'a Cell<bool>) -> Self {
        Self {
            root: root.to_owned(),
            limits,
            host,
            is_stopped,
            bytes: 0,
            entries: 0,
            left_out: 0,
            links: HashMap::new(),
            numbers: HashMap::new(),
            buffer: vec![0; BUFFER],
        }
    }

    pub fn memory(&self) -> usize {
        self.limits.memory
    }

    /// Before anything is written, if the archive tells what it holds.
    pub fn expect(&self, entries: u64, bytes: u64) -> Result<(), Error> {
        if entries > self.limits.entries {
            Err(Error::TooMany)
        } else if bytes > self.limits.bytes {
            Err(Error::TooLarge)
        } else {
            Ok(())
        }
    }

    /// Bytes that came out of the archive, wherever they go.
    pub fn count(&mut self, bytes: u64) -> Result<(), Error> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > self.limits.bytes { Err(Error::TooLarge) } else { Ok(()) }
    }

    pub fn count_entry(&mut self) -> Result<(), Error> {
        self.entries += 1;
        if self.entries > self.limits.entries { Err(Error::TooMany) } else { Ok(()) }
    }

    pub fn leave_out(&mut self) {
        self.left_out += 1;
    }

    /// The place for a name with slashes. Empty for the folder itself.
    fn place(&self, name: &str) -> Result<PathBuf, Error> {
        let mut place = PathBuf::new();
        let mut depth = 0;
        for part in name.split('/').filter(|part| !matches!(*part, "" | ".")) {
            if part == ".." {
                return Err(Error::Unsafe);
            }
            depth += 1;
            place.push(self.clean(part));
            if depth > MAX_DEPTH || place.as_os_str().len() > MAX_PATH {
                return Err(Error::Unsafe);
            }
        }
        Ok(place)
    }

    fn clean(&self, part: &str) -> String {
        let part = shortened(&part.replace('\0', "_"));
        let name = self.host.clean(&part);
        let mut components = Path::new(&name).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(only)), None) if only == name.as_str() => name,
            _ => "_".to_owned(),
        }
    }

    pub fn add_folder(&mut self, name: &str) -> Result<(), Error> {
        self.count_entry()?;
        let place = self.place(name)?;
        self.make_folder(&place)
    }

    fn make_folder(&self, place: &Path) -> Result<(), Error> {
        fs::create_dir_all(self.root.join(place)).map_err(|error| match error.kind() {
            // A file has the name of a folder.
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory => Error::Damaged,
            _ => Error::Io(error),
        })
    }

    /// `size` is what the archive promises.
    pub fn add_file(
        &mut self,
        name: &str,
        traits: Traits,
        size: Option<u64>,
        content: &mut dyn Read,
    ) -> Result<(), Error> {
        self.count_entry()?;
        if let Some(size) = size {
            self.expect(0, self.bytes.saturating_add(size))?;
        }
        let place = self.place(name)?;
        let (mut file, path) = self.create(&place, traits.is_executable)?;
        let mut written = 0;
        loop {
            let read = match content.read(&mut self.buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(decoding(error)),
            };
            written += read as u64;
            self.count(read as u64)?;
            file.write_all(&self.buffer[..read]).map_err(Error::Io)?;
        }
        if size.is_some_and(|size| size != written) {
            return Err(Error::Damaged);
        }
        self.finish_file(&file, &path, traits)
    }

    fn finish_file(&self, file: &File, path: &Path, traits: Traits) -> Result<(), Error> {
        let modified = traits.modified.and_then(|time| u64::try_from(time).ok());
        if let Some(time) = modified.and_then(|time| UNIX_EPOCH.checked_add(Duration::from_secs(time))) {
            // Not every drive knows every time.
            let _ = file.set_modified(time);
        }
        self.host.finished(file, path).map_err(Error::Io)
    }

    fn create(&mut self, place: &Path, is_executable: bool) -> Result<(File, PathBuf), Error> {
        let (Some(parent), Some(name)) = (place.parent(), place.file_name()) else {
            return Err(Error::Damaged);
        };
        self.make_folder(parent)?;
        let name = name.to_string_lossy();
        let mut number = 0;
        loop {
            let path = self.root.join(parent).join(numbered(&name, number));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, if is_executable { 0o777 } else { 0o666 });
            #[cfg(not(unix))]
            let _ = is_executable;
            match options.open(&path) {
                Ok(file) => return Ok((file, path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let next = self.numbers.entry(place.to_string_lossy().to_lowercase()).or_insert(1);
                    number = *next;
                    *next = next.checked_add(1).ok_or(Error::TooMany)?;
                }
                Err(error) => return Err(Error::Io(error)),
            }
        }
    }

    pub fn add_link(&mut self, name: &str, target: &str) -> Result<(), Error> {
        self.count_entry()?;
        let place = self.place(name)?;
        if place.as_os_str().is_empty() || target.is_empty() || target.len() > MAX_TARGET {
            self.leave_out();
            return Ok(());
        }
        if let Some(parent) = place.parent() {
            self.make_folder(parent)?;
        }
        self.links.insert(place, target.into());
        Ok(())
    }

    /// Another name for a file that was unpacked before.
    pub fn add_hard_link(&mut self, name: &str, target: &str) -> Result<(), Error> {
        self.count_entry()?;
        let (place, target) = (self.place(name)?, self.place(target)?);
        if let Some(destination) = self.links.get(&target).cloned() {
            // It only leads to the same place from the same folder.
            match place.parent() == target.parent() {
                true => drop(self.links.insert(place, destination)),
                false => self.leave_out(),
            }
            return Ok(());
        }
        let source = self.root.join(&target);
        let Ok(found) = source.symlink_metadata() else {
            self.leave_out();
            return Ok(());
        };
        let Some(parent) = place.parent().filter(|_| found.is_file()) else {
            self.leave_out();
            return Ok(());
        };
        self.make_folder(parent)?;
        match fs::hard_link(&source, self.root.join(&place)) {
            Ok(()) => Ok(()),
            // The same name for two files, which only happens in archives that were added to.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                self.leave_out();
                Ok(())
            }
            // Not every drive can do this.
            Err(_) => {
                self.count(found.len())?;
                let mut original = File::open(&source).map_err(Error::Io)?;
                let (mut copy, path) = self.create(&place, false)?;
                io::copy(&mut original, &mut copy).map_err(Error::Io)?;
                self.finish_file(&copy, &path, Traits::default())
            }
        }
    }

    /// Makes the links, and looks whether there is but one folder at the top.
    pub fn finish(mut self) -> Result<Content, Error> {
        let only = self.only_folder();
        let root = only.as_ref().map_or(self.root.clone(), |only| self.root.join(only));
        for (place, target) in std::mem::take(&mut self.links) {
            let place = only.as_ref().and_then(|only| place.strip_prefix(only).ok()).unwrap_or(&place);
            let depth = place.iter().count().saturating_sub(1);
            if !stays_inside(&target, depth) || make_link(&target, &root.join(place)).is_err() {
                self.left_out += 1;
            }
        }
        Ok(Content { root, bytes: self.bytes, left_out: self.left_out })
    }

    fn only_folder(&self) -> Option<OsString> {
        let mut entries = fs::read_dir(&self.root).ok()?;
        let first = entries.next()?.ok()?;
        let name = first.file_name();
        let is_in_there = |place: &PathBuf| place.iter().count() > 1 && place.iter().next() == Some(&name);
        let is_only = first.file_type().is_ok_and(|kind| kind.is_dir())
            && entries.next().is_none()
            && self.links.keys().all(is_in_there);
        is_only.then_some(name)
    }
}

/// `depth` is the number of folders above the link. A step up is only allowed at the beginning: after
/// another link, it would lead up from wherever that one leads to.
fn stays_inside(target: &Path, depth: usize) -> bool {
    let mut parts = target.components().filter(|part| *part != Component::CurDir).peekable();
    let mut up = 0;
    while parts.next_if_eq(&Component::ParentDir).is_some() {
        up += 1;
    }
    up <= depth && parts.all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(unix)]
fn make_link(target: &Path, path: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

/// Only administrators may make them.
#[cfg(not(unix))]
fn make_link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Splits "a.txt" into "a" and ".txt".
fn split_extension(name: &str) -> (&str, &str) {
    let dot = name.rfind('.').filter(|&dot| dot > 0 && name.len() - dot <= 16);
    name.split_at(dot.unwrap_or(name.len()))
}

fn numbered(name: &str, number: u32) -> String {
    if number == 0 {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    format!("{stem} ({number}){extension}")
}

fn shortened(name: &str) -> String {
    if name.len() <= MAX_NAME {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    let mut end = MAX_NAME - extension.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{extension}", &stem[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_that_stay() {
        for (target, depth, stays) in [
            ("a", 0, true),
            ("./a/b", 0, true),
            ("../a", 1, true),
            ("../../a", 2, true),
            ("..", 1, true),
            ("../a", 0, false),
            ("../../a", 1, false),
            ("a/../b", 1, false),
            ("./../a", 0, false),
            ("/etc/passwd", 5, false),
        ] {
            assert_eq!(stays_inside(Path::new(target), depth), stays, "{target} at {depth}");
        }
    }

    #[test]
    fn names() {
        assert_eq!(numbered("a.txt", 2), "a (2).txt");
        assert_eq!(numbered(".gitignore", 1), ".gitignore (1)");
        let long = shortened(&format!("{}.txt", "ü".repeat(200)));
        assert!(long.len() <= MAX_NAME && long.ends_with("ü.txt"));
    }
}
