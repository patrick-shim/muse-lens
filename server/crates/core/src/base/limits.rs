//! Every fixed value of SPECS.md, defined once. Change one only with a test that
//! shows why.
use crate::base::retry::Backoff;
use std::time::Duration;

/// A computer that asks to connect.
pub const CONNECTION_REQUEST_LIFETIME: Duration = Duration::from_secs(10 * 60);
pub const COMPUTER_NAME_CHARS: usize = 64;
/// A computer that did not show up for this long. A run of all profiles on another one goes on
/// with what it left.
pub const COMPUTER_GONE: Duration = Duration::from_secs(24 * 60 * 60);

/// Collecting only new posts.
pub const STOP_POSTS_LOADED: usize = 24;
pub const STOP_POSTS_COVERED: usize = 12;

/// Scanner. More than this many photos, or more than this share of them, is a question.
pub const SETTLED_FOR: Duration = Duration::from_secs(60);
pub const DISAPPEARED_PHOTOS: usize = 100;
pub const DISAPPEARED_PERCENT: usize = 1;
pub const SCANNER_GROUP: usize = 500;
/// So many new or changed files are read in one check of the whole archive, at most for so
/// long. The next one goes on.
pub const LIBRARY_READS: usize = 20_000;
pub const LIBRARY_READING: Duration = Duration::from_secs(30 * 60);
/// So long a full check reads files that did not change. It goes on the next night.
pub const LIBRARY_REREADING: Duration = Duration::from_secs(4 * 60 * 60);

/// The check of the NAS before a collection. An app waits up to five minutes for it. What
/// is not read in time waits for the next one.
pub const CHECK_READS: Duration = Duration::from_secs(60);
pub const CHECK_SEARCH: Duration = Duration::from_secs(180);
pub const CHECK_ALL: Duration = Duration::from_secs(240);
pub const CHECK_LEASE: Duration = Duration::from_secs(60);
/// A collection starts only this soon after a check, and asks for another one this long
/// after a check that failed.
pub const CHECK_FRESH: Duration = Duration::from_secs(10 * 60);
pub const CHECK_AGAIN: Duration = Duration::from_secs(30);
/// The error of a check when the NAS is there, but not every folder of the profile can be
/// read. The server gives out the other profiles of the campaign meanwhile.
pub const ARCHIVE_FOLDER_UNREADABLE: &str = "archive_folder_unreadable";

/// Posts that are opened again because a photo is missing or because they were skipped.
/// What the owner asked for by hand is not held back by the first number, and while Instagram
/// is asked more gently only the others get as much less in one day as new posts do.
pub const REOPENED_IN_ONE_RUN: i64 = 20;
pub const REOPENED_IN_ONE_DAY: i64 = 200;
/// Of those that the list did not show. The whole list may be read twice for each.
pub const REOPENED_UNLISTED_IN_ONE_RUN: i64 = 2;
/// So often in vain within this many days, and so often in all until the owner asks again.
pub const REOPENED_IN_VAIN: i64 = 5;
pub const REOPENED_IN_VAIN_DAYS: i32 = 30;
pub const REOPENED_IN_VAIN_AT_ALL: i64 = 10;
/// So many runs leave a new post for later, the first of them so many hours ago, until it is
/// skipped. Otherwise a post that fails every time would keep its profile from ever being done.
pub const LEFT_IN_VAIN: i64 = 3;
pub const LEFT_IN_VAIN_HOURS: i32 = 24;
/// So many skipped posts in one day, and one of so many that were opened, are no accident.
pub const SKIPPED_IN_ONE_DAY: u64 = 10;
pub const SKIPPED_ONE_OF: u64 = 5;

/// Captions.
pub const OWNER_CAPTION_BYTES: usize = 65_536;

/// Waits after Instagram asks to slow down, one for each automatic resume.
pub const RATE_LIMIT_WAITS: [Duration; 3] = [
    Duration::from_secs(8 * 60 * 60),
    Duration::from_secs(16 * 60 * 60),
    Duration::from_secs(24 * 60 * 60),
];

pub const LIST_ROWS: usize = 200;

pub const WRITER_RETRY_FIRST: Duration = Duration::from_secs(2);
pub const WRITER_RETRY_LONGEST: Duration = Duration::from_secs(60);

/// The wait before the next automatic resume, given how many already happened without
/// real progress. None means stop and tell the owner.
pub fn rate_limit_wait(resumes: usize) -> Option<Duration> {
    RATE_LIMIT_WAITS.get(resumes).copied()
}
/// The waits before another attempt of the archive writer.
pub fn writer_retry() -> Backoff {
    Backoff::new(WRITER_RETRY_FIRST, WRITER_RETRY_LONGEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_resumes_wait_longer_each_time_and_the_fourth_stops() {
        let hours = |n| rate_limit_wait(n).map(|wait| wait.as_secs() / 3600);
        assert_eq!(
            [0, 1, 2, 3, 4].map(hours),
            [Some(8), Some(16), Some(24), None, None]
        );
    }
    #[test]
    fn writer_waits_double_up_to_one_minute() {
        let mut retry = writer_retry();
        let seconds = [0; 7].map(|_: u8| retry.next_delay().as_secs());
        assert_eq!(seconds, [2, 4, 8, 16, 32, 60, 60]);
    }
    #[test]
    fn values_equal_the_specification() {
        assert_eq!(CONNECTION_REQUEST_LIFETIME.as_secs(), 600);
        assert_eq!(COMPUTER_NAME_CHARS, 64);
        assert_eq!((STOP_POSTS_LOADED, STOP_POSTS_COVERED), (24, 12));
        assert_eq!(SETTLED_FOR.as_secs(), 60);
        assert_eq!((DISAPPEARED_PHOTOS, DISAPPEARED_PERCENT), (100, 1));
        assert_eq!(SCANNER_GROUP, 500);
        let checks = [
            CHECK_READS,
            CHECK_SEARCH,
            CHECK_ALL,
            CHECK_LEASE,
            CHECK_FRESH,
            CHECK_AGAIN,
        ];
        assert_eq!(
            checks.map(|time| time.as_secs()),
            [60, 180, 240, 60, 600, 30]
        );
        assert_eq!((REOPENED_IN_ONE_RUN, REOPENED_IN_ONE_DAY), (20, 200));
        assert_eq!(REOPENED_UNLISTED_IN_ONE_RUN, 2);
        assert_eq!((REOPENED_IN_VAIN, REOPENED_IN_VAIN_DAYS), (5, 30));
        assert_eq!(REOPENED_IN_VAIN_AT_ALL, 10);
        assert_eq!(OWNER_CAPTION_BYTES, 65_536);
        assert_eq!(LIST_ROWS, 200);
    }
}
