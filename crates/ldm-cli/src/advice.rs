//! What helps next with a download. The engine says the reason in words fit for the user, so this looks
//! for those that decide.

use ldm_ipc::types::{DownloadInfo, DownloadState};

use crate::add::is_planned;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advice {
    /// The link has expired.
    NewLink,
    /// Somebody has to click in the browser.
    ClickInBrowser,
    /// The server with its port, if it has an unusual one.
    Login(String),
    BrowserLogin,
    Proxy,
    Programs,
    OtherFolder,
    LookForVideo,
    Unpack,
    StartNow,
    TryAgain,
}

static REASONS: [(&[&str], Advice); 6] = [
    (&["programs for videos", "needs ffmpeg"], Advice::Programs),
    (&["the proxy"], Advice::Proxy),
    (
        &["wants a name and a password", "refuses the name or password", "401 unauthorized"],
        Advice::Login(String::new()),
    ),
    (&["log in", "logged in", "a login", "only accounts"], Advice::BrowserLogin),
    (&["disk is full", "not enough space", "no space left", "quota"], Advice::OtherFolder),
    (&["no permission", "access is denied", "read-only", "write protected"], Advice::OtherFolder),
];

pub fn on(info: &DownloadInfo) -> Option<Advice> {
    if info.awaits_link {
        return Some(Advice::ClickInBrowser);
    }
    match info.state {
        DownloadState::Failed if info.needs_new_link => Some(Advice::NewLink),
        DownloadState::Failed | DownloadState::Retrying => {
            let error = info.error.as_deref().unwrap_or_default().to_lowercase();
            let reason = REASONS.iter().find(|(words, _)| words.iter().any(|word| error.contains(word)));
            match reason {
                Some((_, Advice::Login(_))) => Some(Advice::Login(host(&info.url).to_owned())),
                Some((_, advice)) => Some(advice.clone()),
                None => (info.state == DownloadState::Failed).then_some(Advice::TryAgain),
            }
        }
        DownloadState::Queued if is_planned(info) => Some(Advice::StartNow),
        DownloadState::Completed if info.is_page => Some(Advice::LookForVideo),
        // If that has failed already, the summary says why.
        DownloadState::Completed if can_unpack(info) && info.unpacked.is_none() && info.error.is_none() => {
            Some(Advice::Unpack)
        }
        _ => None,
    }
}

/// Many other files, such as documents, are archives inside, so the name decides, as in the engine.
pub fn can_unpack(info: &DownloadInfo) -> bool {
    const ENDINGS: [&str; 12] =
        [".tar", ".tgz", ".tbz2", ".tbz", ".txz", ".tzst", ".zip", ".7z", ".gz", ".bz2", ".xz", ".zst"];
    let name = info.filename.to_ascii_lowercase();
    info.state.has_file() && ENDINGS.iter().any(|ending| name.ends_with(ending))
}

/// As `ldm login` takes it.
pub fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('@').map_or(host, |(_, host)| host)
}

/// For `ldm info`.
pub fn command(info: &DownloadInfo) -> Option<String> {
    let id = info.id;
    Some(match on(info)? {
        Advice::NewLink => format!(
            "Its link has expired. 'ldm renew {id} --from-browser' takes a new one from the browser, \
             'ldm renew {id} <link>' the one that you give"
        ),
        Advice::ClickInBrowser => "Click the download in the browser, and it goes on here".into(),
        Advice::Login(host) => {
            // Somebody may copy this into a shell, and strangers name servers.
            let is_plain = |c: char| c.is_alphanumeric() || "-.:[]".contains(c);
            let host = if host.chars().all(is_plain) { host.as_str() } else { "<server>" };
            format!("'ldm login {host}' saves a name and a password, then 'ldm resume {id}' tries again")
        }
        Advice::BrowserLogin => {
            "Log in there with the browser and use the button of its extension, or pass its cookies with \
             'ldm video --cookies'"
                .into()
        }
        Advice::Proxy => format!("'ldm proxy' shows and changes the proxy, 'ldm resume {id}' tries again"),
        Advice::Programs => {
            format!("'ldm video-tools install' gets the programs, then 'ldm resume {id}' tries again")
        }
        Advice::OtherFolder => {
            format!("'ldm move {id} <folder>' takes another folder, then 'ldm resume {id}' goes on there")
        }
        Advice::LookForVideo => "This is a web page. 'ldm video <link>' looks for a video there".into(),
        Advice::Unpack => format!("'ldm unpack {id}' unpacks it into a folder"),
        Advice::StartNow => format!("'ldm start {id} --now' does not wait"),
        Advice::TryAgain => format!("'ldm resume {id}' tries again"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::info;

    fn failed(error: &str) -> DownloadInfo {
        let mut failed = info(3, "a.zip", DownloadState::Failed, 0, None);
        failed.url = "ftp://ada@files.example.org:2121/a.zip".into();
        failed.error = Some(error.into());
        failed
    }

    #[test]
    fn every_reason_has_its_remedy() {
        for (error, expected) in [
            ("the server wants a name and a password (401)", Advice::Login("files.example.org:2121".into())),
            ("the server answered 401 Unauthorized", Advice::Login("files.example.org:2121".into())),
            ("the proxy refuses the name or password", Advice::Proxy),
            ("this video needs FFmpeg, which is not there", Advice::Programs),
            ("the programs for videos are missing", Advice::Programs),
            ("the disk is full", Advice::OtherFolder),
            ("the site wants you to log in for this video", Advice::BrowserLogin),
            ("the server answered 503 Service Unavailable", Advice::TryAgain),
        ] {
            assert_eq!(on(&failed(error)), Some(expected), "{error}");
        }
        let expired = DownloadInfo { needs_new_link: true, ..failed("the server answered 403 Forbidden") };
        assert_eq!(on(&expired), Some(Advice::NewLink));
        assert!(command(&expired).unwrap().contains("ldm renew 3 --from-browser"));
        assert_eq!(on(&DownloadInfo { awaits_link: true, ..expired }), Some(Advice::ClickInBrowser));
    }

    #[test]
    fn no_command_is_made_from_what_strangers_wrote() {
        let mut page = info(1, "a.mp4", DownloadState::Completed, 5, Some(5));
        (page.is_page, page.url) = (true, "http://ada:secret@e.com/$(reboot).mp4".into());
        assert_eq!(command(&page).unwrap(), "This is a web page. 'ldm video <link>' looks for a video there");
        let mut refused = failed("the server answered 401 Unauthorized");
        assert!(command(&refused).unwrap().contains("'ldm login files.example.org:2121'"));
        refused.url = "http://$(reboot).e.com/a.zip".into();
        assert!(command(&refused).unwrap().contains("'ldm login <server>'"));
    }

    #[test]
    fn finished_downloads_offer_what_is_left_to_do() {
        let done = |name: &str| info(1, name, DownloadState::Completed, 5, Some(5));
        assert_eq!(on(&done("photos.tar.GZ")), Some(Advice::Unpack));
        assert_eq!(on(&done("report.docx")), None);
        assert_eq!(on(&done("films.rar")), None);
        assert_eq!(on(&DownloadInfo { unpacked: Some("/tmp/a".into()), ..done("a.zip") }), None);
        assert_eq!(on(&DownloadInfo { error: Some("Not unpacked".into()), ..done("a.zip") }), None);
        assert_eq!(on(&DownloadInfo { is_page: true, ..done("watch") }), Some(Advice::LookForVideo));
        assert_eq!(on(&info(1, "a", DownloadState::Downloading, 5, None)), None);
        assert_eq!(on(&info(1, "a", DownloadState::Queued, 5, None)), None);
    }
}
