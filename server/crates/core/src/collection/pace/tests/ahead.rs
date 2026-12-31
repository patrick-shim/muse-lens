use super::*;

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
    assert_eq!(new().lists_ahead(T, false)[0], (T, 500));
    let slowed = at_factor(4).lists_ahead(T, false);
    assert_eq!(slowed[0], (T, 125), "{slowed:?}");
}
#[test]
fn it_tells_when_a_long_list_fits_after_others_used_the_day() {
    let mut pace = at_factor(4);
    // Some hours apart, so that they are free again some hours apart.
    use_up(&mut pace, T, 60);
    let now = use_up(&mut pace, T + 6 * HOUR, 40);
    let before = pace.clone();
    let ahead = pace.lists_ahead(now, false);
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
    assert_eq!(pace.lists_ahead(T, false)[0].0, until);
    pace.stopped = true;
    assert!(pace.lists_ahead(T, false).is_empty());
}
