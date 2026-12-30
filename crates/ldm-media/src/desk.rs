//! What yt-dlp gets to read: a private folder for one run, with the address and the cookies. Neither is
//! an argument, because every user of a computer may see those of all processes.

use std::fs::{self, DirBuilder};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ldm_engine::files::write_private;
use ldm_engine::types::Cookie;
use tokio::task::spawn_blocking;
use url::Url;

const PREFIX: &str = "run-";
/// yt-dlp keeps scripts of players there, which saves it a lot of work for the next video.
const CACHE: &str = "cache";
const MAX_CACHE: u64 = 64 * 1024 * 1024;
/// To delete a folder that is still in use.
const ATTEMPTS: u32 = 100;
const PAUSE: Duration = Duration::from_millis(100);

/// Gone when this is dropped, or at the latest with the next start.
pub struct Desk {
    folder: PathBuf,
    has_cookies: bool,
}

impl Desk {
    pub async fn new(state: &Path, url: &str, cookies: Option<&[Cookie]>) -> io::Result<Self> {
        let folder = state.join("media").join(format!("{PREFIX}{}", nonce()));
        let host = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
        let cookies = cookies.map(|cookies| cookie_file(cookies, &host));
        let (address, has_cookies) = (format!("{url}\n"), cookies.is_some());
        // Deletes the folder as well if something goes wrong halfway.
        let desk = Self { folder: folder.clone(), has_cookies };
        let work = move || {
            private_folder(&folder)?;
            write_private(&folder.join("address"), address.as_bytes())?;
            cookies.map_or(Ok(()), |cookies| write_private(&folder.join("cookies"), cookies.as_bytes()))
        };
        spawn_blocking(work).await.map_err(io::Error::other)??;
        Ok(desk)
    }

    pub fn address(&self) -> PathBuf {
        self.folder.join("address")
    }

    /// For the temporary files of the programs, which would stay after a kill.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// yt-dlp writes to it as well.
    pub fn cookies(&self) -> Option<PathBuf> {
        self.has_cookies.then(|| self.folder.join("cookies"))
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // On Windows, a program that was just killed still holds its folder for a moment.
        if fs::remove_dir_all(&self.folder).is_err() && cfg!(windows) {
            let folder = std::mem::take(&mut self.folder);
            thread::spawn(move || {
                for _ in 0..ATTEMPTS {
                    thread::sleep(PAUSE);
                    if fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
                        break;
                    }
                }
            });
        }
    }
}

pub fn cache(state: &Path) -> PathBuf {
    state.join("media").join(CACHE)
}

/// After a crash. Blocks.
pub fn clean(state: &Path) {
    for entry in fs::read_dir(state.join("media")).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(PREFIX) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let cache = cache(state);
    if size_of(&cache) > MAX_CACHE {
        let _ = fs::remove_dir_all(cache);
    }
}

fn size_of(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, metadata)| if metadata.is_dir() { size_of(&path) } else { metadata.len() })
        .sum()
}

fn private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Nobody who writes a title can guess it.
pub fn nonce() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
    format!("{:016x}", hasher.finish())
}

/// In the format of Netscape, a line for each and tabs between the fields.
fn cookie_file(cookies: &[Cookie], host: &str) -> String {
    let mut file = "# Netscape HTTP Cookie File\n".to_owned();
    let is_plain = |text: &str| !text.contains(|c: char| c.is_control());
    for cookie in cookies {
        let domain = if cookie.domain.is_empty() { host } else { &cookie.domain };
        let path = if cookie.path.starts_with('/') { &cookie.path } else { "/" };
        let is_valid = [domain, path, &cookie.name, &cookie.value].into_iter().all(is_plain);
        if !is_valid || domain.is_empty() || domain.starts_with('#') || cookie.name.is_empty() {
            continue;
        }
        let flag = |value: bool| if value { "TRUE" } else { "FALSE" };
        let fields = [
            domain,
            flag(domain.starts_with('.')),
            path,
            flag(cookie.secure),
            &cookie.expires.unwrap_or(0).to_string(),
            &cookie.name,
            &cookie.value,
        ];
        file.push_str(&fields.join("\t"));
        file.push('\n');
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(domain: &str, name: &str, value: &str) -> Cookie {
        Cookie { domain: domain.into(), name: name.into(), value: value.into(), ..Cookie::default() }
    }

    #[test]
    fn cookies_for_yt_dlp() {
        let file = cookie_file(
            &[
                Cookie {
                    path: "/a".into(),
                    secure: true,
                    expires: Some(5),
                    ..cookie(".example.com", "a", "1")
                },
                cookie("", "b", "2"),
                cookie("evil.example\tTRUE\t/\tFALSE\t0\tx\ty\n.bank.example", "c", "3"),
                cookie("example.com", "d", "4\n.bank.example\tTRUE\t/\tFALSE\t0\tx\ty"),
                cookie("#example.com", "e", "5"),
            ],
            "www.example.com",
        );
        assert_eq!(
            file,
            "# Netscape HTTP Cookie File\n\
             .example.com\tTRUE\t/a\tTRUE\t5\ta\t1\n\
             www.example.com\tFALSE\t/\tFALSE\t0\tb\t2\n"
        );
    }

    #[tokio::test]
    async fn nothing_stays() {
        let root = tempfile::tempdir().unwrap();
        let cookies = [cookie("example.com", "session", "secret")];
        let desk = Desk::new(root.path(), "https://example.com/watch?v=1", Some(&cookies)).await.unwrap();
        assert_eq!(fs::read_to_string(desk.address()).unwrap(), "https://example.com/watch?v=1\n");
        let path = desk.cookies().unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        drop(desk);
        assert!(!path.parent().unwrap().exists());

        let forgotten = Desk::new(root.path(), "https://example.com/", Some(&cookies)).await.unwrap();
        fs::create_dir(cache(root.path())).unwrap();
        clean(root.path());
        assert!(!forgotten.address().exists() && cache(root.path()).exists());
    }
}
