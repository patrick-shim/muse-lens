//! CLIP BPE length for one printable ASCII English caption, excluding BOS/EOS.
//! merges.txt = lines 2..48895 of OpenAI CLIP clip/bpe_simple_vocab_16e6.txt.gz
//! (MIT, see LICENSE). Identical to both SDXL 1.0 merge lists after their header.
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

static RANKS: LazyLock<HashMap<(&str, &str), usize>> = LazyLock::new(|| {
    include_str!("merges.txt")
        .lines()
        .enumerate()
        .map(|(rank, pair)| (pair.split_once(' ').expect("CLIP pair"), rank))
        .collect()
});
static PIECES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"'s|'t|'re|'ve|'m|'ll|'d|[a-z]+|[0-9]|[^\sa-z0-9]+").expect("CLIP pieces")
});

fn length(piece: &str) -> usize {
    let mut symbols: Vec<String> = piece.chars().map(|ch| ch.to_string()).collect();
    symbols.last_mut().expect("nonempty piece").push_str("</w>");
    while let Some(rank) = symbols
        .windows(2)
        .filter_map(|p| RANKS.get(&(p[0].as_str(), p[1].as_str())))
        .min()
        .copied()
    {
        let mut merged = Vec::new();
        let mut it = symbols.into_iter().peekable();
        while let Some(mut first) = it.next() {
            if it
                .peek()
                .is_some_and(|second| RANKS.get(&(first.as_str(), second.as_str())) == Some(&rank))
            {
                first.push_str(&it.next().expect("peeked"));
            }
            merged.push(first);
        }
        symbols = merged;
    }
    symbols.len()
}
/// What a caption may take, so that all of it counts in training.
pub const MOST: u32 = 65;

pub fn tokens(text: &str) -> usize {
    // Printable ASCII maps to itself under CLIP's byte alphabet. Reject HTML
    // entities instead of silently counting a different string after unescaping.
    if !text.is_ascii() || text.contains(['&', '<', '>']) || text.chars().any(char::is_control) {
        return usize::MAX;
    }
    PIECES
        .find_iter(&text.to_ascii_lowercase())
        .map(|m| length(m.as_str()))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clip_boundaries() {
        use sha2::{Digest, Sha256};
        assert_eq!(
            format!("{:x}", Sha256::digest(include_bytes!("merges.txt"))),
            "d308b7377a8ceaa9707a21614fe8c831b9196e197b7aeb69833359362907af02"
        );
        assert_eq!(RANKS.len(), 48894);
        assert_eq!(tokens("A photo of a cat."), 6);
        assert_eq!(tokens("It's 2026."), 7);
        assert_eq!(tokens(&"blue ".repeat(65)), 65);
        assert_eq!(tokens(&"blue ".repeat(66)), 66);
        assert!(tokens("비") > 65);
    }
}
