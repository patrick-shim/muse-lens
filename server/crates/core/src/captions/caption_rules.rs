//! What the owner may write as a caption. Which caption a photo shows, and which one a job may
//! write, is decided in the database, by `postgres/sql/compact/captions.sql`.
use crate::base::limits::OWNER_CAPTION_BYTES;

/// Text the owner wrote, with line breaks. Its length in tokens never blocks saving.
pub fn owner_text_is_valid(text: &str) -> bool {
    text.len() <= OWNER_CAPTION_BYTES
        && !text.trim().is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_bounds() {
        for text in ["비", "first\nsecond\r\n\tthird", &"a".repeat(65_536)] {
            assert!(owner_text_is_valid(text));
        }
        for text in ["", " \n ", "a\0b", "a\u{7}b", &"a".repeat(65_537)] {
            assert!(!owner_text_is_valid(text));
        }
    }
}
