//! Settings from clients, before anything relies on them.

use std::collections::HashSet;
use std::path::{Component, Path};

use ldm_types::{Category, Settings, SettingsPatch, TimeWindow};
use url::Url;

use crate::Result;
use crate::error::Error;

const MAX_NAME: usize = 100;
const MAX_EXTENSIONS: usize = 200;
const MAX_EXTENSION: usize = 30;
const MAX_ARGUMENTS: usize = 100;
const MAX_ARGUMENT: usize = 4096;
const MAX_ADDRESS: usize = 2000;

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

pub(super) fn checked(mut patch: SettingsPatch) -> Result<SettingsPatch> {
    patch.categories = patch.categories.map(checked_categories).transpose()?;
    patch.tracker_lists = patch.tracker_lists.map(checked_lists).transpose()?;
    patch.run_after = patch.run_after.map(checked_command).transpose()?;
    for window in [&patch.download_hours, &patch.slow_hours].into_iter().flatten() {
        check_window(window)?;
    }
    if patch.slow_limit == Some(0) {
        return Err(invalid("the limit of the slow mode has to be above zero"));
    }
    Ok(patch)
}

/// For a file that somebody has edited, or that comes from another version.
pub(super) fn repair(settings: &mut Settings) {
    let defaults = Settings::default();
    settings.categories =
        checked_categories(std::mem::take(&mut settings.categories)).unwrap_or(defaults.categories);
    settings.tracker_lists =
        checked_lists(std::mem::take(&mut settings.tracker_lists)).unwrap_or(defaults.tracker_lists);
    settings.run_after = checked_command(std::mem::take(&mut settings.run_after)).unwrap_or_default();
    if check_window(&settings.download_hours).is_err() {
        settings.download_hours = defaults.download_hours;
    }
    if check_window(&settings.slow_hours).is_err() {
        settings.slow_hours = defaults.slow_hours;
    }
    if settings.slow_limit == 0 {
        settings.slow_limit = defaults.slow_limit;
    }
}

fn check_window(window: &TimeWindow) -> Result<()> {
    if window.from >= 24 * 60 || window.to >= 24 * 60 || window.days > TimeWindow::EVERY_DAY {
        return Err(invalid("these hours are not valid"));
    }
    if window.is_on && window.days == 0 {
        return Err(invalid("choose at least one day"));
    }
    Ok(())
}

fn checked_categories(categories: Vec<Category>) -> Result<Vec<Category>> {
    if categories.len() > Settings::MAX_CATEGORIES {
        return Err(invalid(format!("at most {} categories are possible", Settings::MAX_CATEGORIES)));
    }
    let mut ids = HashSet::new();
    let checked = |category: Category| {
        let Category { id, name, folder, extensions } = category;
        let (id, name, folder) = (id.trim(), name.trim(), folder.trim());
        let is_text = |text: &str| !text.is_empty() && text.len() <= MAX_NAME && !text.contains(is_strange);
        if !is_text(name) {
            return Err(invalid("a category needs a name"));
        }
        if !is_text(id) || !ids.insert(id.to_owned()) {
            return Err(invalid(format!("the category {name} needs an id of its own")));
        }
        if !is_folder(folder) {
            return Err(invalid(format!("the folder of the category {name} is not possible")));
        }
        Ok(Category {
            id: id.to_owned(),
            name: name.to_owned(),
            folder: folder.to_owned(),
            extensions: checked_extensions(extensions, name)?,
        })
    };
    categories.into_iter().map(checked).collect()
}

fn is_strange(c: char) -> bool {
    c.is_control()
}

/// Below the download folder without a way out of it, or absolute. An empty one is the download folder.
fn is_folder(folder: &str) -> bool {
    let path = Path::new(folder);
    let is_plain = |part: Component| match part {
        Component::Normal(name) => !name.to_string_lossy().contains(['<', '>', ':', '"', '|', '?', '*']),
        Component::CurDir => true,
        Component::RootDir | Component::Prefix(_) => path.is_absolute(),
        Component::ParentDir => false,
    };
    folder.len() <= MAX_ARGUMENT && !folder.contains(is_strange) && path.components().all(is_plain)
}

fn checked_extensions(extensions: Vec<String>, category: &str) -> Result<Vec<String>> {
    if extensions.len() > MAX_EXTENSIONS {
        return Err(invalid(format!("the category {category} has too many file types")));
    }
    let mut checked: Vec<String> = Vec::new();
    for extension in extensions {
        let extension = extension.trim().trim_start_matches(['*', '.']).to_lowercase();
        if extension.is_empty() || checked.contains(&extension) {
            continue;
        }
        let is_wrong = |c: char| is_strange(c) || c.is_whitespace() || matches!(c, '.' | '/' | '\\');
        if extension.len() > MAX_EXTENSION || extension.contains(is_wrong) {
            return Err(invalid(format!("{} is not the end of a file name", extension.escape_debug())));
        }
        checked.push(extension);
    }
    Ok(checked)
}

fn checked_lists(lists: Vec<String>) -> Result<Vec<String>> {
    let mut checked: Vec<String> = Vec::new();
    for list in lists.iter().map(|list| list.trim()).filter(|list| !list.is_empty()) {
        let url = Url::parse(list).ok().filter(|url| {
            matches!(url.scheme(), "http" | "https") && url.has_host() && list.len() <= MAX_ADDRESS
        });
        let url = url.ok_or_else(|| invalid("the address of a list of trackers is not valid"))?.to_string();
        if !checked.contains(&url) {
            checked.push(url);
        }
    }
    if checked.len() > Settings::MAX_TRACKER_LISTS {
        return Err(invalid(format!("at most {} lists are possible", Settings::MAX_TRACKER_LISTS)));
    }
    Ok(checked)
}

/// The program is one that is installed or a full path, so that it does not depend on where the engine runs.
fn checked_command(command: Vec<String>) -> Result<Vec<String>> {
    let Some(program) = command.first() else { return Ok(command) };
    let is_long = |part: &String| part.len() > MAX_ARGUMENT || part.contains('\0');
    if command.len() > MAX_ARGUMENTS || command.iter().any(is_long) {
        return Err(invalid("the command to run after a download is too long"));
    }
    let is_name = !program.trim().is_empty() && !program.contains(['/', '\\']);
    if program.contains("{file}") || !is_name && !Path::new(program).is_absolute() {
        return Err(invalid("the program to run after a download has to be a full path or the name of one"));
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(id: &str, folder: &str, extensions: &[&str]) -> Category {
        Category {
            id: id.into(),
            name: "Name".into(),
            folder: folder.into(),
            extensions: extensions.iter().map(|extension| (*extension).to_owned()).collect(),
        }
    }

    #[test]
    fn categories() {
        assert_eq!(checked_categories(Category::defaults()).unwrap(), Category::defaults());
        let checked = checked_categories(vec![category(" a ", " Films/New ", &["*.MKV", ".mkv", " ", "Ä"])]);
        assert_eq!(checked.unwrap(), [category("a", "Films/New", &["mkv", "ä"])]);
        let absolute = if cfg!(windows) { r"D:\Films" } else { "/data/films" };
        assert!(checked_categories(vec![category("a", absolute, &[]), category("b", "", &[])]).is_ok());

        let refused = |categories: Vec<Category>| checked_categories(categories).is_err();
        assert!(refused(vec![category("a", "", &[]), category("a", "", &[])]));
        assert!(refused(vec![category("", "", &[])]));
        assert!(refused(vec![Category { name: " ".into(), ..category("a", "", &[]) }]));
        for folder in ["..", "a/../../b", "a\nb", "a:b", "what?"] {
            assert!(refused(vec![category("a", folder, &[])]), "{folder}");
        }
        for extension in ["tar.gz", "a/b", "a b", &"x".repeat(31)] {
            assert!(refused(vec![category("a", "", &[extension])]), "{extension}");
        }
        let many = (0..=Settings::MAX_CATEGORIES).map(|id| category(&id.to_string(), "", &[]));
        assert!(refused(many.collect()));
    }

    #[test]
    fn windows() {
        let window = TimeWindow { is_on: true, ..TimeWindow::default() };
        assert!(check_window(&window).is_ok());
        assert!(check_window(&TimeWindow { days: 0, ..window }).is_err());
        assert!(check_window(&TimeWindow { days: 0, is_on: false, ..window }).is_ok());
        assert!(check_window(&TimeWindow { from: 1440, ..window }).is_err());
        assert!(check_window(&TimeWindow { days: 128, ..window }).is_err());
    }

    #[test]
    fn commands() {
        let check = |command: &[&str]| checked_command(command.iter().map(|part| (*part).into()).collect());
        let path = if cfg!(windows) { r"C:\scan.exe" } else { "/usr/bin/scan" };
        for right in [&[][..], &["scan", "{file}"], &[path, "--quiet", "{file}"]] {
            assert!(check(right).is_ok(), "{right:?}");
        }
        for wrong in [&["{file}"][..], &["./scan"], &["../scan", "{file}"], &[""], &["a", "b\0c"]] {
            assert!(check(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn lists() {
        let check = |lists: &[&str]| checked_lists(lists.iter().map(|list| (*list).into()).collect());
        assert_eq!(check(&[" https://a.example/x ", "", "https://a.example/x"]).unwrap().len(), 1);
        for wrong in ["file:///etc/passwd", "udp://a.example:1/announce", "a.example"] {
            assert!(check(&[wrong]).is_err(), "{wrong}");
        }
    }

    #[test]
    fn repairs() {
        let mut settings = Settings {
            categories: vec![category("a", "..", &[])],
            slow_limit: 0,
            run_after: vec!["./x".into()],
            download_hours: TimeWindow { is_on: true, days: 0, ..TimeWindow::default() },
            ..Settings::default()
        };
        repair(&mut settings);
        assert_eq!(settings, Settings::default());
    }
}
