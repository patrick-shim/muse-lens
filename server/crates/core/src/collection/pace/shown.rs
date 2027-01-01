//! What the pace tells the apps and the screens.
use super::*;
use crate::contracts::{
    Timestamp,
    pace::{ListsAhead, PaceAnswer, PaceWait},
    web::{self, HoursState, SpeedOffer, SpeedState},
};
use chrono::DateTime;

impl PaceAnswer {
    pub fn new(allowance: Allowance, wanted: Wanted, now: i64) -> Self {
        let rest = allowance.rest_at.map(|at| at - now);
        Self {
            granted: allowance.granted,
            wait: allowance.wait.map(|wait| PaceWait {
                reason: wait.reason,
                seconds: wait.until.map(|until| until - now),
                until: wait
                    .until
                    .and_then(|until| DateTime::from_timestamp(until, 0))
                    .map(Timestamp::from),
            }),
            use_within_seconds: rest
                .filter(|_| matches!(wanted, Wanted::Action | Wanted::List))
                .map(|rest| rest.min(PERMIT_SECONDS)),
            rest_in_seconds: rest,
            factor: allowance.factor,
            change: allowance.change,
            round: allowance.round,
            lists_ahead: None,
            keeps_long_lists: None,
        }
    }
    /// For an app that asks before it begins a long list.
    pub fn with_lists_ahead(mut self, ahead: Vec<ListsAhead>) -> Self {
        self.lists_ahead = Some(ahead);
        self.keeps_long_lists = Some(true);
        self
    }
}
impl SpeedState {
    pub fn new(speed: Speed, hours: HoursState, logins: Logins) -> Self {
        let time = |at| chrono::DateTime::from_timestamp(at, 0).map(Timestamp::from);
        let offers = Speed::ALL.map(|speed| SpeedOffer {
            speed,
            minutes_for_100_posts: speed.stage().minutes_for_100_posts,
            posts_a_day: speed.posts_a_day(),
        });
        Self {
            speed,
            offers: offers.into(),
            hours,
            used: logins.used,
            lowered: logins.lowered,
            developing: logins.developing,
            posts_from: logins.posts_from.and_then(|(from, _)| time(from)),
            posts_limit: logins.posts_from.and_then(|(_, limit)| limit),
            refused_until: logins.refused_until.and_then(time),
            counted: Some(web::Counted {
                posts: logins.counted.opened.posts,
                lists: logins.counted.opened.lists,
                most_posts: logins.counted.posts,
                since: logins.counted.from.and_then(time),
            }),
        }
    }
}
