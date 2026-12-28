//! What helps against an error. The engine describes the reason in words fit for the user, so this
//! looks for the words that decide what to do next.

use ldm_ipc::types::{DownloadInfo, Kind};

use crate::links::is_page;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Retry,
    /// Forgets what has arrived so far.
    StartOver,
    ChooseFolder,
    FreeSpace,
    /// The browser signs in or finds the new address, and hands the download over again.
    OpenPage,
    /// The next click on the download in the browser renews this one.
    GetNewLink,
    EnterNewLink,
    SaveLogin,
    ProxySettings,
    VideoSettings,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Self::Retry => "Retry",
            Self::StartOver => "Start Over",
            Self::ChooseFolder => "Choose Another Folder…",
            Self::FreeSpace => "Free Up Space",
            Self::OpenPage => "Open in Browser",
            Self::GetNewLink => "Get New Link",
            Self::EnterNewLink => "Enter New Link…",
            Self::SaveLogin => "Enter Login…",
            Self::ProxySettings => "Proxy Settings…",
            Self::VideoSettings => "Programs for Videos…",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Retry | Self::StartOver => "view-refresh-symbolic",
            Self::ChooseFolder => "folder-open-symbolic",
            Self::FreeSpace => "drive-harddisk-symbolic",
            Self::OpenPage | Self::GetNewLink => "web-browser-symbolic",
            Self::EnterNewLink => "insert-link-symbolic",
            Self::SaveLogin => "dialog-password-symbolic",
            Self::ProxySettings => "network-server-symbolic",
            Self::VideoSettings => "video-x-generic-symbolic",
        }
    }

    pub fn action(self) -> &'static str {
        match self {
            Self::Retry => "win.resume",
            Self::StartOver => "win.start-over",
            Self::ChooseFolder => "win.choose-folder",
            Self::FreeSpace => "win.free-space",
            Self::OpenPage => "win.open-page",
            Self::GetNewLink => "win.get-new-link",
            Self::EnterNewLink => "win.enter-new-link",
            Self::SaveLogin => "win.save-login",
            Self::ProxySettings => "win.proxy-settings",
            Self::VideoSettings => "win.video-settings",
        }
    }

    fn is_possible(self, info: &DownloadInfo) -> bool {
        match self {
            Self::OpenPage => page_of(info).is_some(),
            Self::GetNewLink => info.page.as_deref().is_some_and(is_page),
            // A video or torrent is found again by its address.
            Self::EnterNewLink => info.kind == Kind::Http,
            _ => true,
        }
    }
}

/// What a browser can show for this download.
pub fn page_of(info: &DownloadInfo) -> Option<&str> {
    let page = info.page.as_deref().filter(|page| is_page(page));
    page.or(Some(info.url.as_str()).filter(|url| is_page(url)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Advice {
    pub hint: &'static str,
    /// The most helpful one first.
    pub steps: &'static [Step],
}

const SIGN_IN: Advice = Advice {
    hint: "The page may want you to sign in again. Do that in the browser and start the download there.",
    steps: &[Step::OpenPage, Step::Retry],
};
const EXPIRED: Advice = Advice {
    hint: "Click the download on its page once more, and it goes on from where it was.",
    steps: &[Step::GetNewLink, Step::EnterNewLink, Step::Retry],
};
const LOGIN: Advice = Advice {
    hint: "The server asks for a login, which is kept for all files from there.",
    steps: &[Step::SaveLogin, Step::OpenPage, Step::Retry],
};
const PROXY: Advice = Advice {
    hint: "Everything goes through this proxy. Its address or login may be wrong.",
    steps: &[Step::ProxySettings, Step::Retry],
};
const VIDEO_LOGIN: Advice = Advice {
    hint: "Log in on the site in your browser, and add the video from there.",
    steps: &[Step::OpenPage, Step::Retry],
};
const VIDEO_PROGRAMS: Advice = Advice {
    hint: "Sites change often. Newer programs for videos may help.",
    steps: &[Step::VideoSettings, Step::Retry],
};
const NO_VIDEO: Advice = Advice {
    hint: "Another try does not change that. Look at the page in the browser.",
    steps: &[Step::OpenPage, Step::Retry],
};
const GONE: Advice = Advice {
    hint: "The file has moved or no longer exists. Its page may have a new link.",
    steps: &[Step::OpenPage, Step::EnterNewLink, Step::Retry],
};
const BUSY: Advice =
    Advice { hint: "The server has a problem of its own. Try again later.", steps: &[Step::Retry] };
const NO_SPACE: Advice = Advice {
    hint: "The drive is full. What has arrived so far is kept.",
    steps: &[Step::FreeSpace, Step::ChooseFolder, Step::Retry],
};
const NO_ACCESS: Advice =
    Advice { hint: "The app cannot save files in this folder.", steps: &[Step::ChooseFolder, Step::Retry] };
const NO_FOLDER: Advice = Advice {
    hint: "Its drive may not be connected. What has arrived so far is kept.",
    steps: &[Step::Retry, Step::ChooseFolder],
};
const TOO_LARGE: Advice = Advice {
    hint: "The drive of this folder cannot hold files as large as this one.",
    steps: &[Step::ChooseFolder],
};
const CHANGED: Advice = Advice {
    hint: "The file on the server is not the one that was started, so the download cannot continue.",
    steps: &[Step::StartOver, Step::OpenPage],
};
const DAMAGED: Advice = Advice {
    hint: "The file differs from the published one. It may be damaged or changed. Do not use it.",
    steps: &[Step::StartOver, Step::OpenPage],
};
const UNSAFE: Advice = Advice {
    hint: "The connection may not be private. Look at the page in the browser and check the date of this \
           computer.",
    steps: &[Step::OpenPage, Step::Retry],
};
const NO_CONNECTION: Advice = Advice {
    hint: "Check your internet connection. What has arrived so far is kept.",
    steps: &[Step::Retry, Step::OpenPage],
};
const NOBODY_ONLINE: Advice = Advice {
    hint: "Torrents come from other people who have the file. Leave it in the list and try again at another \
           time of day.",
    steps: &[Step::Retry],
};
const TORRENT_GONE: Advice = Advice {
    hint: "Remove it from the list, then open the torrent file or magnet link again.",
    steps: &[Step::Retry],
};
const UNKNOWN: Advice = Advice { hint: "", steps: &[Step::Retry] };

/// The steps that are possible for this download, with the most helpful one first.
pub fn for_download(info: &DownloadInfo) -> (&'static str, Vec<Step>) {
    let error = info.error.as_deref().unwrap_or_default();
    let advice = match info.kind {
        _ if info.needs_new_link => EXPIRED,
        Kind::Media => on_video(error),
        _ => on(error),
    };
    (advice.hint, advice.steps.iter().copied().filter(|step| step.is_possible(info)).collect())
}

fn on_video(error: &str) -> Advice {
    let text = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["logged in", "log in", "a login", "is private", "have paid"]) {
        VIDEO_LOGIN
    } else if has(&["yt-dlp", "ffmpeg", "programs for videos"]) {
        VIDEO_PROGRAMS
    } else if has(&[
        "(drm)",
        "no video on this page",
        "some countries only",
        "not available any more",
        "a password of its own",
        "not live right now",
        "nothing at this address",
    ]) {
        NO_VIDEO
    } else if has(&["too many requests", "does not answer", "stopped sending", "refused to send"]) {
        BUSY
    } else {
        on(error)
    }
}

fn on(error: &str) -> Advice {
    let error = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| error.contains(word));
    match status(&error) {
        Some(401) => return LOGIN,
        Some(403) => return SIGN_IN,
        Some(407) => return PROXY,
        Some(404 | 410) => return GONE,
        Some(429 | 500..=599) => return BUSY,
        _ => {}
    }
    if has(&["proxy"]) {
        PROXY
    } else if has(&["wants a name and a password", "refuses the name or password"]) {
        LOGIN
    } else if has(&["nobody who"]) {
        NOBODY_ONLINE
    } else if has(&["torrent file is gone"]) {
        TORRENT_GONE
    } else if has(&["checksum", "does not match", "damaged"]) {
        DAMAGED
    } else if has(&["no space left", "disk is full", "quota exceeded", "not enough space"]) {
        NO_SPACE
    } else if has(&["folder is not available"]) {
        NO_FOLDER
    } else if has(&["file too large"]) {
        TOO_LARGE
    } else if has(&[
        "permission denied",
        "no permission",
        "read-only",
        "no such file",
        "not a directory",
        "not permitted",
    ]) {
        NO_ACCESS
    } else if has(&["web page instead"]) {
        SIGN_IN
    } else if has(&["different file", "keeps changing"]) {
        CHANGED
    } else if has(&["certificate"]) {
        UNSAFE
    } else if has(&[
        "cannot find the server",
        "cannot connect",
        "no response",
        "connection lost",
        "does not respond",
    ]) {
        NO_CONNECTION
    } else {
        UNKNOWN
    }
}

/// Without the number that the system gives its errors.
pub fn plain(text: &str) -> String {
    let Some((before, after)) = text.split_once(" (os error ") else { return text.to_owned() };
    match after.split_once(')') {
        Some((number, rest)) if number.chars().all(|c| c.is_ascii_digit()) => format!("{before}{rest}"),
        _ => text.to_owned(),
    }
}

/// From "the server answered 403 Forbidden".
fn status(error: &str) -> Option<u32> {
    let (_, answer) = error.split_once("server answered ")?;
    answer.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(error: &str) -> Step {
        on(error).steps[0]
    }

    #[test]
    fn the_first_step_fits_the_reason() {
        for (error, step) in [
            ("the server answered 401 Unauthorized", Step::SaveLogin),
            ("the server answered 403 Forbidden", Step::OpenPage),
            ("the server answered 404 Not Found", Step::OpenPage),
            ("the server answered 503 Service Unavailable", Step::Retry),
            ("the server returned a web page instead of the file", Step::OpenPage),
            ("the server now offers a different file", Step::StartOver),
            ("No space left on device (os error 28)", Step::FreeSpace),
            ("Permission denied (os error 13)", Step::ChooseFolder),
            ("Read-only file system (os error 30)", Step::ChooseFolder),
            ("the disk is full", Step::FreeSpace),
            ("no permission to write to the download folder", Step::ChooseFolder),
            ("the download folder is not available", Step::Retry),
            ("File too large (os error 27)", Step::ChooseFolder),
            ("the file does not match its SHA-256 checksum", Step::StartOver),
            ("the certificate of a.test has expired", Step::OpenPage),
            ("cannot connect to a.test: Connection refused", Step::Retry),
            ("the server wants a name and a password (530)", Step::SaveLogin),
            ("the server refuses the name or password (530)", Step::SaveLogin),
            ("the proxy refuses the name or password", Step::ProxySettings),
            ("the proxy cannot be reached: Connection refused", Step::ProxySettings),
            ("something new", Step::Retry),
        ] {
            assert_eq!(first(error), step, "{error}");
        }
        assert_eq!(on("nobody who has this file is online right now"), NOBODY_ONLINE);
        assert_eq!(on("the torrent file is gone, add it once more"), TORRENT_GONE);
    }

    #[test]
    fn an_expired_link_is_renewed_where_it_came_from() {
        let mut info = DownloadInfo {
            needs_new_link: true,
            page: Some("https://a.test/files".into()),
            url: "https://cdn.test/x?sig=1".into(),
            error: Some("the server answered 403 Forbidden".into()),
            ..DownloadInfo::default()
        };
        assert_eq!(for_download(&info).1, [Step::GetNewLink, Step::EnterNewLink, Step::Retry]);
        assert_eq!(page_of(&info), Some("https://a.test/files"));
        info.page = Some("javascript:alert(1)".into());
        assert_eq!(for_download(&info).1, [Step::EnterNewLink, Step::Retry]);
        assert_eq!(page_of(&info), Some("https://cdn.test/x?sig=1"));
    }

    #[test]
    fn videos_have_reasons_of_their_own() {
        let first = |error: &str| {
            let info = DownloadInfo {
                kind: Kind::Media,
                url: "https://a.test/watch".into(),
                error: Some(error.into()),
                ..DownloadInfo::default()
            };
            for_download(&info).1[0]
        };
        for (error, step) in [
            ("the site shows this only to users who are logged in", Step::OpenPage),
            ("yt-dlp does not understand this site at the moment", Step::VideoSettings),
            ("the programs for videos are missing", Step::VideoSettings),
            ("this video is protected against copying (DRM)", Step::OpenPage),
            ("the site does not answer", Step::Retry),
            ("the disk is full", Step::FreeSpace),
            ("the proxy does not let this through", Step::ProxySettings),
        ] {
            assert_eq!(first(error), step, "{error}");
        }
    }

    #[test]
    fn numbers_of_the_system_are_left_out() {
        assert_eq!(
            plain("Failed: Permission denied (os error 13) · 5 MB"),
            "Failed: Permission denied · 5 MB"
        );
        assert_eq!(plain("a file (os error log).txt"), "a file (os error log).txt");
        assert_eq!(plain("Paused"), "Paused");
    }

    #[test]
    fn numbers_elsewhere_are_not_mistaken_for_an_answer() {
        assert_eq!(status("cannot connect to 403.test"), None);
        assert_eq!(status("the server answered 451 unavailable"), Some(451));
        assert_eq!(on("cannot connect to 404.test: timed out"), NO_CONNECTION);
    }

    #[test]
    fn every_advice_has_a_next_step() {
        for advice in [
            SIGN_IN,
            GONE,
            BUSY,
            NO_SPACE,
            NO_ACCESS,
            NO_FOLDER,
            TOO_LARGE,
            CHANGED,
            DAMAGED,
            UNSAFE,
            NO_CONNECTION,
            NOBODY_ONLINE,
            TORRENT_GONE,
            EXPIRED,
            LOGIN,
            PROXY,
            VIDEO_LOGIN,
            VIDEO_PROGRAMS,
            NO_VIDEO,
        ] {
            assert!(!advice.steps.is_empty() && !advice.hint.is_empty());
        }
    }
}
