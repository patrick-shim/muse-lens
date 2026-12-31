//! Logins that were counted by themselves become one.
use super::*;

/// A login with so many posts, a minute apart, that ends now.
fn used(posts: i64) -> LoginPace {
    let mut pace = LoginPace::new(T - posts * MINUTE);
    for n in (1..=posts).rev() {
        assert!(act(&mut pace, T - n * MINUTE).granted);
    }
    pace
}
fn refused(pace: &mut LoginPace, at: i64) {
    let round = pace.round;
    pace.slow_down(at, (PC, Uuid::new_v4()), round, None, false);
}
fn joined(base: Option<LoginPace>, others: Vec<LoginPace>) -> LoginPace {
    LoginPace::together(base, others, T).unwrap()
}

#[test]
fn nothing_that_was_counted_is_lost() {
    let (mac, mut pc) = (used(20), used(30));
    refused(&mut pc, T);
    let one = joined(None, vec![mac.clone(), pc.clone()]);
    assert_eq!(one.used(T).last_24_hours.posts, 50);
    assert_eq!(one.lowered(), pc.lowered());
    assert_eq!((one.factor, one.floor, one.round), (4, 4, 1));
    // Neither of them asks anything before the wait of the other is over.
    for wanted in [Wanted::Action, Wanted::List, Wanted::Photos] {
        let answer = ask(&mut one.clone(), T, wanted, Report::default());
        assert_eq!(reason(answer), Some((SlowDown, Some(T + 8 * HOUR))));
    }
    // In any order, and one alone stays what it was.
    let other = joined(None, vec![pc, mac.clone()]);
    assert_eq!(other.used(T), one.used(T));
    assert_eq!(joined(None, vec![mac.clone()]), {
        let mut same = mac;
        same.move_to(T);
        same
    });
}

#[test]
fn a_day_that_two_filled_is_full() {
    let half = |posts| {
        let mut pace = at_factor(FACTOR_AFTER_429);
        pace.round = 1;
        count(&mut pace.actions, T - 5 * HOUR, posts);
        pace
    };
    let mut one = joined(None, vec![half(120), half(129)]);
    assert!(act(&mut one, T).granted);
    let answer = act(&mut one, T + MINUTE);
    assert_eq!(answer.wait.unwrap().reason, Limit);
}

#[test]
fn what_an_earlier_server_did_with_a_copy_counts_once() {
    let base = used(10);
    let copy = |more: i64| {
        let mut pace = base.clone();
        for n in 1..=more {
            assert!(act(&mut pace, T + n * MINUTE).granted);
        }
        pace
    };
    let now = T + 6 * MINUTE;
    let one = LoginPace::together(Some(base.clone()), vec![copy(5), copy(2)], now).unwrap();
    assert_eq!(one.used(now).last_24_hours.posts, 17);
    let today: i64 = one.days.iter().map(|day| day.actions).sum();
    assert_eq!(today, 17);
    // What ended there has ended.
    let mut stopped = base.clone();
    stopped.stopped = true;
    let one = LoginPace::together(Some(stopped.clone()), vec![copy(1)], now).unwrap();
    assert!(!one.stopped);
    assert_eq!(
        LoginPace::together(Some(stopped.clone()), Vec::new(), now),
        Some(stopped)
    );
}

#[test]
fn a_wait_keeps_its_length_after_the_clock_was_set_back() {
    let (base, now) = (used(10), T - HOUR);
    let mut there = base.clone();
    refused(&mut there, now);
    let copies = vec![there, base.clone(), base.clone()];
    let mut one = LoginPace::together(Some(base), copies, now).unwrap();
    assert!(one.used(now).last_24_hours.posts >= 10);
    let answer = act(&mut one, now);
    assert_eq!(reason(answer), Some((SlowDown, Some(now + 8 * HOUR))));
}

#[test]
fn the_slower_one_says_how_long_it_stays_slow() {
    let calm = |factor, days| LoginPace {
        calm_days: days,
        calm_seconds: days * 100,
        ..at_factor(factor)
    };
    let one = joined(None, vec![calm(1, 0), calm(4, 5), calm(4, 6)]);
    assert_eq!((one.floor, one.calm_days, one.calm_seconds), (4, 5, 500));
    // A rest that is long over does not hide the work of the other.
    let old = LoginPace {
        work_started_at: Some(T - 9 * HOUR),
        ..new()
    };
    let busy = LoginPace {
        work_started_at: Some(T - 50 * MINUTE),
        ..at_factor(2)
    };
    let mut one = joined(None, vec![old, busy]);
    assert_eq!(
        reason(act(&mut one, T)),
        Some((Rest, Some(T + 10 * MINUTE)))
    );
}
