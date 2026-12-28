//! Finds settings by the words in their rows.

use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;

use super::{GROUPS, PreferencesDialog};

/// How long a row that was looked for stands out.
const HIGHLIGHT: Duration = Duration::from_millis(1600);

/// A row and where it is.
pub struct Found {
    row: adw::PreferencesRow,
    title: String,
    subtitle: String,
    section: String,
    group: usize,
}

impl Found {
    /// All words have to be there, wherever. Lower numbers are better.
    fn rank(&self, words: &[String]) -> Option<u8> {
        rank(words, &self.title, &format!("{} {} {}", self.subtitle, self.section, GROUPS[self.group].title))
    }
}

fn rank(words: &[String], title: &str, rest: &str) -> Option<u8> {
    let (title, rest) = (title.to_lowercase(), rest.to_lowercase());
    if words.is_empty() || !words.iter().all(|word| title.contains(word) || rest.contains(word)) {
        return None;
    }
    Some(match words.iter().all(|word| title.contains(word)) {
        true if title.starts_with(&words[0]) => 0,
        true => 1,
        false => 2,
    })
}

impl PreferencesDialog {
    pub(super) fn build_sidebar(&self) -> adw::NavigationPage {
        let imp = self.imp();
        imp.entry.set_placeholder_text(Some("Search settings"));
        imp.entry.update_property(&[gtk::accessible::Property::Label("Search settings")]);
        imp.entry.set_margin_start(12);
        imp.entry.set_margin_end(12);
        imp.entry.set_margin_bottom(6);
        imp.entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.search()
        ));
        imp.entry.connect_activate(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                if let Some(row) = dialog.imp().results.row_at_index(0) {
                    row.activate();
                }
            }
        ));
        imp.entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |entry| {
                if entry.text().is_empty() {
                    dialog.close();
                } else {
                    entry.set_text("");
                }
            }
        ));

        for (index, group) in GROUPS.iter().enumerate() {
            imp.groups.append(&sidebar_row(Some(group.icon), group.title, group.subtitle));
            debug_assert_eq!(imp.pages.borrow()[index].tag().as_deref(), Some(group.name));
        }
        imp.groups.add_css_class("navigation-sidebar");
        imp.groups.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label("Groups")]);
        imp.groups.connect_row_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| {
                dialog.show_group(row.index() as usize);
                dialog.imp().split.set_show_content(true);
            }
        ));
        imp.results.add_css_class("navigation-sidebar");
        imp.results.set_selection_mode(gtk::SelectionMode::None);
        imp.results
            .upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Label("Results")]);
        imp.results.connect_row_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_, row| {
                let found = dialog.imp().found.borrow().get(row.index() as usize).cloned();
                if let Some((group, row)) = found {
                    dialog.lead_to(group, &row);
                }
            }
        ));
        let nothing = gtk::Label::builder().label("No results found").css_classes(["dimmed"]).build();
        nothing.set_margin_top(24);
        imp.results.set_placeholder(Some(&nothing));

        imp.sidebar.add_named(&imp.groups, Some("groups"));
        imp.sidebar.add_named(&imp.results, Some("results"));
        imp.sidebar.set_vhomogeneous(false);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&imp.sidebar)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&adw::HeaderBar::new());
        view.add_top_bar(&imp.entry);
        adw::NavigationPage::builder().title("Preferences").tag("groups").child(&view).build()
    }

    fn search(&self) {
        let imp = self.imp();
        let words: Vec<String> =
            imp.entry.text().split_whitespace().map(|word| word.to_lowercase()).collect();
        imp.sidebar.set_visible_child_name(if words.is_empty() { "groups" } else { "results" });
        imp.results.remove_all();
        let index = imp.index.get_or_init(|| self.index());
        // Rows that do not matter with the current choices cannot be shown.
        let found = index.iter().filter(|found| found.row.is_visible());
        let mut found: Vec<(u8, &Found)> =
            found.filter_map(|found| Some((found.rank(&words)?, found))).collect();
        found.sort_by_key(|(rank, _)| *rank);
        let mut shown = Vec::new();
        for (_, found) in found {
            let group = GROUPS[found.group].title;
            let place = match found.section.as_str() {
                "" => group.to_owned(),
                section => format!("{group} · {section}"),
            };
            imp.results.append(&sidebar_row(None, &found.title, &place));
            shown.push((found.group, found.row.clone()));
        }
        imp.found.replace(shown);
    }

    fn lead_to(&self, group: usize, row: &adw::PreferencesRow) {
        self.show_group(group);
        self.imp().split.set_show_content(true);
        row.add_css_class("found");
        glib::timeout_add_local_once(
            HIGHLIGHT,
            glib::clone!(
                #[weak]
                row,
                move || row.remove_css_class("found")
            ),
        );
        // Scrolls there as well, once the page has its place.
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            row,
            move || {
                if let Some(expander) =
                    row.ancestor(adw::ExpanderRow::static_type()).and_downcast::<adw::ExpanderRow>()
                {
                    expander.set_expanded(true);
                }
                if !row.grab_focus() {
                    row.child_focus(gtk::DirectionType::TabForward);
                }
            }
        ));
    }

    fn index(&self) -> Vec<Found> {
        let mut index = Vec::new();
        for (group, page) in self.imp().pages.borrow().iter().enumerate() {
            collect(page.upcast_ref(), group, "", &mut index);
        }
        index
    }
}

fn collect(widget: &gtk::Widget, group: usize, section: &str, index: &mut Vec<Found>) {
    let own_section = widget.downcast_ref::<adw::PreferencesGroup>().map(|section| section.title());
    let section = own_section.as_deref().unwrap_or(section);
    if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>().filter(|row| !row.title().is_empty()) {
        let has_subtitle = row.find_property("subtitle").is_some_and(|property| {
            property.value_type() == glib::Type::STRING && !row.has_css_class("property")
        });
        let subtitle = has_subtitle.then(|| row.property::<Option<String>>("subtitle")).flatten();
        index.push(Found {
            title: row.title().replace('_', ""),
            subtitle: subtitle.unwrap_or_default(),
            section: section.to_owned(),
            group,
            row: row.clone(),
        });
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        collect(&widget, group, section, index);
        child = widget.next_sibling();
    }
}

fn sidebar_row(icon: Option<&str>, title: &str, subtitle: &str) -> gtk::ListBoxRow {
    let line = gtk::Box::builder().spacing(12).margin_top(8).margin_bottom(8).build();
    if let Some(icon) = icon {
        let icon = gtk::Image::from_icon_name(icon);
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        line.append(&icon);
    }
    let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).build();
    let label = |text: &str, classes: &[&str]| {
        gtk::Label::builder().label(text).xalign(0.0).wrap(true).css_classes(classes.to_vec()).build()
    };
    text.append(&label(title, &[]));
    text.append(&label(subtitle, &["caption", "dimmed"]));
    line.append(&text);
    let row = gtk::ListBoxRow::builder().child(&line).build();
    row.update_property(&[
        gtk::accessible::Property::Label(title),
        gtk::accessible::Property::Description(subtitle),
    ]);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_count_more_than_explanations() {
        let rank = |search: &str, title: &str, rest: &str| {
            let words: Vec<String> = search.split(' ').map(str::to_owned).collect();
            super::rank(&words, title, rest)
        };
        assert_eq!(rank("speed", "Speed Limit", ""), Some(0));
        assert_eq!(rank("limit speed", "Highest Speed Limit", ""), Some(1));
        assert_eq!(rank("proxy login", "Name", "Proxy, if it wants a login"), Some(2));
        assert_eq!(rank("proxy tea", "Proxy", ""), None);
        assert_eq!(super::rank(&[], "Proxy", ""), None);
    }

    #[test]
    fn groups_have_names_of_their_own() {
        let mut names: Vec<&str> = GROUPS.iter().map(|group| group.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), GROUPS.len());
    }
}
