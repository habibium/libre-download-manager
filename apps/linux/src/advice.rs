//! What helps against an error. The engine describes the reason in words fit for the user, so this
//! looks for the words that decide what to do next.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Retry,
    /// Forgets what has arrived so far.
    StartOver,
    ChooseFolder,
    FreeSpace,
    /// The browser signs in or finds the new address, and hands the download over again.
    OpenPage,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Self::Retry => "Retry",
            Self::StartOver => "Start Over",
            Self::ChooseFolder => "Choose Another Folder…",
            Self::FreeSpace => "Free Up Space",
            Self::OpenPage => "Open in Browser",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Retry | Self::StartOver => "view-refresh-symbolic",
            Self::ChooseFolder => "folder-open-symbolic",
            Self::FreeSpace => "drive-harddisk-symbolic",
            Self::OpenPage => "web-browser-symbolic",
        }
    }

    pub fn action(self) -> &'static str {
        match self {
            Self::Retry => "win.resume",
            Self::StartOver => "win.start-over",
            Self::ChooseFolder => "win.choose-folder",
            Self::FreeSpace => "win.free-space",
            Self::OpenPage => "win.open-page",
        }
    }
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
const GONE: Advice = Advice {
    hint: "The file has moved or no longer exists. Its page may have a new link.",
    steps: &[Step::OpenPage, Step::Retry],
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

pub fn on(error: &str) -> Advice {
    let error = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| error.contains(word));
    match status(&error) {
        Some(401 | 403 | 407) => return SIGN_IN,
        Some(404 | 410) => return GONE,
        Some(429 | 500..=599) => return BUSY,
        _ => {}
    }
    if has(&["nobody who"]) {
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
            ("something new", Step::Retry),
        ] {
            assert_eq!(first(error), step, "{error}");
        }
        assert_eq!(on("nobody who has this file is online right now"), NOBODY_ONLINE);
        assert_eq!(on("the torrent file is gone, add it once more"), TORRENT_GONE);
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
        ] {
            assert!(!advice.steps.is_empty() && !advice.hint.is_empty());
        }
    }
}
