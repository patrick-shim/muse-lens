//! What the connected computers say of themselves, and what they are asked to do. It is about now
//! only, so it is kept in memory and nowhere else: after a start of the server it is known again
//! with the next word of each computer. An order reaches a computer whose app is open, which does
//! it as if somebody had pressed it there, with the same limits.
use crate::{
    Error, Result,
    base::refusals::Refusal,
    contracts::orders::{
        ComputerOrder, ComputerSaid, GivenOrder, LastOrder, OrderEnded, OrderState, SaidWork,
        SayState,
    },
};
use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard, PoisonError},
};
use uuid::Uuid;

/// A computer speaks three times a minute. After so long its last word says nothing of now.
const HOLDS: TimeDelta = TimeDelta::seconds(60);
/// An order that nobody took by then is not done later, when nobody expects it any more.
const WAITS: TimeDelta = TimeDelta::seconds(90);
/// So long the owner sees what became of it.
const SHOWN: TimeDelta = TimeDelta::minutes(5);
const LONGEST: usize = 120;
const MOST: usize = 8;

/// What the processes of the server tell each other, so that each has the whole board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    Said(Uuid, ComputerSaid),
    Asked(Uuid, GivenOrder),
    Ended(Uuid, OrderEnded),
}

struct Asked {
    given: GivenOrder,
    at: DateTime<Utc>,
    ended: Option<OrderEnded>,
}
#[derive(Default)]
struct Known {
    said: Option<(DateTime<Utc>, ComputerSaid)>,
    asked: Option<Asked>,
}

#[derive(Default)]
pub struct Board(Mutex<BTreeMap<Uuid, Known>>);

impl Board {
    fn all(&self) -> MutexGuard<'_, BTreeMap<Uuid, Known>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// The same news may come twice: from this process itself, and from the database.
    pub fn hear(&self, news: News, now: DateTime<Utc>) {
        let mut all = self.all();
        match news {
            News::Said(computer, said) => {
                all.entry(computer).or_default().said = Some((now, said));
            }
            News::Asked(computer, given) => {
                let known = all.entry(computer).or_default();
                if known.asked.as_ref().is_none_or(|last| last.given != given) {
                    known.asked = Some(Asked {
                        given,
                        at: now,
                        ended: None,
                    });
                }
            }
            News::Ended(computer, ended) => {
                if let Some(asked) = all.get_mut(&computer).and_then(|one| one.asked.as_mut())
                    && asked.given.id == ended.id
                {
                    asked.ended.get_or_insert(ended);
                }
            }
        }
        all.retain(|_, one| {
            one.said.as_ref().is_some_and(|(at, _)| now - *at < HOLDS)
                || one.asked.as_ref().is_some_and(|last| now - last.at < SHOWN)
        });
    }
    /// What it said lately.
    pub fn said(&self, computer: Uuid, now: DateTime<Utc>) -> Option<ComputerSaid> {
        let all = self.all();
        let (at, said) = all.get(&computer)?.said.as_ref()?;
        (now - *at < HOLDS).then(|| said.clone())
    }
    /// The order that it has not answered yet.
    pub fn waiting(&self, computer: Uuid, now: DateTime<Utc>) -> Option<GivenOrder> {
        let all = self.all();
        let asked = all.get(&computer)?.asked.as_ref()?;
        (asked.ended.is_none() && now - asked.at < WAITS).then(|| asked.given.clone())
    }
    pub fn last(&self, computer: Uuid, now: DateTime<Utc>) -> Option<LastOrder> {
        let all = self.all();
        let asked = all.get(&computer)?.asked.as_ref()?;
        let state = match &asked.ended {
            Some(ended) if ended.done => OrderState::Done,
            Some(_) => OrderState::Refused,
            None if now - asked.at < WAITS => OrderState::Waiting,
            None => OrderState::Unheard,
        };
        (now - asked.at < SHOWN).then(|| LastOrder {
            order: asked.given.order,
            state,
            at: asked.at.into(),
            words: asked.ended.as_ref().and_then(|ended| ended.words.clone()),
        })
    }
    /// Another one as soon as a screen shows something else.
    pub fn mark(&self, now: DateTime<Utc>) -> String {
        let all = self.all();
        let words = all.iter().filter_map(|(computer, one)| {
            let (at, said) = one.said.as_ref()?;
            let far = said.work.as_ref().and_then(|work| work.post);
            (now - *at < HOLDS).then(|| format!("{computer}:{}:{far:?}", said.words))
        });
        words.collect::<Vec<_>>().join("|")
    }
    /// Whether that computer takes this order now.
    ///
    /// # Errors
    /// Its app is closed or from before orders, or there is nothing to do for this one.
    pub fn takes(&self, computer: Uuid, order: ComputerOrder, now: DateTime<Utc>) -> Result<()> {
        let said = self.said(computer, now).ok_or_else(|| {
            Error::refused(
                Refusal::ComputerAway,
                "That computer was not heard of in the last minute.",
            )
        })?;
        if said.takes.contains(&order) {
            return Ok(());
        }
        Err(Error::refused(
            Refusal::OrderNotNow,
            "That computer has nothing to do for this order now.",
        ))
    }
}

/// What a computer says, when it can be shown as it is.
///
/// # Errors
/// The words are empty, too long or hold signs that are none, or the posts are more than all.
pub fn news_of(computer: Uuid, said: SayState) -> Result<Vec<News>> {
    let plain = |words: &str| {
        words.chars().count() <= LONGEST
            && !words.trim().is_empty()
            && !words.contains(char::is_control)
    };
    let ended = said.ended.as_ref().and_then(|ended| ended.words.as_deref());
    let counted = |work: &SaidWork| plain(&work.username) && work.post <= work.posts;
    if !plain(&said.words)
        || !ended.is_none_or(plain)
        || said.takes.len() > MOST
        || !said.work.as_ref().is_none_or(counted)
    {
        return Err(Error::invalid("The state of the computer cannot be shown."));
    }
    let mut news = vec![News::Said(
        computer,
        ComputerSaid {
            stands: said.stands,
            words: said.words,
            takes: said.takes,
            work: said.work,
        },
    )];
    news.extend(said.ended.map(|ended| News::Ended(computer, ended)));
    Ok(news)
}

/// Who asks another computer for something.
#[derive(Debug, Clone, Copy)]
pub enum Asker<'a> {
    Owner(&'a str),
    Computer(Uuid),
}

/// The board as the screens and the apps reach it.
#[async_trait]
pub trait ComputerBoard: Send + Sync {
    /// What `computer` says of itself. The answer is what it is asked to do.
    async fn say(&self, computer: Uuid, said: SayState) -> Result<Option<GivenOrder>>;
    async fn order(
        &self,
        computer: Uuid,
        request: Uuid,
        order: ComputerOrder,
        asker: Asker<'_>,
    ) -> Result<()>;
    fn said(&self, computer: Uuid) -> Option<ComputerSaid>;
    fn last_order(&self, computer: Uuid) -> Option<LastOrder>;
    fn mark(&self) -> String;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::orders::ComputerStands;

    fn says(takes: &[ComputerOrder], ended: Option<OrderEnded>) -> SayState {
        SayState {
            stands: ComputerStands::Working,
            words: "받는 중".into(),
            takes: takes.to_vec(),
            work: None,
            ended,
        }
    }
    fn tell(board: &Board, computer: Uuid, said: SayState, now: DateTime<Utc>) {
        for news in news_of(computer, said).unwrap() {
            board.hear(news, now);
        }
    }

    #[test]
    fn an_order_comes_until_it_is_answered_and_only_once_counts() {
        let (board, mac, start) = (Board::default(), Uuid::new_v4(), Utc::now());
        let at = |seconds| start + TimeDelta::seconds(seconds);
        let code = |order| board.takes(mac, order, at(1)).unwrap_err().code;
        assert_eq!(code(ComputerOrder::Pause), "computer_away");
        tell(&board, mac, says(&[ComputerOrder::Pause], None), start);
        assert_eq!(code(ComputerOrder::Resume), "order_not_now");
        board.takes(mac, ComputerOrder::Pause, at(1)).unwrap();

        let given = GivenOrder {
            id: Uuid::new_v4(),
            order: ComputerOrder::Pause,
        };
        board.hear(News::Asked(mac, given.clone()), at(1));
        for seconds in [2, 20] {
            // The process that took it hears it from the database once more.
            board.hear(News::Asked(mac, given.clone()), at(seconds));
            assert_eq!(board.waiting(mac, at(seconds)), Some(given.clone()));
        }
        assert_eq!(board.last(mac, at(20)).unwrap().state, OrderState::Waiting);
        let ended = OrderEnded {
            id: given.id,
            done: true,
            words: None,
        };
        tell(&board, mac, says(&[], Some(ended.clone())), at(21));
        assert_eq!(board.waiting(mac, at(21)), None);
        assert_eq!(board.last(mac, at(21)).unwrap().state, OrderState::Done);
        // The answer to an order before does not end the present one.
        let next = GivenOrder {
            id: Uuid::new_v4(),
            order: ComputerOrder::Resume,
        };
        board.hear(News::Asked(mac, next.clone()), at(30));
        board.hear(News::Ended(mac, ended), at(31));
        assert_eq!(board.waiting(mac, at(31)), Some(next));
    }

    #[test]
    fn nothing_old_is_shown_or_done() {
        let (board, mac, start) = (Board::default(), Uuid::new_v4(), Utc::now());
        let at = |seconds| start + TimeDelta::seconds(seconds);
        tell(&board, mac, says(&[ComputerOrder::Pause], None), start);
        assert!(board.said(mac, at(59)).is_some());
        assert!(board.said(mac, at(60)).is_none());
        let given = GivenOrder {
            id: Uuid::new_v4(),
            order: ComputerOrder::Pause,
        };
        board.hear(News::Asked(mac, given), start);
        assert!(
            board.waiting(mac, at(90)).is_none(),
            "nobody expects it now"
        );
        assert_eq!(board.last(mac, at(90)).unwrap().state, OrderState::Unheard);
        assert!(board.last(mac, at(300)).is_none());
        // And nothing is kept of a computer that was not heard of again.
        tell(&board, Uuid::new_v4(), says(&[], None), at(301));
        assert_eq!(board.all().len(), 1);
    }

    #[test]
    fn words_that_cannot_be_shown_are_refused() {
        for words in ["", "  ", "a\nb", &"가".repeat(LONGEST + 1)] {
            let said = SayState {
                words: words.into(),
                ..says(&[], None)
            };
            assert!(news_of(Uuid::new_v4(), said).is_err());
        }
        for (username, post, posts, shown) in [
            ("fixture", Some(20), Some(444), true),
            ("fixture", None, None, true),
            ("fixture", Some(445), Some(444), false),
            ("fixture", Some(1), None, false),
            ("", Some(1), Some(2), false),
        ] {
            let work = SaidWork {
                username: username.into(),
                post,
                posts,
            };
            let said = SayState {
                work: Some(work),
                ..says(&[], None)
            };
            assert_eq!(news_of(Uuid::new_v4(), said).is_ok(), shown, "{post:?}");
        }
    }
}
