//! `ldm category`.

use std::io::Write;

use ldm_ipc::protocol::{Empty, GetSettings, UpdateSettings};
use ldm_ipc::types::{Category, Settings, SettingsPatch};

use crate::args::CategoryChange;
use crate::output::{clean, fit, width, wrap};
use crate::settings::{Key, category, to_json};
use crate::{Error, connect, print_json, show};

pub fn list(json: bool, out: &mut impl Write) -> Result<(), Error> {
    let settings = connect()?.call::<GetSettings>(Empty {})?;
    if json {
        return Ok(print_json(out, &to_json(&settings)["categories"])?);
    }
    print(&settings.categories, out)?;
    if !settings.sort_into_folders {
        let key = Key::SortIntoFolders.name();
        writeln!(out, "\nTheir folders are not in use. 'ldm settings {key} on' changes that")?;
    }
    Ok(())
}

fn print(categories: &[Category], out: &mut impl Write) -> std::io::Result<()> {
    let rows: Vec<[String; 3]> = categories
        .iter()
        .map(|category| [clean(&category.id), clean(&category.name), clean(&category.folder)])
        .collect();
    let columns = |index: usize, title: &str| {
        rows.iter().map(|row| width(&row[index])).chain([title.len()]).max().unwrap_or(0).min(32)
    };
    let widths = [columns(0, "CATEGORY"), columns(1, "NAME"), columns(2, "FOLDER")];
    let indent = widths.iter().sum::<usize>() + 6;
    let room = show::page().width.saturating_sub(indent).max(24);
    let line = |row: [&str; 3]| -> String {
        row.iter().zip(widths).map(|(text, width)| format!("{}  ", fit(text, width))).collect()
    };
    writeln!(out, "{}TYPES", line(["CATEGORY", "NAME", "FOLDER"]))?;
    for (row, category) in rows.iter().zip(categories) {
        let start = line([&row[0], &row[1], &row[2]]);
        for (index, types) in wrap(&clean(&category.extensions.join(" ")), room).iter().enumerate() {
            let start = if index == 0 { start.clone() } else { " ".repeat(indent) };
            writeln!(out, "{}", format!("{start}{types}").trim_end())?;
        }
    }
    Ok(())
}

pub fn change(name: &str, change: CategoryChange, out: &mut impl Write) -> Result<(), Error> {
    let mut client = connect()?;
    let settings = client.call::<GetSettings>(Empty {})?;
    let removes = change.removes;
    let (categories, taken) = changed(&settings, name, change).map_err(Error::Failed)?;
    let patch = SettingsPatch { categories: Some(categories), ..SettingsPatch::default() };
    let settings = client.call::<UpdateSettings>(patch)?;
    if removes {
        writeln!(out, "Deleted the category {}. The files stay.", clean(name))?;
        return Ok(());
    }
    print(&settings.categories, out)?;
    for (types, from) in taken {
        writeln!(out, "\nTaken from {}: {}", clean(&from), clean(&types.join(", ")))?;
    }
    Ok(())
}

/// Types, and the category that has lost them.
type Taken = (Vec<String>, String);

/// Also names the types that others have lost, because the first category that has one gets the file.
fn changed(
    settings: &Settings,
    name: &str,
    change: CategoryChange,
) -> Result<(Vec<Category>, Vec<Taken>), String> {
    let mut categories = settings.categories.clone();
    let known = category(settings, name).ok().map(|category| category.id.clone());
    let index = match known.and_then(|id| categories.iter().position(|category| category.id == id)) {
        Some(index) if change.removes => {
            categories.remove(index);
            return Ok((categories, Vec::new()));
        }
        Some(index) => index,
        None if change.removes => return Err(category(settings, name).unwrap_err()),
        None if change.types.as_ref().is_none_or(Vec::is_empty) => {
            let message = "is new, so it needs types, such as '--types epub,mobi'";
            return Err(format!("the category '{}' {message}", clean(name)));
        }
        None => {
            let folder = name.to_owned();
            categories.push(Category { id: new_id(name), name: name.into(), folder, extensions: Vec::new() });
            categories.len() - 1
        }
    };
    if let Some(name) = change.name {
        categories[index].name = name;
    }
    if let Some(folder) = change.folder {
        categories[index].folder = folder;
    }
    let mut taken = Vec::new();
    if let Some(types) = change.types {
        let types: Vec<String> =
            types.iter().map(|word| word.trim_start_matches(['*', '.']).to_lowercase()).collect();
        let id = categories[index].id.clone();
        for category in categories.iter_mut().filter(|category| category.id != id) {
            let lost: Vec<String> =
                category.extensions.iter().filter(|word| types.contains(word)).cloned().collect();
            category.extensions.retain(|word| !types.contains(word));
            if !lost.is_empty() {
                taken.push((lost, category.name.clone()));
            }
        }
        categories[index].extensions = types;
    }
    Ok((categories, taken))
}

/// The engine wants every one only once, but any text will do.
fn new_id(name: &str) -> String {
    name.trim().to_lowercase().replace(char::is_whitespace, "-")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(types: &str) -> CategoryChange {
        CategoryChange {
            types: Some(types.split(',').map(str::to_owned).collect()),
            ..CategoryChange::default()
        }
    }

    #[test]
    fn a_new_category_takes_its_types_from_others() {
        let settings = Settings::default();
        let (categories, taken) = changed(&settings, "My Books", types("epub,.MOBI,fb2")).unwrap();
        let books = categories.last().unwrap();
        assert_eq!((books.id.as_str(), books.folder.as_str()), ("my-books", "My Books"));
        assert_eq!(books.extensions, ["epub", "mobi", "fb2"]);
        assert_eq!(taken, [(vec!["epub".to_owned(), "mobi".to_owned()], "Documents".to_owned())]);
        let first = categories.iter().find(|category| category.holds("a.epub")).unwrap();
        assert_eq!(first.name, "My Books");
    }

    #[test]
    fn known_ones_change_and_go() {
        let settings = Settings::default();
        let change = CategoryChange {
            name: Some("Films".into()),
            folder: Some("/data/films".into()),
            ..CategoryChange::default()
        };
        let (categories, _) = changed(&settings, "videos", change).unwrap();
        let films = &categories[0];
        assert_eq!((films.id.as_str(), films.name.as_str()), ("video", "Films"));
        assert_eq!(films.folder, "/data/films");
        assert!(films.holds("a.mp4"));
        let gone = CategoryChange { removes: true, ..CategoryChange::default() };
        assert_eq!(changed(&settings, "video", gone).unwrap().0.len(), settings.categories.len() - 1);
        let gone = CategoryChange { removes: true, ..CategoryChange::default() };
        assert!(changed(&settings, "books", gone).unwrap_err().contains("no category 'books'"));
        let folder = CategoryChange { folder: Some("B".into()), ..CategoryChange::default() };
        assert!(changed(&settings, "books", folder).unwrap_err().contains("--types"));
    }
}
