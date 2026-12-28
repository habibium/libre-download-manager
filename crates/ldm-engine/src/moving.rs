//! Copies files to another drive, where a new name alone does not bring them.

use std::fs::{self, File, FileTimes};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::disk;
use crate::store::ignore_missing;

const BUFFER: usize = 1024 * 1024;

/// `to` must not exist yet. With `stretches`, only those hold data, and the rest stays empty. `progress`
/// hears how many bytes were copied, and returns false to end it. Leaves nothing behind if it fails, and
/// nothing else is touched then.
pub(crate) fn copy_file(
    from: &Path,
    to: &Path,
    stretches: Option<&[(u64, u64)]>,
    progress: &dyn Fn(u64) -> bool,
) -> io::Result<File> {
    let mut source = File::open(from)?;
    let target = disk::create(to)?;
    match fill(&mut source, &target, stretches, progress) {
        Ok(()) => Ok(target),
        Err(error) => {
            drop(target);
            let _ = fs::remove_file(to);
            Err(error)
        }
    }
}

fn fill(
    source: &mut File,
    target: &File,
    stretches: Option<&[(u64, u64)]>,
    progress: &dyn Fn(u64) -> bool,
) -> io::Result<()> {
    let found = source.metadata()?;
    target.set_len(found.len())?;
    let whole = [(0, found.len())];
    let mut buffer = vec![0; BUFFER];
    for &(start, end) in stretches.unwrap_or(&whole) {
        let mut position = start;
        source.seek(SeekFrom::Start(start))?;
        while position < end.min(found.len()) {
            let wanted = BUFFER.min(usize::try_from(end - position).unwrap_or(BUFFER));
            let read = source.read(&mut buffer[..wanted])?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            // What is empty here stays a hole there.
            if buffer[..read].iter().any(|&byte| byte != 0) {
                disk::write_at(target, &buffer[..read], position)?;
            }
            position += read as u64;
            if !progress(read as u64) {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
    }
    // Not every drive can keep these, and the content is worth more.
    #[cfg(unix)]
    let _ = target.set_permissions(found.permissions());
    if let Ok(modified) = found.modified() {
        let _ = target.set_times(FileTimes::new().set_modified(modified));
    }
    disk::sync(target)
}

/// A folder with everything in it.
pub(crate) struct Tree {
    root: PathBuf,
    /// Relative, and each after the folder that holds it.
    folders: Vec<PathBuf>,
    files: Vec<(PathBuf, u64)>,
}

impl Tree {
    pub fn of(root: &Path) -> io::Result<Self> {
        let mut tree = Self { root: root.to_owned(), folders: vec![PathBuf::new()], files: Vec::new() };
        let mut index = 0;
        while let Some(folder) = tree.folders.get(index).cloned() {
            for entry in fs::read_dir(root.join(&folder))? {
                let entry = entry?;
                let (kind, path) = (entry.file_type()?, folder.join(entry.file_name()));
                if kind.is_dir() {
                    tree.folders.push(path);
                } else if kind.is_file() {
                    tree.files.push((path, entry.metadata()?.len()));
                } else {
                    let message = "there are links in this folder, which cannot be copied to another drive";
                    return Err(io::Error::other(message));
                }
            }
            index += 1;
        }
        Ok(tree)
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }

    /// `target` must not exist yet. Leaves nothing behind if it fails.
    pub fn copy_to(&self, target: &Path, progress: &dyn Fn(u64) -> bool) -> io::Result<()> {
        fs::create_dir(target)?;
        let folders = self.folders.iter().filter(|folder| !folder.as_os_str().is_empty());
        let copied = folders.map(|folder| target.join(folder)).try_for_each(fs::create_dir).and_then(|()| {
            self.files.iter().try_for_each(|(file, _)| {
                copy_file(&self.root.join(file), &target.join(file), None, progress).map(drop)
            })
        });
        copied.inspect_err(|_| {
            let _ = fs::remove_dir_all(target);
        })
    }

    /// Only what was copied. Whatever somebody has added since then stays, with its folders.
    pub fn remove(&self) -> io::Result<()> {
        self.files.iter().try_for_each(|(file, _)| ignore_missing(fs::remove_file(self.root.join(file))))?;
        for folder in self.folders.iter().rev() {
            let _ = fs::remove_dir(self.root.join(folder));
        }
        Ok(())
    }
}

/// An unfinished copy, of a file or a folder.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => ignore_missing(Err(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_keep_their_content_and_time() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("a"), folder.path().join("b"));
        let mut content = vec![0_u8; 3 * BUFFER + 5];
        content[2 * BUFFER + 7] = 9;
        content[3 * BUFFER + 4] = 1;
        fs::write(&from, &content).unwrap();
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        File::options().write(true).open(&from).unwrap().set_modified(time).unwrap();
        copy_file(&from, &to, None, &|_| true).unwrap();
        assert!(fs::read(&to).unwrap() == content);
        assert_eq!(fs::metadata(&to).unwrap().modified().unwrap(), time);

        let error = copy_file(&from, &to, None, &|_| true).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        let part = folder.path().join("part");
        copy_file(&from, &part, Some(&[(3 * BUFFER as u64, 3 * BUFFER as u64 + 5)]), &|_| true).unwrap();
        let copied = fs::read(&part).unwrap();
        assert_eq!((copied.len(), copied[2 * BUFFER + 7], copied[3 * BUFFER + 4]), (content.len(), 0, 1));
        let cancelled = copy_file(&from, &folder.path().join("c"), None, &|_| false).unwrap_err();
        assert_eq!(cancelled.kind(), io::ErrorKind::Interrupted);
        assert!(!folder.path().join("c").exists());
    }

    #[test]
    fn folders_go_as_a_whole() {
        let folder = tempfile::tempdir().unwrap();
        let (from, to) = (folder.path().join("a"), folder.path().join("b"));
        fs::create_dir_all(from.join("x/y")).unwrap();
        fs::create_dir(from.join("empty")).unwrap();
        fs::write(from.join("1"), "one").unwrap();
        fs::write(from.join("x/y/2"), "two").unwrap();
        let tree = Tree::of(&from).unwrap();
        assert_eq!(tree.size(), 6);
        tree.copy_to(&to, &|_| true).unwrap();
        assert_eq!(fs::read(to.join("x/y/2")).unwrap(), b"two");
        assert!(to.join("empty").is_dir());
        // Neither what somebody else has there is touched, nor is anything of ours left there.
        assert_eq!(tree.copy_to(&to, &|_| true).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(to.join("1").exists());
        let cancelled = folder.path().join("c");
        assert!(tree.copy_to(&cancelled, &|_| false).is_err() && !cancelled.exists());
        fs::write(from.join("x/new"), "mine").unwrap();
        tree.remove().unwrap();
        assert!(from.join("x/new").exists() && !from.join("1").exists() && !from.join("x/y").exists());
        remove(&to).unwrap();
        remove(&to).unwrap();
        assert!(!to.exists());
    }
}
