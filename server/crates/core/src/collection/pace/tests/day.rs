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
    LoginPace::new(korea(0)).with(speed, long_hours(), Counted::new())
}
#[test]
fn the_morning_gets_two_fifths_of_the_day_and_the_evening_the_rest() {
    for (speed, morning, day) in [
        (Speed::Slow, 120, 300),
        (Speed::Normal, 200, 500),
        (Speed::Fast, 400, 1_000),
    ] {
        let mut pace = at(speed);
        let done = opened(&mut pace, korea(6), korea(12));
        assert_eq!(done, (morning, korea(13)), "{speed:?}");
        let (evening, next) = opened(&mut pace, korea(13), korea(22));
        assert_eq!(evening, day - morning, "{speed:?}");
        assert_eq!(next, korea(30) + GROUP + PERMIT_SECONDS);
    }
}
#[test]
fn eight_hours_give_what_the_specs_tell() {
    let window = |from: i64, to: i64| Window {
        from: from * 60,
        to: to * 60,
    };
    let windows = vec![window(8, 10), window(13, 15), window(18, 22)];
    for (speed, day) in [(Speed::Slow, 280), (Speed::Normal, 440), (Speed::Fast, 648)] {
        let hours = Hours {
            windows: windows.clone(),
            ..Hours::default()
        };
        let mut pace = LoginPace::new(korea(0)).with(speed, hours, Counted::new());
        let mut done = 0;
        for (from, to) in [(8, 10), (13, 15), (18, 22)] {
            done += opened(&mut pace, korea(from), korea(to)).0;
        }
        assert_eq!(done, day, "{speed:?}");
        let used = pace.used(korea(22));
        assert!(used.busiest_hour.posts <= speed.stage().posts[0].1);
    }
}
/// Neither all at once nor with a long wait after it.
#[test]
fn the_posts_of_hours_come_evenly() {
    for (speed, factor, apart) in [
        (Speed::Normal, 1, 59),
        (Speed::Fast, 1, 39),
        (Speed::Normal, 4, 231),
    ] {
        let mut pace = at_factor(factor).with(speed, Hours::off(), Counted::new());
        let (mut opened, mut now) = (Vec::new(), T);
        while now < T + WORK {
            let answer = act(&mut pace, now);
            if answer.granted {
                opened.push(now);
            }
            now = answer.wait.map_or(now + 5, |wait| wait.until.unwrap());
        }
        let hour = speed.stage().posts[1].1 / factor / 3;
        assert!(
            (hour - 2..=hour).contains(&(opened.len() as i64)),
            "{speed:?} {factor}: {}",
            opened.len()
        );
        for pair in opened.windows(2) {
            assert!(
                pair[1] - pair[0] <= apart + GROUP,
                "{speed:?} {factor}: {pair:?}"
            );
        }
        // Posts with many photos take longer than their part. What they left is there after them.
        let later = T + 6 * HOUR;
        let at_once = (POSTS_AT_ONCE / factor).max(1);
        assert_eq!(burst(&mut pace, later).0, at_once);
    }
}
#[test]
fn right_before_the_rest_nothing_begins_that_would_not_be_used() {
    let end = T + WORK;
    for wanted in [Wanted::Action, Wanted::List] {
        let asked = |now| {
            let mut pace = new();
            act(&mut pace, T);
            act(&mut pace, T + 25 * MINUTE);
            let answer = ask(&mut pace, now, wanted, Report::default());
            let photos = ask(&mut pace, now, Wanted::Photos, Report::default());
            let opened = pace.used(now).last_24_hours;
            (answer, photos.granted, opened.posts + opened.lists)
        };
        let (answer, _, count) = asked(end - LEAST_PERMIT);
        assert!(answer.granted);
        assert_eq!((answer.rest_at, count), (Some(end), 3));
        for before in 1..LEAST_PERMIT {
            let (answer, photos, count) = asked(end - before);
            // The rest is not shorter by it, and the open post may still be finished.
            assert_eq!(reason(answer), Some((Rest, Some(end - before + REST))));
            let again = asked(end - before + REST).0;
            assert_eq!(reason(again), Some((Rest, Some(end + REST))));
            assert_eq!((photos, count), (true, 2));
        }
        assert!(asked(end + REST).0.granted);
    }
}
#[test]
fn what_the_morning_left_is_there_in_the_evening() {
    for (began, morning) in [(11, 35), (13, 0)] {
        let mut pace = at(Speed::Slow);
        let done = opened(&mut pace, korea(began), korea(12));
        assert_eq!(done.0, morning);
        assert_eq!(
            opened(&mut pace, korea(13), korea(22)).0,
            300 - morning,
            "{began}"
        );
    }
}
#[test]
fn a_day_that_is_counted_anew_keeps_the_hour_and_the_wait() {
    let mut pace = LoginPace::new(korea(0)).with(Speed::Slow, Hours::off(), Counted::new());
    let (done, next) = opened(&mut pace, korea(0), korea(9));
    assert_eq!(done, 300);
    assert_eq!(next, korea(24) + GROUP + PERMIT_SECONDS);
    // Everything of the day is there again, and nothing of the hour.
    let now = korea(9);
    let counted = pace.counting(now);
    assert_eq!((counted.opened.posts, counted.posts), (300, 300));
    let lists = pace.lists().clone();
    let full = pace.used(now).last_hour.posts;
    let mut pace = pace.counted_from(Some(now));
    assert_eq!(pace.counting(now).opened, Opened::default());
    assert_eq!(pace.counting(now).from, Some(now));
    assert_eq!(pace.used(now).last_24_hours.posts, 300);
    let mut hour = 0;
    while act(&mut pace, now).granted {
        hour += 1;
    }
    assert!(hour <= 40 - full && hour <= 2, "{hour} beside {full}");
    // The wait after a 429 and the lowered limit stay.
    let mut pace = pace.with(Speed::Slow, Hours::off(), lists);
    pace.slow_down(now + 1, (MAC, Uuid::new_v4()), 0, None, false);
    let mut pace = pace.counted_from(Some(now + 2));
    assert_eq!(
        reason(act(&mut pace, now + 2)),
        Some((SlowDown, Some(now + 1 + 8 * HOUR)))
    );
    assert_eq!(pace.lowered().map(|lowered| lowered.posts_a_day), Some(75));
    // A moment that has not come yet, after the clock was set back, changes nothing.
    let mut late = pace.counted_from(Some(now + HOUR));
    late.move_to(now + 3);
    assert!(late.counting(now + 3).opened.posts >= 300);
}
#[test]
fn a_record_with_the_choice_of_before_keeps_its_five_hundred() {
    assert_eq!(
        Speed::ALL.map(Speed::from_before),
        [Speed::Slow, Speed::Normal, Speed::Normal]
    );
    assert_eq!(
        Speed::ALL.map(Speed::for_before),
        [Speed::Slow, Speed::Normal, Speed::Normal]
    );
}
/// An hour of many lists and few posts does not hide one of more posts.
#[test]
fn the_most_posts_of_an_hour_are_never_fewer_than_those_of_the_last() {
    let mut pace = new();
    for n in 0..80 {
        assert!(ask(&mut pace, T + n, Wanted::List, Report::default()).granted);
    }
    let after = T + 2 * HOUR;
    let posts = burst(&mut pace, after).0;
    let used = pace.used(after + 60);
    assert!(posts > 0 && posts < 80);
    assert_eq!(used.last_hour, Opened { posts, lists: 0 });
    assert_eq!(used.busiest_hour, Opened { posts, lists: 80 });
    // What a server from before kept of the day.
    for day in &mut pace.days {
        day.busiest_hour = Opened {
            posts: 0,
            lists: 80,
        };
    }
    assert_eq!(pace.used(after + 60).busiest_hour, used.busiest_hour);
}
#[test]
fn the_day_is_set_aside_until_a_time_and_then_counts_what_was_opened() {
    let free = Hours {
        free_until: Some(korea(13)),
        day_free_until: Some(korea(13)),
        ..Hours::default()
    };
    let mut pace = with_hours(free.clone());
    pace.speed = Speed::Normal;
    let mut opened = Vec::new();
    let mut now = korea(3);
    while now < korea(13) {
        let answer = act(&mut pace, now);
        if answer.granted {
            opened.push(now);
        }
        now = answer.wait.map_or(now + 5, |wait| wait.until.unwrap());
    }
    assert!(opened.len() > 500);
    for at in &opened {
        let within = |span| opened.iter().filter(move |t| (*at..at + span).contains(*t));
        assert!(within(HOUR).count() <= 60 && within(3 * HOUR).count() <= 170);
    }
    // At 13 o'clock more than 500 were opened. Nothing is, before fewer are in 24 hours.
    let asked = opened[opened.len() - 1] + 60;
    assert!(asked < now);
    let again = act(&mut pace, now).wait.unwrap().until.unwrap();
    assert_eq!(again, korea(34));
    assert!(!act(&mut pace, again - 1).granted);
    assert!(act(&mut pace, again).granted);
    let day = opened.iter().filter(|t| **t > again - DAY).count();
    assert!(day < 500, "{day}");

    // A login that was slowed down keeps the limit of the day.
    let mut pace = with_hours(free);
    let hand = Report {
        by_hand: 600,
        ..Report::default()
    };
    ask(&mut pace, korea(-1), Wanted::Nothing, hand);
    assert!(act(&mut pace, korea(3)).granted);
    let sign = Report {
        sign: Some(pace.change),
        ..Report::default()
    };
    assert!(!ask(&mut pace, korea(3) + 60, Wanted::Action, sign).granted);
}
#[test]
fn chosen_profiles_leave_a_fifth_of_every_window_to_the_others() {
    let mut pace = with_hours(long_hours());
    let mut opened = Vec::new();
    let mut now = korea(6);
    // 400 of 1,000 posts are for the morning, and all of them until the evening ends.
    for (end, most) in [(12, 320), (22, 800)] {
        while now < korea(end) {
            pace = pace
                .clone()
                .with_chosen(pace.of_chosen().clone(), true, now);
            let answer = act(&mut pace, now);
            if answer.granted {
                opened.push(now);
            }
            now = answer.wait.map_or(now + 5, |wait| wait.until.unwrap());
        }
        assert_eq!((opened.len(), now > korea(end)), (most, true));
        // Another computer still gets its part of the same window.
        let limit = |chosen| {
            let at = korea(end) - MINUTE;
            let of_chosen = pace.of_chosen().clone();
            let pace = pace.clone().with_chosen(of_chosen, chosen, at);
            pace.day_until(false, at)
        };
        assert!(limit(true) >= Some(korea(end)) && limit(false).is_none());
    }
}
