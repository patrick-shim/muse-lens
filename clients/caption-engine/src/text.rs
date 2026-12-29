//! Rules an answer must meet before it is stored as a caption.
use crate::failure::{Failure, Result};
use serde::Deserialize;

pub(crate) fn clean(s: &str, limit: usize) -> bool {
    !s.is_empty() && s.len() <= limit && s.trim() == s && !s.chars().any(char::is_control)
}
/// Differences of form that change no meaning are put right instead of refused.
fn tidy(raw: &str) -> String {
    let lines: Vec<_> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    // Whole sentences on several lines are one paragraph. Headings and lists are not.
    if lines.iter().rev().skip(1).any(|line| !line.ends_with('.')) {
        return raw.trim().to_owned();
    }
    let mut text = String::with_capacity(raw.len());
    for c in lines
        .join(" ")
        .chars()
        // Without lines they only stress a word.
        .filter(|c| !matches!(c, '*' | '`'))
    {
        text.push(match c {
            '‘' | '’' => '\'',
            '–' | '—' => '-',
            c if c.is_whitespace() => ' ',
            c => plain(c),
        });
    }
    text.split(' ')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
/// The letter without its accent, as in "cafe".
fn plain(c: char) -> char {
    let small = match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        _ => return c,
    };
    if c.is_uppercase() {
        small.to_ascii_uppercase()
    } else {
        small
    }
}
/// A sentence begins with a capital letter, and a count at the beginning is spelled out.
fn begin(mut text: String) -> String {
    const COUNTS: [&str; 9] = [
        "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
    ];
    if let [count @ b'1'..=b'9', b' ', ..] = text.as_bytes() {
        let word = COUNTS[usize::from(count - b'1')];
        text.replace_range(..1, word);
    }
    if !text.starts_with(|c: char| c.is_ascii_lowercase()) {
        return text;
    }
    // One that ignores capital letters does so in every sentence.
    let mut first = true;
    text.split_inclusive(". ")
        .map(|sentence| {
            let mut sentence = sentence.to_owned();
            if std::mem::take(&mut first) || !sentence.contains(|c: char| c.is_ascii_uppercase()) {
                // Another kind of letter is refused later.
                if let Some(letter) = sentence.get_mut(..1) {
                    letter.make_ascii_uppercase();
                }
            }
            sentence
        })
        .collect()
}
/// Only the automatic archive path. The entire answer has to pass, including any trailing
/// refusal, duplicate sentence or unfinished thought.
pub fn training_text(raw: &str) -> Result<String> {
    let whole = one_text(raw)?;
    // After a line that is a caption by itself there often follows a remark about it.
    let mut lines = raw.trim().lines();
    match lines.next() {
        Some(first) if lines.next().is_some() => Ok(one_text(first).unwrap_or(whole)),
        _ => Ok(whole),
    }
}
fn one_text(raw: &str) -> Result<String> {
    let text = tidy(raw);
    let body = match text.get(..8) {
        Some(label) if label.eq_ignore_ascii_case("caption:") => text[8..].trim_start(),
        _ => &text,
    };
    let body = body
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| body.strip_prefix('“').and_then(|s| s.strip_suffix('”')))
        .unwrap_or(body);
    let mut normalized = body.to_owned();
    for prefix in [
        "This image shows ",
        "The image shows ",
        "This photo shows ",
        "The photograph shows ",
    ] {
        if body
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        {
            let subject = &body[prefix.len()..];
            let lower = subject.to_ascii_lowercase();
            // "shows people ..." is ambiguous. Only unwrap conventional
            // article/count openings, never a partial or uncertain lead-in.
            if ["a ", "an ", "the ", "one ", "two ", "three "]
                .iter()
                .any(|s| lower.starts_with(s))
            {
                normalized = subject.to_owned();
            }
            break;
        }
    }
    let normalized = begin(normalized);
    let text = normalized.as_str();
    let fitted = muselens_core::captions::training::fit_caption(text).ok_or_else(|| {
        let words = text.split_whitespace().count();
        let cause = if !text.is_ascii() {
            "format_charset"
        } else if !text.ends_with('.') {
            "format_missing_period"
        } else if text.ends_with("..") {
            "format_repeated_period"
        } else if words < 20 {
            "format_short"
        } else if words > 60 {
            "format_long"
        } else if !text.starts_with(|c: char| c.is_ascii_uppercase()) {
            "format_initial"
        } else if text.contains([
            '#', '@', '*', '<', '>', '[', ']', '{', '}', '\x60', '"', '|', '_',
        ]) {
            "format_markup"
        } else if muselens_core::captions::clip::tokens(text) > 65 {
            "format_tokens"
        } else {
            let lower = text.to_ascii_lowercase();
            let mut seen = std::collections::HashSet::new();
            if lower
                .trim_end_matches('.')
                .split(". ")
                .any(|s| !seen.insert(s))
            {
                "format_repeat"
            } else {
                "format_prose"
            }
        };
        Failure::InvalidCaption(cause)
    })?;
    Ok(fitted.to_owned())
}

pub(crate) fn paired_caption(raw: &str) -> Result<String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Pair {
        subject: String,
        setting: String,
    }
    let pair: Pair =
        serde_json::from_str(raw).map_err(|_| Failure::InvalidCaption("format_pair"))?;
    let sentence = |s: &str| -> Result<String> {
        let mut s = s.trim_matches(' ').to_owned();
        if !s.ends_with('.')
            || s.matches('.').count() != 1
            || !clean(&s, 1024)
            || !s.starts_with(|c: char| c.is_ascii_alphabetic())
        {
            return Err(Failure::InvalidCaption("format_sentence"));
        }
        s[..1].make_ascii_uppercase();
        // Both fields must stand on their own. Never cut off one field.
        let lower = s.to_ascii_lowercase();
        if [
            "i ",
            "sorry",
            "as an ",
            "this image",
            "the image",
            "the photograph",
            "this photo",
            "here is",
            "here's",
            "caption:",
        ]
        .iter()
        .any(|p| lower.starts_with(p))
        {
            return Err(Failure::InvalidCaption("format_pair"));
        }
        Ok(s)
    };
    let text = format!("{} {}", sentence(&pair.subject)?, sentence(&pair.setting)?);
    if !muselens_core::captions::training::valid(&text) {
        return Err(Failure::InvalidCaption("format_pair"));
    }
    Ok(text)
}
