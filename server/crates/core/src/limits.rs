//! Every fixed value of SPECS.md, defined once. Change one only with a test that
//! shows why.
use crate::retry::Backoff;
use std::time::Duration;

/// A computer that asks to connect.
pub const CONNECTION_REQUEST_LIFETIME: Duration = Duration::from_secs(10 * 60);
pub const CONNECTION_REQUESTS_WAITING: usize = 5;
pub const CONNECTION_BODY_BYTES: usize = 8 * 1024;
pub const CONNECTION_POLL: Duration = Duration::from_secs(2);
pub const COMPUTER_NAME_CHARS: usize = 64;

/// Collecting only new posts.
pub const STOP_POSTS_LOADED: usize = 24;
pub const STOP_POSTS_COVERED: usize = 12;

/// Scanner. More than this many photos, or more than this share of them, is a question.
pub const SETTLED_FOR: Duration = Duration::from_secs(60);
pub const DISAPPEARED_PHOTOS: usize = 100;
pub const DISAPPEARED_PERCENT: usize = 1;
pub const SCANNER_GROUP: usize = 500;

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
pub const REOPENED_IN_ONE_RUN: i64 = 20;
pub const REOPENED_IN_ONE_DAY: i64 = 200;
/// So often in vain within this many days, and so often in all until the owner asks again.
pub const REOPENED_IN_VAIN: i64 = 5;
pub const REOPENED_IN_VAIN_DAYS: i32 = 30;
pub const REOPENED_IN_VAIN_AT_ALL: i64 = 10;

/// Captions.
pub const OWNER_CAPTION_BYTES: usize = 65_536;
pub const MODEL_CAPTION_BYTES: usize = 4_096;
pub const CAPTION_LEASE: Duration = Duration::from_secs(6 * 60);

/// Thumbnails, in pixels on the long side.
pub const THUMBNAIL_LIST_PIXELS: u32 = 400;
pub const THUMBNAIL_LARGE_PIXELS: u32 = 1_600;
pub const THUMBNAIL_JPEG_QUALITY: u8 = 80;
pub const THUMBNAIL_LARGE_TOTAL_BYTES: u64 = 20_000_000_000;

/// Waits after Instagram asks to slow down, one for each automatic resume.
pub const RATE_LIMIT_WAITS: [Duration; 3] = [
    Duration::from_secs(8 * 60 * 60),
    Duration::from_secs(16 * 60 * 60),
    Duration::from_secs(24 * 60 * 60),
];

/// Sleep is noticed when the wall clock ran this much further than the other clock. After
/// that the server is asked without an end, with a doubling wait.
pub const SLEEP_NOTICED_AFTER: Duration = Duration::from_secs(30);
pub const WAKE_RETRY_FIRST: Duration = Duration::from_secs(2);
pub const WAKE_RETRY_LONGEST: Duration = Duration::from_secs(60);

pub const LIST_ROWS: usize = 200;

pub const WRITER_RETRY_FIRST: Duration = Duration::from_secs(2);
pub const WRITER_RETRY_LONGEST: Duration = Duration::from_secs(60);

/// The wait before the next automatic resume, given how many already happened without
/// real progress. None means stop and tell the owner.
pub fn rate_limit_wait(resumes: usize) -> Option<Duration> {
    RATE_LIMIT_WAITS.get(resumes).copied()
}
/// The waits before asking the server again after sleep.
pub fn wake_retry() -> Backoff {
    Backoff::new(WAKE_RETRY_FIRST, WAKE_RETRY_LONGEST)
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
    fn writer_and_wake_waits_double_up_to_one_minute() {
        for mut retry in [writer_retry(), wake_retry()] {
            let seconds = [0; 7].map(|_: u8| retry.next_delay().as_secs());
            assert_eq!(seconds, [2, 4, 8, 16, 32, 60, 60]);
        }
    }
    #[test]
    fn values_equal_the_specification() {
        assert_eq!(CONNECTION_REQUEST_LIFETIME.as_secs(), 600);
        assert_eq!(CONNECTION_REQUESTS_WAITING, 5);
        assert_eq!(CONNECTION_BODY_BYTES, 8_192);
        assert_eq!(CONNECTION_POLL.as_secs(), 2);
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
        assert_eq!((REOPENED_IN_VAIN, REOPENED_IN_VAIN_DAYS), (5, 30));
        assert_eq!(REOPENED_IN_VAIN_AT_ALL, 10);
        assert_eq!((OWNER_CAPTION_BYTES, MODEL_CAPTION_BYTES), (65_536, 4_096));
        assert_eq!(CAPTION_LEASE.as_secs(), 360);
        assert_eq!(
            (THUMBNAIL_LIST_PIXELS, THUMBNAIL_LARGE_PIXELS),
            (400, 1_600)
        );
        assert_eq!(THUMBNAIL_JPEG_QUALITY, 80);
        assert_eq!(THUMBNAIL_LARGE_TOTAL_BYTES, 20_000_000_000);
        assert_eq!(LIST_ROWS, 200);
        assert_eq!(SLEEP_NOTICED_AFTER.as_secs(), 30);
    }
}
