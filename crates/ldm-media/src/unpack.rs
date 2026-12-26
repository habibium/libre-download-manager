//! Archives of programs. Their checksum is right, and still nothing in them may leave its folder.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use ldm_engine::files;
use zip::ZipArchive;

const MAX_FILES: usize = 5000;
const MAX_SIZE: u64 = 1024 * 1024 * 1024;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// Into `folder`, which must not exist. Safely on disk afterwards. Blocks.
pub fn unzip(archive: &Path, folder: &Path) -> io::Result<()> {
    let mut archive = ZipArchive::new(File::open(archive)?).map_err(io::Error::other)?;
    if archive.len() > MAX_FILES {
        return Err(invalid("the archive holds too many files"));
    }
    fs::create_dir(folder)?;
    let mut left = MAX_SIZE;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(io::Error::other)?;
        let path = entry.enclosed_name().ok_or_else(|| invalid("the archive holds an unsafe name"))?;
        let path = folder.join(path);
        if entry.is_symlink() {
            return Err(invalid("the archive holds a link"));
        }
        if entry.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            let may_run = entry.unix_mode().is_some_and(|mode| mode & 0o100 != 0);
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, if may_run { 0o700 } else { 0o600 });
        }
        let mut file = options.open(&path)?;
        let copied = io::copy(&mut io::Read::take(&mut entry, left + 1), &mut file)?;
        left = left.checked_sub(copied).ok_or_else(|| invalid("the archive is too large"))?;
        files::sync_data(&file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn archive(root: &Path, names: &[&str]) -> std::path::PathBuf {
        let path = root.join("a.zip");
        let mut writer = ZipWriter::new(File::create(&path).unwrap());
        for name in names {
            let options = SimpleFileOptions::default().unix_permissions(0o755);
            writer.start_file(*name, options).unwrap();
            writer.write_all(name.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    #[test]
    fn everything_at_its_place() {
        let root = tempfile::tempdir().unwrap();
        let archive = archive(root.path(), &["program", "_internal/lib/a.so"]);
        let folder = root.path().join("new");
        unzip(&archive, &folder).unwrap();
        assert_eq!(fs::read(folder.join("_internal/lib/a.so")).unwrap(), b"_internal/lib/a.so");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(folder.join("program")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        assert!(unzip(&archive, &folder).is_err(), "it exists already");
    }

    #[test]
    fn nothing_outside() {
        for name in ["../evil", "a/../../evil", "/tmp/ldm-evil"] {
            let root = tempfile::tempdir().unwrap();
            let archive = archive(root.path(), &[name]);
            let folder = root.path().join("new");
            let _ = unzip(&archive, &folder);
            assert!(!root.path().join("evil").exists() && !Path::new("/tmp/ldm-evil").exists(), "{name}");
        }
    }

    #[test]
    fn no_links() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("a.zip");
        let mut writer = ZipWriter::new(File::create(&path).unwrap());
        writer.add_symlink("link", "/etc", SimpleFileOptions::default()).unwrap();
        writer.start_file("link/evil", SimpleFileOptions::default()).unwrap();
        writer.finish().unwrap();
        assert!(unzip(&path, &root.path().join("new")).is_err());
    }
}
