use super::*;
use crate::contracts::pace::ListsAhead;

fn list(pace: &mut LoginPace, now: i64) -> Allowance {
    ask(pace, now, Wanted::List, Report::default())
}
/// Lists until the day has no more, with the rests between. The last time.
fn use_up(pace: &mut LoginPace, start: i64, lists: i64) -> i64 {
    let (mut now, mut done) = (start, 0);
    while done < lists {
        match list(pace, now).wait {
            Some(wait) => now = wait.until.unwrap(),
            None => (now, done) = (now + 35, done + 1),
        }
    }
    now
}
#[test]
fn a_fresh_day_has_all_its_lists_in_one_go() {
    assert_eq!(new().lists_ahead(T, false, MAC)[0], (T, 500));
    let slowed = at_factor(4).lists_ahead(T, false, MAC);
    assert_eq!(slowed[0], (T, 125), "{slowed:?}");
}
#[test]
fn it_tells_when_a_long_list_fits_after_others_used_the_day() {
    let mut pace = at_factor(4);
    // Some hours apart, so that they are free again some hours apart.
    use_up(&mut pace, T, 60);
    let now = use_up(&mut pace, T + 6 * HOUR, 40);
    let before = pace.clone();
    let ahead = pace.lists_ahead(now, false, MAC);
    assert_eq!(pace, before);
    // What is left now, and the time when the early ones are free.
    assert_eq!(ahead[0], (now, 25), "{ahead:?}");
    assert!(ahead[1].0 >= T + DAY && ahead[1].1 >= 60, "{ahead:?}");
    // Reading at that time gets as far as was told.
    let mut later = before;
    let (start, lists) = ahead[1];
    let mut at = start;
    for _ in 0..lists {
        while let Some(wait) = list(&mut later, at).wait {
            let until = wait.until.unwrap();
            assert!(until - at <= HOUR);
            at = until;
        }
        at += 35;
    }
}
#[test]
fn closed_hours_and_a_stop_leave_nothing_for_now() {
    let mut pace = at_factor(4);
    let waits = pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
    let until = waits.wait.unwrap().until.unwrap();
    assert_eq!(pace.lists_ahead(T, false, MAC)[0].0, until);
    pace.stopped = true;
    assert!(pace.lists_ahead(T, false, MAC).is_empty());
}

#[test]
fn others_hear_how_far_a_list_gets_without_what_a_long_one_still_needs() {
    let mut pace = at_factor(4);
    let first = |pace: &mut LoginPace, now, computer, lists| {
        pace.tell_ahead(now, computer, false, lists)[0]
    };
    // Asking alone keeps nothing from anybody.
    assert_eq!(first(&mut pace, T, MAC, None).lists, 125);
    assert_eq!(first(&mut pace, T, PC, None).lists, 125);
    assert_eq!(first(&mut pace, T, MAC, Some(80)).lists, 125);
    let later = first(&mut pace, T, PC, Some(80));
    assert_eq!((later.in_seconds, later.lists), (0, 45));
    // It did not begin, so the first one still hears of everything.
    assert_eq!(first(&mut pace, T, MAC, None).lists, 125);
    // What it read is counted once.
    let now = use_up(&mut pace, T, 60);
    assert_eq!(first(&mut pace, now, PC, None).lists, 45);
    assert_eq!(pace.long_lists().len(), 1);
    // It opens posts, so it left its list.
    act(&mut pace, now);
    assert_eq!(first(&mut pace, now, PC, None).lists, 65);
}
#[test]
fn a_computer_that_went_silent_or_waits_for_long_holds_no_list() {
    let mut pace = at_factor(4);
    pace.tell_ahead(T, MAC, false, Some(80));
    let others = |pace: &mut LoginPace, now| pace.tell_ahead(now, PC, false, None)[0].lists;
    assert_eq!(others(&mut pace, T + 9 * MINUTE), 45);
    assert_eq!(others(&mut pace, T + 11 * MINUTE), 125);
    // A rest in the middle of a row is no silence.
    pace.tell_ahead(T, MAC, false, Some(80));
    let mut now = T;
    let rest = loop {
        match list(&mut pace, now).wait {
            Some(wait) => break wait.until.unwrap(),
            None => now += 35,
        }
    };
    assert!(rest > now + 15 * MINUTE && !pace.long_lists().is_empty());
    assert_eq!(others(&mut pace, rest), 45);
    // A 429 ends its page.
    pace.slow_down(rest, (PC, Uuid::new_v4()), 0, None, false);
    list(&mut pace, rest + 1);
    assert!(pace.long_lists().is_empty());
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
