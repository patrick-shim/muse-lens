//! What the owner is told about the logins.
use super::*;

#[test]
fn the_limits_that_hold_now_say_why_they_are_lower() {
    assert_eq!(new().lowered(), None);
    let mut pace = new();
    let round = act(&mut pace, T).round;
    pace.slow_down(T, (MAC, Uuid::new_v4()), round, None, false);
    let refused = |posts_a_day| {
        Some(Lowered {
            posts_a_day,
            refused: true,
        })
    };
    let whole = pace.speed.posts_a_day();
    assert_eq!(pace.lowered(), refused(whole / FACTOR_AFTER_429));
    let share = pace.lowered().unwrap().share(200, pace.speed);
    assert_eq!(share, 200 / FACTOR_AFTER_429);
    // Slow pages alone are not a refusal.
    let slow = LoginPace {
        factor: 2,
        floor: 1,
        ..new()
    };
    assert_eq!(slow.lowered().map(|lowered| lowered.refused), Some(false));
}

#[test]
fn a_list_can_go_on_long_before_the_next_post() {
    let mut pace = new();
    assert_eq!(pace.posts_from(T), None);
    // More posts than the lowered limit has, half a day ago.
    count_posts(&mut pace, T - 12 * HOUR, 400);
    pace.floor = FACTOR_AFTER_429;
    pace.factor = FACTOR_AFTER_429;
    let (from, limit) = pace.posts_from(T).unwrap();
    assert_eq!(limit, Some(Limited::DayLowered));
    assert!(
        (T + 11 * HOUR..=T + 13 * HOUR).contains(&from),
        "{}",
        from - T
    );
    assert!(ask(&mut pace.clone(), T, Wanted::List, Report::default()).granted);
    let logins = |paces: &[&LoginPace]| Logins::new(paces.iter().copied().cloned(), T);
    let one = logins(&[&pace, &new()]);
    assert_eq!((one.used.len(), one.posts_from), (1, pace.posts_from(T)));
    assert_eq!(one.lowered, pace.lowered());
    // Two logins have two times, and it is not known which one goes on.
    assert_eq!(logins(&[&pace, &pace]).posts_from, None);
}
fn count_posts(pace: &mut LoginPace, at: i64, posts: i64) {
    looking::count(&mut pace.actions, at, posts);
}

#[test]
fn a_full_day_stays_the_reason_until_its_last_minute() {
    let told = |pace: &mut LoginPace, now| {
        let wait = act(pace, now).wait.unwrap();
        (wait.until.unwrap() - now, pace.limited(&wait, now))
    };
    let mut pace = new();
    count_posts(&mut pace, T, 1_000);
    let (left, limit) = told(&mut pace, T + HOUR);
    assert!(left > 22 * HOUR);
    assert_eq!(limit, Some(Limited::Day));
    let end = T + HOUR + left;
    for before in [40 * 60, 60, 1] {
        let now = end - before;
        assert_eq!(told(&mut pace, now), (before, Some(Limited::Day)));
    }
    assert!(act(&mut pace, end).granted);

    // After a refusal fewer are left, and that is told.
    let mut pace = at_factor(FACTOR_AFTER_429);
    count_posts(&mut pace, T, 1_000 / FACTOR_AFTER_429);
    let (left, _) = told(&mut pace, T + HOUR);
    let soon = told(&mut pace, T + HOUR + left - 40 * 60);
    assert_eq!(soon, (40 * 60, Some(Limited::DayLowered)));
}

#[test]
fn a_refusal_is_the_reason_also_when_the_day_lasts_longer() {
    let mut pace = new();
    count_posts(&mut pace, T, 500);
    let round = act(&mut pace, T + 60).round;
    pace.slow_down(T + 60, (MAC, Uuid::new_v4()), round, None, false);
    let end = pace.refused_until(T + 60).unwrap();
    let logins = |now| Logins::new([pace.clone()], now).refused_until;
    assert_eq!((logins(end - 1), logins(end)), (Some(end), None));
    let told = |now| {
        let wait = act(&mut pace.clone(), now).wait.unwrap();
        let (shown, limit) = pace.told(wait, now);
        assert_eq!((wait.reason, shown.until), (WaitReason::Limit, wait.until));
        (shown.reason, limit)
    };
    assert_eq!(told(end - 1), (SlowDown, None));
    assert_eq!(told(end), (WaitReason::Limit, Some(Limited::DayLowered)));
}

#[test]
fn a_shorter_limit_is_not_told_as_the_day() {
    let limit = |pace: &mut LoginPace, now| {
        let wait = act(pace, now).wait.unwrap();
        pace.limited(&wait, now)
    };
    // As many as an hour may have, and the day has room.
    let mut pace = new();
    count_posts(&mut pace, T, 150);
    assert_eq!(limit(&mut pace, T + 20 * 60), None);
    // The rest after work is no limit at all.
    let rest = Wait {
        reason: Rest,
        until: Some(T + 60),
    };
    assert_eq!(pace.limited(&rest, T), None);
    // The owner's hours, long before they open and right before it.
    let mut pace = with_hours(Hours::default());
    for now in [korea(3), korea(10) - 60] {
        assert_eq!(limit(&mut pace, now), Some(Limited::Hours));
    }
    // The day is set aside: the limit of three hours lasts until after the hours.
    let mut pace = with_hours(Hours {
        day_free_until: Some(korea(23)),
        ..Hours::default()
    });
    count_posts(&mut pace, korea(11), 1_000);
    assert_eq!(limit(&mut pace, korea(11) + 60), Some(Limited::Hours));
}

#[test]
fn a_post_that_is_due_after_the_open_hours_waits_for_the_next_ones() {
    // 10 to 13 and 17 to 22 o'clock, slowed down by a refusal.
    let slowed = || LoginPace {
        floor: FACTOR_AFTER_429,
        ..at_factor(FACTOR_AFTER_429).with(Speed::Normal, Hours::default(), Counted::new())
    };
    let end = korea(13);
    let next = |opened, now| {
        let mut pace = slowed();
        count_posts(&mut pace, now - 30, opened);
        pace.posts_from(now)
    };
    assert_eq!(next(1, end - 180), Some((korea(17), Some(Limited::Hours))));
    // Before that it is only the time between two posts.
    let (from, limit) = next(1, end - 600).unwrap();
    assert!(from < end && limit.is_none());
    // The part of the day for these hours is used up, long before they end.
    assert_eq!(
        next(60, korea(11)),
        Some((korea(17), Some(Limited::DayLowered)))
    );
}

#[test]
fn the_owner_takes_back_what_a_429_left() {
    let mut pace = new().with(Speed::Normal, Hours::off(), Counted::new());
    let slow_down = |pace: &mut LoginPace, now, round| {
        pace.slow_down(now, (MAC, Uuid::new_v4()), round, None, false)
    };
    assert!(!pace.lift_slowdown());
    let until = slow_down(&mut pace, T, 0).wait.unwrap().until.unwrap();
    // The wait itself stays, and so does what was counted.
    assert!(pace.lift_slowdown());
    assert_eq!(
        reason(act(&mut pace, T + HOUR)),
        Some((SlowDown, Some(until)))
    );
    assert_eq!(pace.lowered(), None);
    let mut pace = stored(&pace).with(Speed::Normal, Hours::off(), Counted::new());
    assert_eq!(burst(&mut pace, until).0, 5);
    // The next one slows down like the first one.
    let round = pace.round();
    slow_down(&mut pace, until + HOUR, round);
    assert_eq!(pace.lowered().unwrap().posts_a_day, 125);
}
