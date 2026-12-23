//! Tells the browsers where to find this program: the counterpart of
//! `scripts/register-browsers.sh`.
//!
//! All of them, whether installed or not. The entries do no harm without the browser, a
//! browser that is installed later finds them, and Brave and Vivaldi also read Chrome's.

use std::io;
use std::path::{Path, PathBuf};

use ldm_windows::registry;
use serde_json::{Value, json};

const NAME: &str = "io.github.habibium.libre_download_manager";
/// Follows from "key" in the extension's manifest.json.
const CHROMIUM_EXTENSION: &str = "ipjajhlephhomffpfadnlfekakjcjiab";
const FIREFOX_EXTENSION: &str = "libre-download-manager@habibium.github.io";

const BROWSERS: [(&str, &str, Kind); 6] = [
    ("Chromium", r"Chromium", Kind::Chromium),
    ("Google Chrome", r"Google\Chrome", Kind::Chromium),
    ("Brave", r"BraveSoftware\Brave-Browser", Kind::Chromium),
    ("Vivaldi", r"Vivaldi", Kind::Chromium),
    ("Microsoft Edge", r"Microsoft\Edge", Kind::Chromium),
    ("Firefox", r"Mozilla", Kind::Firefox),
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Chromium,
    Firefox,
}

impl Kind {
    const ALL: [Self; 2] = [Self::Chromium, Self::Firefox];

    /// Next to the program, whose installer removes it with everything else.
    fn manifest_path(self, program: &Path) -> PathBuf {
        program.with_extension(match self {
            Self::Chromium => "chromium.json",
            Self::Firefox => "firefox.json",
        })
    }

    fn manifest(self, program: &Path) -> Value {
        let mut manifest = json!({
            "name": NAME,
            "description": "Hands downloads to Libre Download Manager",
            "path": program,
            "type": "stdio",
        });
        match self {
            Self::Chromium => {
                manifest["allowed_origins"] = json!([format!("chrome-extension://{CHROMIUM_EXTENSION}/")]);
            }
            Self::Firefox => manifest["allowed_extensions"] = json!([FIREFOX_EXTENSION]),
        }
        manifest
    }
}

pub fn register(program: &Path) -> io::Result<()> {
    register_below("Software", program)
}

pub fn unregister(program: &Path) -> io::Result<()> {
    unregister_below("Software", program)
}

fn register_below(root: &str, program: &Path) -> io::Result<()> {
    for kind in Kind::ALL {
        let manifest = serde_json::to_vec_pretty(&kind.manifest(program))?;
        std::fs::write(kind.manifest_path(program), manifest)?;
    }
    for (browser, vendor, kind) in BROWSERS {
        let manifest = kind.manifest_path(program);
        registry::write(&key(root, vendor), "", &manifest.to_string_lossy())?;
        println!("Registered with {browser}");
    }
    Ok(())
}

fn unregister_below(root: &str, program: &Path) -> io::Result<()> {
    for (browser, vendor, kind) in BROWSERS {
        let key = key(root, vendor);
        let own = kind.manifest_path(program).to_string_lossy().to_lowercase();
        // Another copy of this program may have registered itself since.
        if registry::read(&key, "").is_none_or(|manifest| manifest.to_lowercase() != own) {
            continue;
        }
        registry::delete(&key)?;
        // What registering has created for a browser that was never used.
        let mut parent = key.as_str();
        while let Some((above, _)) = parent.rsplit_once('\\').filter(|(above, _)| *above != root) {
            if !registry::is_empty(above) || registry::delete(above).is_err() {
                break;
            }
            parent = above;
        }
        println!("Unregistered from {browser}");
    }
    for kind in Kind::ALL {
        match std::fs::remove_file(kind.manifest_path(program)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

fn key(root: &str, vendor: &str) -> String {
    format!(r"{root}\{vendor}\NativeMessagingHosts\{NAME}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unregistering_leaves_the_entries_of_others() {
        let root = format!(r"Software\ldm-native-host-test-{}", std::process::id());
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("ldm-native-host.exe");
        let edge = key(&root, r"Microsoft\Edge");
        let other = format!(r"{root}\Google\Chrome\NativeMessagingHosts\com.example.other");
        registry::write(&other, "", r"C:\other.json").unwrap();

        register_below(&root, &program).unwrap();
        for (browser, vendor, kind) in BROWSERS {
            let manifest = registry::read(&key(&root, vendor), "").unwrap();
            assert_eq!(Path::new(&manifest), kind.manifest_path(&program), "{browser}");
            let manifest: Value = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
            assert_eq!((&manifest["name"], &manifest["path"]), (&json!(NAME), &json!(program)));
        }
        registry::write(&edge, "", r"C:\elsewhere\ldm-native-host.chromium.json").unwrap();
        unregister_below(&root, &program).unwrap();

        assert_eq!(registry::read(&other, "").as_deref(), Some(r"C:\other.json"));
        assert!(registry::read(&edge, "").is_some());
        for vendor in ["Chromium", "BraveSoftware", "Vivaldi", "Mozilla"] {
            assert_eq!(registry::read(&key(&root, vendor), ""), None);
            assert!(!registry::is_empty(&format!(r"{root}\{vendor}")), "{vendor} is left behind");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        for key in [edge.as_str(), other.as_str()] {
            let mut key = key;
            while key.len() >= root.len() {
                let _ = registry::delete(key);
                key = key.rsplit_once('\\').unwrap().0;
            }
        }
        assert!(!registry::is_empty(&root));
    }
}
