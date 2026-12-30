//! Why a photo has no caption, although a computer looked at it.
use super::{Line, Tone};

news! {
    /// By the names that the programs which write captions give.
    Unwritten {
        Long "format_long" Warn "The text is too long";
        Tokens "format_tokens" Warn "The text is too long";
        Cut "format_length_limit" Warn "The text was too long and was cut off";
        Short "format_short" Warn "The text is too short";
        Repeat "format_repeat" Warn "It repeats the same sentence";
        Charset "format_charset" Warn "It contains letters that are not English";
        Empty "format_empty" Warn "The model wrote nothing";
        Format "format" Warn "The text does not have the form of a caption";
        Unavailable "unavailable" Warn "The photo could not be read from the NAS";
        Analysis "analysis_error" Warn "Could not check whether the photo shows a person";
        Model "model" Warn "The caption computer did not finish its answer";
        Inference "inference" Warn "The caption computer did not finish its answer";
        Incompatible "incompatible" Warn "The answer of the caption computer could not be read";
        NotSent "not_sent" Warn "The photo could not be sent to the caption computer";
        NotFetched "not_fetched" Warn "The connection was lost while getting the photo from the server";
        Late "late" Warn "Getting the photo takes too long";
        Unconfirmed "unconfirmed" Warn "The server could not save the caption";
        NoPerson "no_person" Ok "The photo shows no person, so no caption is written automatically";
        Waiting "waiting" Ok "Waiting for its turn to get a caption";
        NotReady "not_ready" Warn "The photo file has not been checked yet";
        Unknown "unknown" Warn "The caption could not be written";
    }
}

/// The words for the name of a reason. A newer app may know more of them.
pub fn unwritten(reason: &str) -> &'static str {
    let named = |name: &str| Unwritten::ALL.iter().find(|each| each.name() == name);
    let known = named(reason).or_else(|| reason.starts_with("format").then(|| named("format"))?);
    known.unwrap_or(&Unwritten::Unknown).line().text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_of_a_newer_app_has_words_too() {
        assert_eq!(unwritten("format_short"), "글이 너무 짧습니다");
        assert_eq!(unwritten("format_rhyme"), Unwritten::Format.line().text);
        assert_eq!(unwritten("tired"), Unwritten::Unknown.line().text);
    }
}
