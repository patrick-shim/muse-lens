//! A long list begins only when it gets to something new.
use super::*;

/// Lists of the day are used up but for about 25, and the first are free again some hours later.
async fn mostly_used(fixture: &Fixture, pace: &Pace) {
    let question = (Uuid::nil(), Uuid::new_v4());
    (fixture.rules().pace).slow_down(START, question, 0, None, false);
    tokio::time::advance(Duration::from_secs(9 * 3_600)).await;
    let scroll = async || {
        tokio::time::advance(Duration::from_secs(35)).await;
        pace.permit(Wanted::List, false, &cancel()).await.unwrap();
    };
    for _ in 0..60 {
        scroll().await;
    }
    tokio::time::advance(Duration::from_secs(8 * 3_600)).await;
    for _ in 0..40 {
        scroll().await;
    }
}
#[tokio::test(start_paused = true)]
async fn a_long_list_begins_only_when_it_gets_to_something_new() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    mostly_used(&fixture, &pace).await;
    let granted = fixture.rules().granted;
    pace.list_fits(20, false, &cancel()).await.unwrap();
    // It would be cut off, so none of the lists that are left is used for it.
    let error = pace.list_fits(60, false, &cancel()).await.unwrap_err();
    let hold = error.hold().unwrap();
    assert_eq!(hold.reason, WaitReason::Limit);
    assert!(hold.seconds.unwrap() > 6 * 3_600);
    assert_eq!(fixture.rules().granted, granted);
    tokio::time::advance(Duration::from_secs(hold.seconds.unwrap() + 1)).await;
    pace.list_fits(60, false, &cancel()).await.unwrap();
    // More than a day ever has: the best time is taken, and it does begin.
    tokio::time::advance(Duration::from_secs(30 * 3_600)).await;
    pace.list_fits(400, false, &cancel()).await.unwrap();
}
#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_tell_how_far_a_list_gets_is_not_waited_for() {
    let fixture = Fixture::new();
    fixture.rules().before_lists_ahead = true;
    let pace = fixture.open();
    mostly_used(&fixture, &pace).await;
    pace.list_fits(400, false, &cancel()).await.unwrap();
}

/// Another computer reads some lists every day, so a whole day is never free.
#[tokio::test(start_paused = true)]
async fn a_list_that_no_day_is_enough_for_is_not_put_off_for_ever() {
    let fixture = Fixture::new();
    let pace = fixture.open();
    let question = (Uuid::nil(), Uuid::new_v4());
    (fixture.rules().pace).slow_down(START, question, 0, None, false);
    tokio::time::advance(Duration::from_secs(9 * 3_600)).await;
    let other = async |lists: usize| {
        for _ in 0..lists {
            tokio::time::advance(Duration::from_secs(35)).await;
            pace.permit(Wanted::List, false, &cancel()).await.unwrap();
        }
    };
    for _ in 0..3 {
        other(5).await;
        pace.list_fits(400, false, &cancel()).await.unwrap();
        tokio::time::advance(Duration::from_secs(24 * 3_600)).await;
    }
    // After most of a day was used the better time is waited for, and then it begins.
    other(60).await;
    let error = pace.list_fits(400, false, &cancel()).await.unwrap_err();
    let seconds = error.hold().unwrap().seconds.unwrap();
    assert!(seconds <= 25 * 3_600, "{seconds}");
    tokio::time::advance(Duration::from_secs(seconds + 1)).await;
    other(5).await;
    pace.list_fits(400, false, &cancel()).await.unwrap();
}
#[test]
fn the_time_for_a_list_is_the_first_that_is_enough_or_nearly_the_best() {
    let ahead = |lists: &[i64]| -> Vec<_> {
        let times = lists.iter().zip(0..);
        times
            .map(|(lists, in_seconds)| ListsAhead {
                in_seconds,
                lists: *lists,
            })
            .collect()
    };
    let at = |lists: &[i64], loads| when_it_fits(&ahead(lists), loads).map(|time| time.in_seconds);
    assert_eq!(at(&[], 10), None);
    assert_eq!(at(&[40, 110, 125], 100), Some(1));
    // It would show nothing new now, and tomorrow it does.
    assert_eq!(at(&[95, 125], 100), Some(1));
    assert_eq!(at(&[120, 125], 130), Some(0));
    assert_eq!(at(&[60, 95, 125], 130), Some(1));
}
