//! Posts that need the list of their profile to be opened, and were not taken: no more of it could be
//! read, or the page that it led to was refused.
//! It has a file of its own, as an earlier version reads no journal with more. Losing it costs one
//! opened page for each post, so nothing depends on it.
use super::{Journal, MOST_ASKED};
use crate::{app::bootstrap, base::error::Result};
use std::{collections::BTreeSet, fs};

const ONLY_IN_LIST: &str = "only-in-list.txt";

impl Journal {
    /// A run opens these after the others. When the first one meets the limit of the list again, it
    /// leaves the rest closed.
    pub(crate) fn only_in_list(&self) -> BTreeSet<String> {
        self.lines_in_list().into_iter().collect()
    }
    pub(crate) fn keep_only_in_list(&self, shortcode: &str) -> Result<()> {
        let mut lines = self.lines_in_list();
        if lines.iter().any(|line| line == shortcode) {
            return Ok(());
        }
        lines.push(shortcode.to_owned());
        let kept = lines[lines.len().saturating_sub(MOST_ASKED)..].join("\n");
        let path = self.path.with_file_name(ONLY_IN_LIST);
        bootstrap::atomic_private(&path, kept.as_bytes(), true)
    }
    fn lines_in_list(&self) -> Vec<String> {
        let text = fs::read_to_string(self.path.with_file_name(ONLY_IN_LIST)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}
