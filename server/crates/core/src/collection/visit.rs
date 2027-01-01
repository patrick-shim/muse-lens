//! One visit to a profile: a job takes so many posts and leaves the others to the next one, so
//! that new posts are seen each time. Which posts come first is decided here and nowhere else.
use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// So many posts are opened in one visit. What was begun is always finished.
pub const POSTS_IN_ONE_VISIT: i64 = 50;
/// A post of these last days is a new one, also when the profile was never collected from.
pub const RECENT_DAYS: i64 = 7;

/// A post on the list of a job, as it was when the present run of the job began. What the run
/// itself does to it must not move it: the app compares the order at the end.
#[derive(Clone, Copy, Debug)]
pub struct Waiting<'a> {
    pub post_id: i64,
    pub post_code: &'a str,
    /// Its place in the list of the profile, or in the order of those that are opened again.
    pub position: i32,
    /// An earlier run of this job opened it.
    pub begun: bool,
    /// It was finished or skipped before, and is opened again for a missing photo.
    pub reopened: bool,
    /// It appeared after the list of the profile was read to its end for the first time.
    pub appeared_later: bool,
    /// An earlier run or job left it in vain.
    pub failed: bool,
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
/// So many letters of a code are its number. That of a private profile goes on after them.
const NUMBER_LETTERS: usize = 11;
/// The numbers count their milliseconds from here, above so many other bits.
const EPOCH_MILLIS: i64 = 1_314_220_021_721;
const OTHER_BITS: u32 = 23;

/// When a post came into being, read from its code. It was published then or later. Nothing
/// has to be opened for it. None for a code that holds no such time.
pub fn made_at(post_code: &str) -> Option<DateTime<Utc>> {
    let letters = post_code.as_bytes().get(..NUMBER_LETTERS)?;
    let number = letters.iter().try_fold(0_u128, |number, letter| {
        let value = LETTERS.iter().position(|known| known == letter)?;
        Some(number * 64 + value as u128)
    })?;
    let millis = i64::try_from(number >> OTHER_BITS).ok()? + EPOCH_MILLIS;
    DateTime::from_timestamp_millis(millis)
}
/// When the post was made, if its code can be believed: no post is made in the days to come. A
/// code that told every job that its post is for the next one would keep the post closed for good.
fn believed(post_code: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    made_at(post_code).filter(|made| *made <= now + Duration::days(1))
}
/// Published after the job began, as far as its code tells. The next job takes it, so its page is
/// not opened for nothing.
pub fn comes_too_late(post_code: &str, job_began: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    believed(post_code, now).is_some_and(|made| made > job_began)
}

/// The posts of a job from the first to the last: what was begun, then the new ones with the
/// newest first, then those that are opened again, then the old ones in an order of chance that
/// each job has for itself, then those that failed before, and last those of the next job.
pub fn order(
    job: Uuid,
    job_began: DateTime<Utc>,
    now: DateTime<Utc>,
    posts: &[Waiting<'_>],
) -> Vec<i64> {
    let recent = job_began - Duration::days(RECENT_DAYS);
    let mut order: Vec<_> = posts
        .iter()
        .map(|post| {
            let made = believed(post.post_code, now);
            let (class, place) = if made.is_some_and(|made| made > job_began) {
                (Class::NextJob, 0)
            } else if post.begun {
                (Class::Begun, post.position.into())
            } else if post.failed {
                (Class::Failed, post.position.into())
            } else if post.reopened {
                (Class::Reopened, post.position.into())
            } else if post.appeared_later || made.is_some_and(|made| made > recent) {
                let newest_first = made.map_or(0, |made| -made.timestamp_millis());
                (Class::New, newest_first)
            } else {
                (Class::Old, chance(job, post.post_id))
            };
            (class, place, post.position, post.post_id)
        })
        .collect();
    order.sort_unstable();
    order.into_iter().map(|(.., post_id)| post_id).collect()
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Begun,
    New,
    Reopened,
    Old,
    Failed,
    NextJob,
}
/// The same number each time for a job and a post, and no pattern among the numbers of a job.
fn chance(job: Uuid, post_id: i64) -> i64 {
    let digest = Sha256::new()
        .chain_update(job.as_bytes())
        .chain_update(post_id.to_be_bytes())
        .finalize();
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn time(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }
    /// The code of a post that was made then.
    fn code(at: DateTime<Utc>, n: u64) -> String {
        let id = ((at.timestamp_millis() as u64 - EPOCH_MILLIS as u64) << 23) | n;
        let letter = |at: u32| LETTERS[(id >> (6 * at)) as usize & 63] as char;
        (0..11).rev().map(letter).collect()
    }
    fn old(post_id: i64, post_code: &str) -> Waiting<'_> {
        Waiting {
            post_id,
            post_code,
            position: post_id as i32,
            begun: false,
            reopened: false,
            appeared_later: false,
            failed: false,
        }
    }
    const JOB: Uuid = Uuid::from_u128(7);

    #[test]
    fn a_code_tells_when_its_post_was_made() {
        let at = time("2026-12-30T10:20:30.456Z");
        assert_eq!(made_at(&code(at, 5)), Some(at));
        assert_eq!(made_at(&code(at, (1 << 23) - 1)), Some(at));
        // A post of a private profile has a longer code that begins the same.
        assert_eq!(made_at(&format!("{}AbCdEfGh", code(at, 5))), Some(at));
        for none in [
            "",
            "abc",
            "Abc123_-xy",
            "Abc123_-x!y",
            "한글한글한글한글한글한",
        ] {
            assert_eq!(made_at(none), None, "{none}");
        }
    }
    #[test]
    fn a_post_of_the_next_job_is_known_before_it_is_opened() {
        let began = time("2026-12-30T10:00:00Z");
        let now = began + Duration::days(3);
        let late = |at| comes_too_late(&code(at, 0), began, now);
        assert!(late(began + Duration::seconds(1)));
        assert!(late(now + Duration::hours(23)));
        assert!(!late(began));
        assert!(!comes_too_late("Plain", began, now));
        // No post was made in the days to come. Such a code tells nothing, and one that told it
        // to every job would never be opened.
        assert!(!late(now + Duration::days(2)));
        assert!(!comes_too_late("zzzzzzzzzzz", began, now));
    }
    #[test]
    fn what_was_begun_and_the_new_ones_come_first() {
        let began = time("2026-12-30T10:00:00Z");
        let day = |days: i64, n| code(began - Duration::days(days), n);
        let codes = [
            day(400, 1),
            day(6, 2),
            day(1, 3),
            day(20, 4),
            day(8, 5),
            day(300, 6),
            day(200, 7),
            code(began + Duration::hours(1), 8),
            day(2, 9),
            code(began + Duration::days(30), 10),
        ];
        let mut posts: Vec<_> = (1..).zip(&codes).map(|(id, code)| old(id, code)).collect();
        posts[3].appeared_later = true;
        posts[5].begun = true;
        posts[5].failed = true;
        posts[6].reopened = true;
        posts[7].appeared_later = true;
        posts[8].failed = true;
        // 1 and 5 are old, and so is 10, whose code tells nothing. 9 failed before, and 8 is for
        // the next job.
        let order = order(JOB, began, began + Duration::hours(2), &posts);
        assert_eq!(order[..5], [6, 3, 2, 4, 7]);
        assert_eq!(
            order[5..8].iter().collect::<HashSet<_>>(),
            HashSet::from([&1, &5, &10])
        );
        assert_eq!(order[8..], [9, 8]);
    }
    #[test]
    fn old_posts_come_by_chance_and_each_job_keeps_its_order() {
        let began = time("2026-12-30T10:00:00Z");
        let codes: Vec<_> = (1..=1000)
            .map(|n| code(began - Duration::days(7 + n), 0))
            .collect();
        let mut posts: Vec<_> = (1..).zip(&codes).map(|(id, code)| old(id, code)).collect();
        let first = order(JOB, began, began, &posts);
        assert_eq!(first.iter().collect::<HashSet<_>>().len(), 1000);
        // Whatever the database gives first.
        posts.reverse();
        assert_eq!(order(JOB, began, began, &posts), first);
        assert_ne!(order(Uuid::from_u128(8), began, began, &posts), first);
        // Each part of the list gives its share of the first fifty.
        for part in 0..4 {
            let of = |post: &&i64| (**post - 1) / 250 == part;
            let count = first[..50].iter().filter(of).count();
            assert!((4..=25).contains(&count), "{part}: {count}");
        }
    }
    #[test]
    fn those_that_are_opened_again_keep_their_own_order() {
        let mut posts = [old(1, "a"), old(2, "b"), old(3, "c")];
        for (post, position) in posts.iter_mut().zip([2, 3, 1]) {
            (post.reopened, post.position) = (true, position);
        }
        assert_eq!(order(JOB, Utc::now(), Utc::now(), &posts), [3, 1, 2]);
    }
}
