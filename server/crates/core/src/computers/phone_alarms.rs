//! What the owner's phones are notified of: only what does not pass by itself, once it has
//! lasted as long as `situations::parts` says, and not again until it was over for a while.
//! The apps keep the same rule for their own computer.
use crate::{
    Result,
    base::situations::{Minutes, Situation, problem, told_after},
    contracts::{
        phones::Phone,
        web::{Problem, ProblemKind, WaitReason},
    },
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

const MINUTE: i64 = 60;
/// What comes back sooner is still the same matter.
const OVER: i64 = 60 * MINUTE;
/// Between two looks. A server that was off saw nothing of what lies between them.
const MOST: i64 = 2 * MINUTE;

/// What a notification says. No name of a profile is in it, as everybody sees one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    /// A later one with the same tag takes its place on the phone.
    pub tag: String,
    pub title: String,
    pub body: String,
}

/// What the server knows at a moment.
#[derive(Debug, Clone, Copy)]
pub enum Seen<'a> {
    /// The database does not answer, so nothing else is known.
    Away,
    Known {
        problems: &'a [Problem],
        /// Why the work that does not run waits.
        waiting: &'a [WaitReason],
    },
}

struct Cause {
    /// A name that outlives the program.
    key: String,
    after: Minutes,
    title: String,
    body: String,
}

fn of_situation(situation: Situation, key: &str, after: Minutes) -> Cause {
    let words = situation.words();
    Cause {
        key: key.into(),
        after,
        title: words.title.into(),
        body: words.you_can.unwrap_or(words.doing).into(),
    }
}
fn of_problem(found: &Problem) -> Option<Cause> {
    // Only the apps tell these.
    if matches!(
        found.kind,
        ProblemKind::ArchiveCheckFailed | ProblemKind::ChosenLate
    ) {
        return None;
    }
    let words = problem(found.kind);
    Some(Cause {
        key: serde_json::to_value(found.kind).ok()?.as_str()?.to_owned(),
        after: words.told_after?,
        title: words.title.replace("{who}", "").trim().into(),
        body: words.text.replace("{count}", &found.count.to_string()),
    })
}
fn causes(seen: Seen) -> Vec<Cause> {
    match seen {
        Seen::Away => {
            let away = Situation::DatabaseAway;
            let after = told_after(away).unwrap_or_default();
            vec![of_situation(away, DATABASE, after)]
        }
        Seen::Known { problems, waiting } => {
            let mut found: Vec<_> = problems.iter().filter_map(of_problem).collect();
            // Only the owner can sign in, on the computer that collects.
            for (reason, situation, key) in [
                (WaitReason::SignedOut, Situation::SignIn, "sign_in"),
                (WaitReason::Restricted, Situation::CheckScreen, "check"),
            ] {
                if waiting.contains(&reason) {
                    found.push(of_situation(situation, key, 0));
                }
            }
            found
        }
    }
}
const DATABASE: &str = "database";

/// Where a browser takes notifications, as it gave it itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Browser {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}
/// A phone with all that is needed to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reachable {
    pub phone: Phone,
    pub browser: Browser,
}

/// The phones that the owner added, and what was told. It outlasts every restart.
#[async_trait::async_trait]
pub trait PhoneBook: Send + Sync {
    /// The key that signs every notification: the one that is kept, or else `fresh`. With
    /// another one the phones would no longer listen.
    async fn signing_key(&self, fresh: &str) -> Result<String>;
    async fn phones(&self) -> Result<Vec<Reachable>>;
    /// The same browser again only changes.
    async fn add(&self, id: Uuid, name: &str, browser: &Browser, actor: &str) -> Result<()>;
    /// False: it was not there.
    async fn remove(&self, id: Uuid, actor: &str) -> Result<bool>;
    async fn reached(&self, id: Uuid, taken: bool) -> Result<()>;
    async fn told(&self) -> Result<Told>;
    async fn keep(&self, told: &Told) -> Result<()>;
}

/// What was told, and when it was last there. It is kept, so that a restart tells nothing twice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told(BTreeMap<String, i64>);

#[derive(Debug, Default)]
pub struct PhoneAlarms {
    pub told: Told,
    /// How long each cause has lasted while the server looked.
    lasts: BTreeMap<String, i64>,
    looked: Option<i64>,
}
impl PhoneAlarms {
    pub fn new(told: Told) -> Self {
        Self {
            told,
            ..Self::default()
        }
    }
    /// Call now and then. What it gives is to be told now.
    pub fn look(&mut self, seen: Seen, now: i64) -> Vec<Notice> {
        let passed = (now - self.looked.unwrap_or(now)).clamp(0, MOST);
        self.looked = Some(now);
        let mut found = BTreeMap::<String, Cause>::new();
        for cause in causes(seen) {
            found.entry(cause.key.clone()).or_insert(cause);
        }
        let mut news = Vec::new();
        for (key, cause) in &found {
            let lasted = match self.lasts.get(key) {
                Some(before) => before + passed,
                None => 0,
            };
            self.lasts.insert(key.clone(), lasted);
            if let Some(last) = self.told.0.get_mut(key) {
                *last = now;
            } else if lasted >= i64::from(cause.after) * MINUTE {
                self.told.0.insert(key.clone(), now);
                news.push(Notice {
                    tag: key.clone(),
                    title: cause.title.clone(),
                    body: cause.body.clone(),
                });
            }
        }
        // Without the database nobody knows whether the other problems are gone.
        if matches!(seen, Seen::Known { .. }) {
            self.lasts.retain(|key, _| found.contains_key(key));
            self.told
                .0
                .retain(|key, last| found.contains_key(key) || now - *last < OVER);
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::web::ProblemKind;

    const T: i64 = 1_800_000_000;

    fn problem_of(kind: ProblemKind) -> Problem {
        Problem {
            kind,
            username: Some("demo_haru".into()),
            count: 3,
            at: None,
            files: Vec::new(),
            said: None,
        }
    }
    fn tags(alarms: &mut PhoneAlarms, seen: Seen, now: i64) -> Vec<String> {
        let news = alarms.look(seen, now);
        news.into_iter().map(|notice| notice.tag).collect()
    }
    fn known(problems: &[Problem]) -> Seen<'_> {
        let waiting = &[];
        Seen::Known { problems, waiting }
    }

    #[test]
    fn a_matter_is_told_once_and_again_only_after_it_was_over() {
        let mut alarms = PhoneAlarms::default();
        let full = [problem_of(ProblemKind::ServerDiskFull)];
        assert_eq!(tags(&mut alarms, known(&full), T), ["server_disk_full"]);
        assert!(tags(&mut alarms, known(&full), T + 60).is_empty());
        // Also after a restart of the server.
        let kept = serde_json::to_value(&alarms.told).unwrap();
        let mut alarms = PhoneAlarms::new(serde_json::from_value(kept).unwrap());
        assert!(tags(&mut alarms, known(&full), T + 120).is_empty());
        // Gone for a moment is not over.
        assert!(tags(&mut alarms, known(&[]), T + 180).is_empty());
        assert!(tags(&mut alarms, known(&full), T + 240).is_empty());
        assert!(tags(&mut alarms, known(&[]), T + 240 + OVER).is_empty());
        let again = T + 300 + OVER;
        assert_eq!(tags(&mut alarms, known(&full), again), ["server_disk_full"]);
    }

    #[test]
    fn what_passes_by_itself_is_told_only_when_it_lasts() {
        let mut alarms = PhoneAlarms::default();
        for minute in 0..30 {
            assert!(tags(&mut alarms, Seen::Away, T + minute * MINUTE).is_empty());
        }
        assert_eq!(tags(&mut alarms, Seen::Away, T + 30 * MINUTE), [DATABASE]);
        // A server that slept did not see how it was meanwhile.
        let mut alarms = PhoneAlarms::default();
        for hours in 0..5 {
            assert!(tags(&mut alarms, Seen::Away, T + hours * 60 * MINUTE).is_empty());
        }
        // Never told: it goes away by itself.
        let calm = [
            problem_of(ProblemKind::FailedJob),
            problem_of(ProblemKind::KeptNames),
        ];
        assert!(tags(&mut PhoneAlarms::default(), known(&calm), T).is_empty());
    }

    #[test]
    fn without_the_database_nothing_counts_as_over() {
        let mut alarms = PhoneAlarms::default();
        let full = [problem_of(ProblemKind::ServerDiskFull)];
        alarms.look(known(&full), T);
        alarms.look(Seen::Away, T + 2 * OVER);
        assert!(tags(&mut alarms, known(&full), T + 2 * OVER + 60).is_empty());
    }

    #[test]
    fn a_login_is_told_at_once_and_no_profile_is_named() {
        let waiting = [WaitReason::RateLimited, WaitReason::SignedOut];
        let damaged = [problem_of(ProblemKind::DamagedPhotos)];
        let seen = Seen::Known {
            problems: &damaged,
            waiting: &waiting,
        };
        let news = PhoneAlarms::default().look(seen, T);
        assert_eq!(news.len(), 2);
        assert_eq!(news[1].title, Situation::SignIn.words().title);
        for notice in news {
            let words = format!("{}{}", notice.title, notice.body);
            assert!(
                !words.contains("demo_haru") && !words.contains('{'),
                "{words}"
            );
        }
    }
}
