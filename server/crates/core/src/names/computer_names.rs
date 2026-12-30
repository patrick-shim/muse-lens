//! The name of a computer, as its owner sees it.
use crate::base::limits::COMPUTER_NAME_CHARS;
use regex::Regex;
use std::sync::LazyLock;

/// Control, direction and other invisible characters.
static HIDDEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}]").expect("constant Unicode categories"));

fn shortened(name: &str, chars: usize) -> String {
    let name: String = name.trim().chars().take(chars).collect();
    name.trim_end().to_owned()
}
/// Earlier apps called every computer like this, which is another one for whoever else reads it.
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(This (Windows PC|PC|Mac|computer)|Instagram Chromium client)( \d+)?$")
        .expect("constant names of earlier apps")
});
/// It says nothing about which computer it is.
pub fn is_placeholder(name: &str) -> bool {
    PLACEHOLDER.is_match(name.trim())
}

/// An untrusted name for the screen: no control or direction characters, single spaces
/// and at most 64 characters. Empty when nothing readable is left.
pub fn shown_name(name: &str) -> String {
    let spaced = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    // A line break is a space first, and what was hidden may have stood between two spaces.
    let name = spaced(name);
    let readable = spaced(&HIDDEN.replace_all(&name, ""));
    shortened(&readable, COMPUTER_NAME_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_names_that_earlier_apps_gave_are_placeholders() {
        for name in [
            "This Windows PC",
            "This Mac 2",
            "this computer",
            "Instagram Chromium client",
        ] {
            assert!(is_placeholder(name), "{name}");
        }
        for name in ["DEMO-PC", "This Mac is mine", "Mac", ""] {
            assert!(!is_placeholder(name), "{name}");
        }
    }
}
