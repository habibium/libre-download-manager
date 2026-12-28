//! Languages of subtitles, for the settings. A page names its own.

pub const LANGUAGES: [(&str, &str); 48] = [
    ("ar", "Arabic"),
    ("bn", "Bangla"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("zh-Hans", "Chinese (Simplified)"),
    ("zh-Hant", "Chinese (Traditional)"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("et", "Estonian"),
    ("fil", "Filipino"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("gu", "Gujarati"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("ms", "Malay"),
    ("ml", "Malayalam"),
    ("mr", "Marathi"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("pa", "Punjabi"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("sk", "Slovak"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("ta", "Tamil"),
    ("te", "Telugu"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
];

pub fn language_name(code: &str) -> &str {
    LANGUAGES.iter().find(|(known, _)| *known == code).map_or(code, |(_, name)| name)
}

/// Whether a language of a page is one that the settings ask for: `en` also means `en-GB`.
pub fn is_wanted(offered: &str, wanted: &[String]) -> bool {
    wanted.iter().any(|wanted| {
        offered
            .strip_prefix(wanted.as_str())
            .is_some_and(|rest| !wanted.is_empty() && (rest.is_empty() || rest.starts_with('-')))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_names_and_an_order() {
        assert_eq!(language_name("bn"), "Bangla");
        assert_eq!(language_name("tlh"), "tlh");
        assert!(LANGUAGES.is_sorted_by_key(|(_, name)| *name));
    }

    #[test]
    fn a_language_includes_its_variants() {
        let wanted = ["en".to_owned(), String::new()];
        assert!(is_wanted("en", &wanted) && is_wanted("en-GB", &wanted));
        assert!(!is_wanted("enm", &wanted) && !is_wanted("de", &wanted));
    }
}
