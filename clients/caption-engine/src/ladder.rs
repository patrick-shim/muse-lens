//! What is tried next for a photo whose captions were refused, and when it ends. Pure: the
//! programs on every system keep the history and ask here, so they all give up alike.
use crate::settings::{Provider, Recipe};

/// Failures that say nothing about the text, such as a lost connection, before a rest.
const TRIES: i64 = 3;
const DAY: i64 = 86_400;

/// What became of one recipe of one model for one photo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Past {
    /// Its answer was no caption. The same question gives much the same answer again.
    Refused,
    /// It did not get as far as an answer. `due`: not before. `sent`: the photo may have
    /// arrived, so a hosted service may have been paid.
    Failed { tries: i64, due: i64, sent: bool },
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Next {
    Write(Recipe),
    /// Try again after a while.
    Later,
    /// It failed several times, so it is tried only once a day.
    Rest,
    /// Every recipe was refused. Another model may still write it.
    Never,
}
impl Next {
    /// Nothing more comes of this model soon.
    pub fn is_over(self) -> bool {
        matches!(self, Self::Rest | Self::Never)
    }
}

/// The step for one model, from what is known of its recipes.
pub fn next(provider: Provider, past: impl Fn(Recipe) -> Option<Past>, now: i64) -> Next {
    // The later ones ask for less and answer in a fixed form. Only Ollama knows them, and a
    // hosted service is paid for every answer, so it is asked once.
    let recipes: &[Recipe] = match provider {
        Provider::Ollama => &[Recipe::Original, Recipe::Compact, Recipe::Pair],
        _ => &[Recipe::Original],
    };
    for recipe in recipes {
        match past(*recipe) {
            Some(Past::Refused) => {}
            Some(Past::Failed { sent: true, .. }) if provider != Provider::Ollama => {}
            Some(Past::Failed { tries, due, .. }) if tries >= TRIES && now < due + DAY => {
                return Next::Rest;
            }
            Some(Past::Failed { due, .. }) if now < due => return Next::Later,
            _ => return Next::Write(*recipe),
        }
    }
    Next::Never
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_recipe_gives_way_to_the_next_until_none_is_left() {
        let mut refused = Vec::new();
        for recipe in [Recipe::Original, Recipe::Compact, Recipe::Pair] {
            let past = |r| refused.contains(&r).then_some(Past::Refused);
            assert_eq!(next(Provider::Ollama, past, 0), Next::Write(recipe));
            refused.push(recipe);
        }
        let past = |r| refused.contains(&r).then_some(Past::Refused);
        assert_eq!(next(Provider::Ollama, past, i64::MAX), Next::Never);
        // A hosted service has only the first one.
        let past = |r| (r == Recipe::Original).then_some(Past::Refused);
        assert_eq!(next(Provider::Foundry, past, 0), Next::Never);
        assert_eq!(
            next(Provider::Foundry, |_| None, 0),
            Next::Write(Recipe::Original)
        );
    }
    #[test]
    fn a_failure_waits_and_later_rests_but_never_ends_it() {
        let at = |tries, now| {
            next(
                Provider::Ollama,
                |_| {
                    Some(Past::Failed {
                        tries,
                        due: 420,
                        sent: true,
                    })
                },
                now,
            )
        };
        assert_eq!(at(1, 419), Next::Later);
        assert_eq!(at(1, 420), Next::Write(Recipe::Original));
        for tries in [3, 9] {
            assert_eq!(at(tries, 420), Next::Rest);
            assert_eq!(at(tries, 420 + DAY), Next::Write(Recipe::Original));
        }
        // What was paid for is not asked again.
        let hosted = |sent, now| {
            let failed = |_| {
                Some(Past::Failed {
                    tries: 1,
                    due: 420,
                    sent,
                })
            };
            next(Provider::OpenAiCompatible, failed, now)
        };
        assert_eq!(hosted(true, DAY), Next::Never);
        assert_eq!(hosted(false, 419), Next::Later);
        assert_eq!(hosted(false, 420), Next::Write(Recipe::Original));
    }
}
