use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::{DownloadDetails, DownloadInfo, DownloadState, Kind, MediaDetails, format};

use crate::video::length;
use crate::widgets::Fact;
use crate::{checksum, folder};

pub struct AboutSection {
    pub root: adw::PreferencesGroup,
    title: Fact,
    channel: Fact,
    quality: Fact,
    length: Fact,
    address: Fact,
    page: Fact,
    folder: Fact,
    open: gtk::Button,
    unpacked: Fact,
    starts: Fact,
    added: Fact,
    finished: Fact,
    time: Fact,
    checksum: Fact,
    limit: Fact,
    resumable: Fact,
    info_hash: Fact,
    trackers: Fact,
}

impl Default for AboutSection {
    fn default() -> Self {
        let root = adw::PreferencesGroup::builder().title("About").build();
        let folder = Fact::new("Folder");
        let open = gtk::Button::builder()
            .icon_name("folder-open-symbolic")
            .tooltip_text("Open Folder")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        folder.row.add_suffix(&open);
        let section = Self {
            root: root.clone(),
            title: Fact::new("Title"),
            channel: Fact::new("Channel"),
            quality: Fact::new("Quality"),
            length: Fact::new("Length"),
            address: Fact::with_copy("Address"),
            page: Fact::with_copy("Page"),
            folder,
            open,
            unpacked: Fact::new("Unpacked Into"),
            starts: Fact::new("Starts"),
            added: Fact::new("Added"),
            finished: Fact::new("Finished"),
            time: Fact::new("Time Taken"),
            checksum: Fact::with_copy("Checksum"),
            limit: Fact::new("Speed Limit"),
            resumable: Fact::new("Can Be Resumed"),
            info_hash: Fact::with_copy("Info Hash"),
            trackers: Fact::new("Trackers"),
        };
        for fact in [
            &section.title,
            &section.channel,
            &section.quality,
            &section.length,
            &section.address,
            &section.page,
            &section.folder,
            &section.unpacked,
            &section.starts,
            &section.added,
            &section.finished,
            &section.time,
            &section.checksum,
            &section.limit,
            &section.resumable,
            &section.info_hash,
            &section.trackers,
        ] {
            root.add(&fact.row);
        }
        section
    }
}

impl AboutSection {
    pub fn show(&self, info: &DownloadInfo, details: Option<&DownloadDetails>) {
        self.address.set_address(Some(info.url.as_str()).filter(|url| !url.is_empty()));
        let page = info.page.as_deref().filter(|page| *page != info.url && !page.is_empty());
        self.page.set_address(page);
        self.unpacked.set(info.unpacked.as_deref().map(folder::display).as_deref());
        let start = info.start_at.filter(|_| info.state == DownloadState::Queued);
        self.starts.set(start.and_then(date).as_deref());
        self.folder.set(Some(&folder::display(&info.directory)));
        self.open.set_action_target_value(Some(&info.id.to_variant()));
        self.open.set_action_name(Some("win.open-folder"));
        self.added.set(date(info.created_at).as_deref());
        let has_ended = info.state.has_file() || info.state.is_finished();
        self.finished.set(info.finished_at.filter(|_| has_ended).and_then(date).as_deref());
        self.limit.set((info.speed_limit > 0).then(|| format::speed(info.speed_limit)).as_deref());
        self.resumable.set(resumable(info));

        let Some(details) = details else { return };
        let media = details.media.clone().unwrap_or_default();
        let some = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
        self.title.set(some(&media.title).as_deref());
        self.channel.set(channel(&media).as_deref());
        self.quality.set(some(&media.quality).as_deref());
        self.length.set(media.duration.map(length).as_deref());
        self.time.set((details.active_seconds > 0).then(|| time(details)).as_deref());
        if let Some(value) = &details.checksum {
            let (kind, digits) = checksum::display(value);
            self.checksum.row.set_title(&match outcome(info) {
                Some(outcome) => format!("{kind} Checksum · {outcome}"),
                None => format!("{kind} Checksum"),
            });
            self.checksum.set(Some(digits));
        } else {
            self.checksum.set(None);
        }
        let torrent = details.torrent.as_ref();
        self.info_hash.set(torrent.map(|torrent| torrent.info_hash.as_str()).filter(|hash| !hash.is_empty()));
        let trackers = torrent.map(|torrent| torrent.trackers.join("\n"));
        self.trackers.set(trackers.as_deref().filter(|trackers| !trackers.is_empty()));
    }
}

/// "Blender on YouTube"
fn channel(media: &MediaDetails) -> Option<String> {
    match (media.author.as_str(), media.site.as_str()) {
        ("", "") => None,
        ("", name) | (name, "") => Some(name.into()),
        (author, site) => Some(format!("{author} on {site}")),
    }
}

fn outcome(info: &DownloadInfo) -> Option<&'static str> {
    match info.state {
        _ if info.verified => Some("Verified"),
        DownloadState::Checking => Some("Checking"),
        state if state.has_file() => Some("Not compared"),
        _ => None,
    }
}

fn resumable(info: &DownloadInfo) -> Option<&'static str> {
    // A video always goes on where it was.
    if info.state.has_file() || info.kind != Kind::Http {
        return None;
    }
    info.resumable.map(|resumable| match resumable {
        true => "Yes",
        false => "No, the server only sends the whole file. After a pause it starts over",
    })
}

/// "12 min with 3.4 MB/s on average"
fn time(details: &DownloadDetails) -> String {
    let taken = format::duration(details.active_seconds);
    match details.average_speed {
        0 => taken,
        speed => format!("{taken} with {} on average", format::speed(speed)),
    }
}

/// In the way of the user's country.
fn date(unix: u64) -> Option<String> {
    let time = i64::try_from(unix).ok().filter(|&unix| unix > 0)?;
    let time = glib::DateTime::from_unix_local(time).ok()?;
    time.format("%x %R").ok().map(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::info;

    #[test]
    fn the_time_has_an_average_if_there_is_one() {
        let details = |active_seconds, average_speed| DownloadDetails {
            active_seconds,
            average_speed,
            ..DownloadDetails::default()
        };
        assert_eq!(time(&details(720, 3_400_000)), "12 min with 3.4 MB/s on average");
        assert_eq!(time(&details(5, 0)), "5 s");
    }

    #[test]
    fn a_channel_may_be_unknown() {
        let media = |author: &str, site: &str| {
            channel(&MediaDetails { author: author.into(), site: site.into(), ..MediaDetails::default() })
        };
        assert_eq!(media("Blender", "YouTube").as_deref(), Some("Blender on YouTube"));
        assert_eq!(media("", "YouTube").as_deref(), Some("YouTube"));
        assert_eq!(media("", ""), None);
    }

    #[test]
    fn a_checksum_says_whether_it_matched() {
        let verified = DownloadInfo { verified: true, ..info(1, DownloadState::Completed) };
        assert_eq!(outcome(&verified), Some("Verified"));
        assert_eq!(outcome(&info(1, DownloadState::Completed)), Some("Not compared"));
        assert_eq!(outcome(&info(1, DownloadState::Downloading)), None);
    }

    #[test]
    fn resuming_only_matters_until_the_file_is_there() {
        let text = |state, resumable| super::resumable(&DownloadInfo { resumable, ..info(1, state) });
        assert_eq!(text(DownloadState::Paused, Some(true)), Some("Yes"));
        assert!(text(DownloadState::Paused, Some(false)).unwrap().starts_with("No"));
        assert_eq!(text(DownloadState::Paused, None), None);
        assert_eq!(text(DownloadState::Completed, Some(true)), None);
    }
}
