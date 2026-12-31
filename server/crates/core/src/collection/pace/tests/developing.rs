//! Developer mode: what it sets aside, what stays, and how it ends.
use super::*;

/// At three in the night, on a day that is full.
fn on() -> LoginPace {
    let mut pace = with_hours(Hours::default());
    looking::count(&mut pace.actions, korea(-3), 1_000);
    assert!(!act(&mut pace.clone(), korea(3)).granted);
    pace.develop(korea(3)).unwrap();
    let until = pace.developing();
    assert_eq!(until, Some(korea(5)));
    pace.with_developing(until, korea(3))
}
fn all_until(pace: &mut LoginPace, wanted: Wanted, from: i64, to: i64) -> Vec<i64> {
    let mut opened = Vec::new();
    let mut now = from;
    while now < to {
        let answer = ask(pace, now, wanted, Report::default());
        if answer.granted {
            assert!(answer.rest_at.unwrap() > now + PERMIT_SECONDS);
            opened.push(now);
        }
        now = answer.wait.map_or(now + 5, |wait| wait.until.unwrap());
    }
    opened
}
fn most_in_an_hour(opened: &[i64]) -> usize {
    let hour = |at| opened.iter().filter(move |t| (at..at + HOUR).contains(*t));
    opened.iter().map(|at| hour(*at).count()).max().unwrap()
}

#[test]
fn the_hour_holds_until_it_ends_by_itself() {
    let mut pace = on();
    // Nothing apart and no rest: the whole hour can go at once.
    assert_eq!(burst(&mut pace.clone(), korea(3)).0, 100);
    let opened = all_until(&mut pace, Wanted::Action, korea(3), korea(5));
    assert!(opened.len() > 180, "{}", opened.len());
    assert_eq!(most_in_an_hour(&opened), 100);
    // Then the hours and the day count again, with everything that was opened.
    let wait = act(&mut pace, korea(5)).wait.unwrap();
    assert_eq!(pace.limited(&wait, korea(5)), Some(Limited::Day));
    assert!(wait.until.unwrap() > korea(20));
}
#[test]
fn beginning_it_again_does_not_pass_the_three_hours() {
    let mut pace = on();
    let mut opened = Vec::new();
    for hour in [3, 5, 7] {
        pace.develop(korea(hour)).unwrap();
        let until = pace.developing();
        pace = pace.with_developing(until, korea(hour));
        let more = all_until(&mut pace, Wanted::Action, korea(hour), korea(hour + 2));
        opened.extend(more);
    }
    for at in &opened {
        let within = opened.iter().filter(|t| (*at..at + 3 * HOUR).contains(*t));
        assert!(within.count() <= 250);
    }
    assert!(opened.len() > 400, "{}", opened.len());
}
#[test]
fn lists_go_on_without_their_rests_but_not_without_end() {
    let mut pace = on();
    let opened = all_until(&mut pace, Wanted::List, korea(3), korea(5));
    assert_eq!(most_in_an_hour(&opened), 250);
    assert!(opened.len() > 400, "{}", opened.len());
}
#[test]
fn a_429_ends_it_and_it_cannot_begin_during_the_wait() {
    let mut pace = with_hours(Hours::default());
    pace.develop(korea(3)).unwrap();
    let until = pace.developing();
    let mut pace = pace.with_developing(until, korea(3));
    let round = act(&mut pace, korea(3)).round;
    let told = pace.slow_down(korea(4), (MAC, Uuid::new_v4()), round, None, false);
    // Eight hours later it is noon.
    assert_eq!(reason(told), Some((SlowDown, Some(korea(12)))));
    assert_eq!(pace.developing(), None);
    assert!(!act(&mut pace, korea(4) + 60).granted);
    let refused = pace.develop(korea(4) + 60).unwrap_err();
    assert_eq!(refused.code, "developing_waits");
    // Afterwards it can, with the part of the hour that the refusal left.
    pace.develop(korea(12)).unwrap();
    let until = pace.developing();
    let mut pace = pace.with_developing(until, korea(12));
    let left = pace.developing_state().unwrap().posts_an_hour;
    assert_eq!(left, 100 / FACTOR_AFTER_429);
    assert_eq!(burst(&mut pace, korea(12)).0, left);
    pace.stopped = true;
    assert!(pace.develop(korea(12)).is_err());
}
#[test]
fn a_time_that_it_cannot_have_is_over() {
    let of = |until| new().with_developing(Some(until), T).developing();
    assert_eq!(of(T + DEVELOPING), Some(T + DEVELOPING));
    // It ended while the server was off, or the clock was set back.
    assert_eq!((of(T), of(T + DEVELOPING + 1)), (None, None));
}
