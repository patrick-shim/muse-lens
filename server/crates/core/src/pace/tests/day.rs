//! How a day is shared between the owner's hours, and counted anew.
use super::*;

/// Opens what it may, and tells how many those were and when the next one is due.
fn opened(pace: &mut LoginPace, from: i64, to: i64) -> (i64, i64) {
    let (mut opened, mut now) = (0, from);
    while now < to {
        let answer = act(pace, now);
        opened += i64::from(answer.granted);
        now = answer.wait.map_or(now + 5, |wait| wait.until.unwrap());
    }
    (opened, now)
}
fn at(speed: Speed) -> LoginPace {
    LoginPace::new(korea(0)).with(speed, Hours::default(), Counted::new())
}
#[test]
fn the_morning_gets_two_fifths_of_the_day_and_the_evening_the_rest() {
    for (speed, morning, day) in [
        (Speed::Slow, 40, 100),
        (Speed::Normal, 120, 300),
        (Speed::Fast, 200, 500),
    ] {
        let mut pace = at(speed);
        let done = opened(&mut pace, korea(10), korea(13));
        assert_eq!(done, (morning, korea(17)), "{speed:?}");
        let (evening, next) = opened(&mut pace, korea(17), korea(22));
        assert_eq!(evening, day - morning, "{speed:?}");
        assert_eq!(next, korea(34) + GROUP + PERMIT_SECONDS);
    }
}
#[test]
fn what_the_morning_left_is_there_in_the_evening() {
    for (began, morning) in [(12, 100), (17, 0)] {
        let mut pace = at(Speed::Normal);
        let done = opened(&mut pace, korea(began), korea(13));
        assert_eq!(done.0, morning);
        assert_eq!(
            opened(&mut pace, korea(17), korea(22)).0,
            300 - morning,
            "{began}"
        );
    }
}
#[test]
fn a_day_that_is_counted_anew_keeps_the_hour_and_the_wait() {
    let mut pace = LoginPace::new(korea(0)).with(Speed::Slow, Hours::off(), Counted::new());
    let (done, next) = opened(&mut pace, korea(0), korea(3));
    assert_eq!(done, 100);
    assert_eq!(next, korea(24) + GROUP + PERMIT_SECONDS);
    // Everything of the day is there again, and nothing of the hour.
    let now = korea(3);
    let counted = pace.counting(now);
    assert_eq!((counted.opened.posts, counted.posts), (100, 100));
    let lists = pace.lists().clone();
    let full = pace.used(now).last_hour.posts;
    let mut pace = pace.counted_from(Some(now));
    assert_eq!(pace.counting(now).opened, Opened::default());
    assert_eq!(pace.counting(now).from, Some(now));
    assert_eq!(pace.used(now).last_24_hours.posts, 100);
    let mut hour = 0;
    while act(&mut pace, now).granted {
        hour += 1;
    }
    assert!(hour <= 60 - full && hour <= 15, "{hour} beside {full}");
    // The wait after a 429 and the lowered limit stay.
    let mut pace = pace.with(Speed::Slow, Hours::off(), lists);
    pace.slow_down(now + 1, (MAC, Uuid::new_v4()), 0, None, false);
    let mut pace = pace.counted_from(Some(now + 2));
    assert_eq!(
        reason(act(&mut pace, now + 2)),
        Some((SlowDown, Some(now + 1 + 8 * HOUR)))
    );
    assert_eq!(pace.lowered().map(|lowered| lowered.posts_a_day), Some(25));
    // A moment that has not come yet, after the clock was set back, changes nothing.
    let mut late = pace.counted_from(Some(now + HOUR));
    late.move_to(now + 3);
    assert!(late.counting(now + 3).opened.posts >= 100);
}
#[test]
fn a_record_with_the_choice_of_before_keeps_its_five_hundred() {
    assert_eq!(
        Speed::ALL.map(Speed::from_before),
        [Speed::Slow, Speed::Fast, Speed::Fast]
    );
    assert_eq!(
        Speed::ALL.map(Speed::for_before),
        [Speed::Slow, Speed::Slow, Speed::Normal]
    );
}
