use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::{MediaSettings, MediaTool, MediaTools, ToolOrigin, format};

use super::{PreferencesDialog, group, page as make_page};
use crate::checklist::{CheckList, Entry};
use crate::video::{LANGUAGES, Programs, QualityRows, language_name, listed};
use crate::widgets::{capitalized, set_fraction, unbreakable};

const TALLEST_LIST: i32 = 300;

pub fn page(dialog: &PreferencesDialog) -> adw::PreferencesPage {
    let quality = QualityRows::new("Quality");
    quality.connect_changed(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        quality,
        move || {
            let request = quality.request();
            change(&dialog, |media| {
                (media.format, media.max_height) = (request.format, request.max_height);
            });
        }
    ));
    dialog.on_load({
        let quality = quality.clone();
        move |settings| quality.show_usual(&settings.media)
    });
    let update = dialog.switch_with(
        "Keep the Programs up to Date",
        "Sites change often. Looks for a new yt-dlp once a day at most, and only when a video is loaded",
        |settings| settings.media.update_tools,
        |dialog, updates| change(dialog, |media| media.update_tools = updates),
    );
    let programs = ProgramsGroup::new(dialog);
    programs.root.add(&update);
    make_page(&[
        &group(
            "What to Fetch",
            "The form for a new video starts with this",
            &[
                quality.quality.upcast_ref(),
                quality.plays_everywhere.upcast_ref(),
                subtitles_row(dialog).upcast_ref(),
            ],
        ),
        &programs.root,
    ])
}

fn change(dialog: &PreferencesDialog, edit: impl FnOnce(&mut MediaSettings)) {
    dialog.change_part(|patch| &mut patch.media, |settings| &settings.media, edit);
}

fn subtitles_row(dialog: &PreferencesDialog) -> adw::ExpanderRow {
    let list = CheckList::new("Languages of subtitles", ("language", "languages"), Some(TALLEST_LIST));
    let row = adw::ExpanderRow::builder().title("Subtitles").build();
    row.add_row(&list);
    let languages: Rc<RefCell<Vec<String>>> = Rc::default();
    let describe = glib::clone!(
        #[weak]
        row,
        move |chosen: &[String]| {
            let names: Vec<&str> = chosen.iter().map(|code| language_name(code)).collect();
            let text = if names.is_empty() { "None".into() } else { listed(&names) };
            row.set_subtitle(&glib::markup_escape_text(&text));
        }
    );
    list.connect_chosen(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        languages,
        #[strong]
        describe,
        move |list| {
            let languages = languages.borrow();
            let chosen: Vec<String> = list.chosen().into_iter().map(|index| languages[index].clone()).collect();
            describe(&chosen);
            change(&dialog, |media| media.subtitles = chosen);
        }
    ));
    dialog.on_load(move |settings| {
        let wanted = &settings.media.subtitles;
        describe(wanted);
        // The list stays as it is while somebody chooses from it.
        let known = languages.borrow().clone();
        let shown: Vec<&String> = list.chosen().into_iter().filter_map(|index| known.get(index)).collect();
        if !known.is_empty() && shown.len() == wanted.len() && shown.iter().all(|code| wanted.contains(code)) {
            return;
        }
        // Another client may have asked for one that is not in our list.
        let usual = LANGUAGES.iter().map(|(code, _)| (*code).to_owned());
        let others = wanted.iter().filter(|code| !LANGUAGES.iter().any(|(known, _)| known == code)).cloned();
        let all: Vec<String> = others.chain(usual).collect();
        let entries = all.iter().map(|code| Entry { title: language_name(code).into(), ..Entry::default() });
        list.set(entries.collect(), |index| wanted.contains(&all[index]));
        languages.replace(all);
    });
    row
}

/// What fetches videos, where it comes from, and how old it is.
struct ProgramsGroup {
    root: adw::PreferencesGroup,
}

struct Views {
    rows: RefCell<Vec<adw::ActionRow>>,
    root: adw::PreferencesGroup,
    progress: gtk::ProgressBar,
    progress_row: adw::PreferencesRow,
    get: adw::ButtonRow,
    remove: adw::ButtonRow,
    shown: RefCell<Vec<MediaTool>>,
}

impl ProgramsGroup {
    fn new(dialog: &PreferencesDialog) -> Self {
        let root = adw::PreferencesGroup::builder()
            .title("Programs for Videos")
            .description("They are free and come from their projects on GitHub")
            .build();
        let progress = gtk::ProgressBar::builder()
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(12)
            .margin_end(12)
            .build();
        progress.update_property(&[gtk::accessible::Property::Label("Getting the programs for videos")]);
        let progress_row = adw::PreferencesRow::builder()
            .activatable(false)
            .focusable(false)
            .child(&progress)
            .visible(false)
            .build();
        let get = adw::ButtonRow::builder().start_icon_name("folder-download-symbolic").visible(false).build();
        let remove = adw::ButtonRow::builder()
            .title("Remove Fetched Programs")
            .start_icon_name("user-trash-symbolic")
            .visible(false)
            .build();
        root.add(&progress_row);
        root.add(&get);
        root.add(&remove);
        let views = Views {
            rows: RefCell::default(),
            root: root.clone(),
            progress,
            progress_row,
            get: get.clone(),
            remove: remove.clone(),
            shown: RefCell::default(),
        };
        let weak = dialog.downgrade();
        let last_error = RefCell::new(None);
        let programs = Programs::new(dialog.engine(), move |tools| {
            views.show(tools);
            let is_new = tools.error.is_some() && *last_error.borrow() != tools.error;
            last_error.replace(tools.error.clone());
            if let (Some(dialog), Some(error), true) = (weak.upgrade(), &tools.error, is_new) {
                dialog.show_error(&capitalized(error));
            }
        });
        get.connect_activated(glib::clone!(
            #[strong]
            programs,
            move |_| programs.install()
        ));
        remove.connect_activated(glib::clone!(
            #[strong]
            programs,
            move |_| programs.remove()
        ));
        root.connect_map(move |_| programs.look());
        Self { root }
    }
}

impl Views {
    fn show(&self, tools: &MediaTools) {
        if *self.shown.borrow() != tools.tools {
            for row in self.rows.take() {
                self.root.remove(&row);
            }
            // The rows of the group stay below them.
            let below = [self.progress_row.upcast_ref::<gtk::Widget>(), self.get.upcast_ref(), self.remove.upcast_ref()];
            for tool in &tools.tools {
                let row = tool_row(tool);
                self.root.add(&row);
                self.rows.borrow_mut().push(row);
            }
            for row in below {
                self.root.remove(row);
                self.root.add(row);
            }
            self.shown.replace(tools.tools.clone());
        }
        let is_getting = tools.progress.is_some();
        self.progress_row.set_visible(is_getting);
        set_fraction(&self.progress, tools.progress.unwrap_or(0.0));
        let missing = tools.tools.iter().filter(|tool| tool.origin == ToolOrigin::Missing).count();
        let size = unbreakable(&format::size(tools.download_size));
        self.get.set_title(&match missing {
            0 => format!("Update ({size})"),
            1 => format!("Get It ({size})"),
            _ => format!("Get Them ({size})"),
        });
        self.get.set_visible(tools.is_supported && tools.download_size > 0 && !is_getting);
        let has_own = tools.tools.iter().any(|tool| tool.origin == ToolOrigin::Own);
        self.remove.set_visible(has_own && !is_getting);
    }
}

fn tool_row(tool: &MediaTool) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(&tool.name).use_markup(false).subtitle(describe(tool)).build();
    let state = match (&tool.version, tool.origin) {
        (Some(version), _) => version.as_str(),
        (None, ToolOrigin::Missing) => "Missing",
        _ => "",
    };
    let classes: &[&str] = if tool.origin == ToolOrigin::Missing { &["warning"] } else { &["dimmed", "numeric"] };
    row.add_suffix(&gtk::Label::builder().label(state).css_classes(classes.to_vec()).build());
    row
}

/// "Joins picture and sound · Installed on this computer"
fn describe(tool: &MediaTool) -> String {
    let origin = match tool.origin {
        ToolOrigin::System => "Installed on this computer",
        ToolOrigin::Own => "Fetched by this app",
        ToolOrigin::Bundled => "Part of this app",
        ToolOrigin::Missing => "",
    };
    let parts = [capitalized(&tool.purpose), origin.to_owned(), tool.note.clone().unwrap_or_default()];
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_says_what_it_does_and_where_it_is_from() {
        let mut tool = MediaTool {
            purpose: "joins picture and sound".into(),
            origin: ToolOrigin::System,
            ..MediaTool::default()
        };
        assert_eq!(describe(&tool), "Joins picture and sound · Installed on this computer");
        (tool.origin, tool.note) = (ToolOrigin::Missing, Some("Without it, quality is low".into()));
        assert_eq!(describe(&tool), "Joins picture and sound · Without it, quality is low");
    }
}
