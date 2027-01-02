//! Nothing is collected at night, and each computer begins its day at a time of its own.
use super::*;
use crate::contracts::web::{FreeChange, HoursChange, HoursState, SpeedChange, SpeedState};

/// What is stored is one of these, and maybe something that set it aside.
fn stored_hours() -> [Hours; 4] {
    let hours = Hours {
        windows: vec![
            Window { from: 420, to: 600 },
            Window { from: 780, to: 900 },
            Window {
                from: 1_080,
                to: 1_440,
            },
        ],
        ..Hours::default()
    };
    let free = Hours {
        free_until: Some(korea(48)),
        day_free_until: Some(korea(24)),
        ..hours.clone()
    };
    [Hours::off(), Hours::default(), hours, free]
}
/// Today's start of this computer with the whole day.
fn begins(computer: Uuid) -> i64 {
    Hours::off().of(computer).opens(korea(0))
}
fn state(hours: Hours, now: i64) -> HoursState {
    HoursState::new(hours, now)
}

#[test]
fn the_night_is_closed_for_all_but_the_photos_of_the_open_post() {
    for hours in stored_hours() {
        for now in [korea(0), korea(3), korea(8) - 1, korea(22), korea(24) - 1] {
            let mut pace = with_hours(hours.clone().of(MAC));
            let opens = hours.clone().of(MAC).opens(now);
            let day = if now < korea(12) { 0 } else { 24 };
            // Who begins after the first window ended waits for the second one.
            let second = hours.windows.len() > 1 && opens == korea(day + 13);
            assert!((korea(day + 8)..=korea(day + 10)).contains(&opens) || second);
            for wanted in [Wanted::Action, Wanted::List, Wanted::Nothing] {
                let closed = ask(&mut pace, now, wanted, Report::default());
                assert_eq!(reason(closed), Some((Limit, Some(opens))));
                let told = pace.told(closed.wait.unwrap(), now);
                assert_eq!(told.1, Some(Limited::Hours));
            }
            assert!(ask(&mut pace, now, Wanted::Photos, Report::default()).granted);
        }
        // The last permits of the day are used before it ends.
        let pace = with_hours(hours.of(MAC));
        assert!(act(&mut pace.clone(), korea(22) - PERMIT_SECONDS - 1).granted);
        for wanted in [Wanted::Action, Wanted::List] {
            let late = korea(22) - PERMIT_SECONDS;
            let closed = ask(&mut pace.clone(), late, wanted, Report::default());
            let wait = closed.wait.unwrap();
            assert_eq!(wait.until, Some(pace.hours.opens(korea(22))));
            assert_eq!(pace.told(wait, late).1, Some(Limited::Hours));
        }
    }
}
#[test]
fn nothing_opens_the_night_also_not_developer_mode() {
    for now in [korea(1), korea(23)] {
        let mut pace = with_hours(split_hours().of(MAC));
        pace.develop(now).unwrap();
        let until = pace.developing();
        let mut pace = pace.with_developing(until, now);
        let opens = Hours::off().of(MAC).opens(now);
        assert_eq!(
            reason(act(&mut pace, now)),
            Some((Limit, Some(pace.hours.opens(now))))
        );
        // What the owner chose counts again by then.
        assert!(pace.hours.opens(now) >= opens);
    }
    // By day it does what it did.
    let mut pace = with_hours(split_hours().of(MAC));
    assert!(!act(&mut pace, korea(14)).granted);
    pace.develop(korea(14)).unwrap();
    let until = pace.developing();
    let mut pace = pace.with_developing(until, korea(14));
    assert!(act(&mut pace, korea(14)).granted);
}
#[test]
fn a_day_that_was_full_yesterday_is_not_what_the_night_is_told_as() {
    let mut pace = with_hours(Hours::off().by_day());
    pace.speed = Speed::Normal;
    // The first posts of yesterday leave the last 24 hours before this computer begins.
    for hour in 8..12 {
        looking::count(&mut pace.actions, korea(hour - 24), 125);
    }
    let now = korea(2);
    assert!(pace.day_until(false, now).unwrap() < begins(MAC));
    let own = pace.as_told_to(MAC);
    let wait = own.look(now, Wanted::Nothing, false).wait.unwrap();
    assert_eq!(wait.until, Some(begins(MAC)));
    assert_eq!(own.told(wait, now), (wait, Some(Limited::Hours)));
}
#[test]
fn a_day_that_is_full_beyond_the_beginning_is_told_as_the_night_until_morning() {
    let mut pace = with_hours(Hours::off().of(MAC));
    pace.speed = Speed::Normal;
    looking::count(&mut pace.actions, korea(-12), 500);
    let told = |pace: &LoginPace, now| {
        let wait = pace.look(now, Wanted::Action, false).wait.unwrap();
        assert!(wait.until.unwrap() >= korea(12));
        pace.told(wait, now)
    };
    for now in [korea(-2), korea(3), korea(8) - 1] {
        assert_eq!(told(&pace, now).1, Some(Limited::Hours));
    }
    assert_eq!(told(&pace, korea(11)).1, Some(Limited::Day));
    // While a refusal lasts, that is the reason.
    pace.wait_until = Some(korea(5));
    assert_eq!(told(&pace, korea(3)).0.reason, SlowDown);
}
#[test]
fn each_computer_hears_its_own_beginning() {
    assert_ne!(begins(MAC), begins(PC));
    let pace = with_hours(Hours::off().by_day());
    for computer in [MAC, PC] {
        let mut own = pace.as_told_to(computer);
        let opens = begins(computer);
        assert_eq!(
            own.posts_from(korea(4)),
            Some((opens, Some(Limited::Hours)))
        );
        assert!(!act(&mut own.clone(), opens - 1).granted);
        assert!(act(&mut own, opens).granted);
        // What an app puts beside each other: the wait, the hours and the next post.
        let hours = Hours::off().of(computer);
        let logins = Logins::new([pace.as_told_to(computer)], korea(4));
        let speed = SpeedState::new(Speed::Normal, state(hours, korea(4)), logins);
        assert_eq!(speed.hours.opens_at, speed.posts_from);
        assert_eq!(speed.posts_limit, Some(Limited::Hours));
        assert_eq!(speed.posts_from.unwrap().utc().timestamp(), opens);
    }
}
#[test]
fn the_hours_are_told_as_they_count() {
    let day = [crate::base::hours::BY_DAY];
    let [off, whole, before, free] = stored_hours().map(Hours::by_day);
    for hours in [off, whole] {
        let hours = Hours {
            free_until: Some(korea(40)),
            ..hours
        };
        let told = state(hours, korea(12));
        assert_eq!((told.on, &told.windows[..]), (true, &day[..]));
        // There is nothing that could be set aside.
        assert_eq!((told.free_until, told.opens_at), (None, None));
    }
    let told = state(before.clone(), korea(23));
    let times: Vec<_> = told.windows.iter().map(|w| (w.from, w.to)).collect();
    assert_eq!(times, [(480, 600), (780, 900), (1_080, 1_320)]);
    assert_eq!(told.opens_at.unwrap().utc().timestamp(), korea(32));
    let told = state(free, korea(12));
    assert_eq!(told.free_until.unwrap().utc().timestamp(), korea(48));
    assert_eq!((told.windows.len(), told.opens_at), (3, None));
}
#[test]
fn a_change_from_before_is_taken_and_kept_to_the_day() {
    let after =
        |change: SpeedChange, before: Hours, now| change.hours_after(before, now, None).unwrap();
    let hours = |on, windows| SpeedChange {
        hours: Some(HoursChange { on, windows }),
        ..SpeedChange::default()
    };
    let free = |free| SpeedChange {
        free: Some(free),
        ..SpeedChange::default()
    };
    let now = korea(23);
    // An older screen turns the hours off, or chooses the whole day.
    let whole = vec![Window { from: 0, to: 1_440 }];
    for change in [hours(false, None), hours(true, Some(whole))] {
        let hours = after(change, split_hours().by_day(), now).unwrap();
        assert_eq!(hours, Hours::default().by_day());
        assert_eq!(hours.opens(now), korea(32));
    }
    // Stored before, and only turned on again.
    let [_, _, before, _] = stored_hours();
    let off = Hours {
        on: false,
        ..before.by_day()
    };
    let hours = after(hours(true, None), off, now).unwrap();
    assert!(hours.windows.iter().all(Window::is_by_day));
    // At night there is nothing that one more time could open.
    let split = split_hours().by_day();
    assert_eq!(after(free(FreeChange::Once), split.clone(), now), None);
    assert_eq!(after(free(FreeChange::Once), split.clone(), korea(7)), None);
    let once = after(free(FreeChange::Once), split.clone(), korea(14)).unwrap();
    assert_eq!(once.free_until, Some(korea(17)));
    assert_eq!(once.opens(korea(14)), korea(14));
    let until = chrono::DateTime::from_timestamp(korea(60), 0).unwrap();
    let long = after(free(FreeChange::Until(until.into())), split, now).unwrap();
    assert_eq!(long.opens(now), korea(32));
    assert_eq!(long.opens(korea(38)), korea(38));
}
/// 713 posts of a list were known at a quarter of the pace, and the next one shows only after 63
/// loads. An update had closed its page at six minutes past nine in the evening.
#[test]
fn a_long_list_that_the_evening_cuts_off_waits_for_the_morning_and_is_read_then() {
    let hours = Hours::off().of(MAC);
    let mut pace = with_hours(hours.clone()).with(Speed::Normal, hours, Counted::new());
    (pace.factor, pace.floor) = (4, 4);
    // Reads so many, as an app does that keeps its page for an hour at most.
    let read = |pace: &mut LoginPace, mut now: i64, lists: i64| {
        for _ in 0..lists {
            while let Some(wait) = ask(pace, now, Wanted::List, Report::default()).wait {
                let until = wait.until.unwrap();
                assert!(until - now <= HOUR, "{}", until - now);
                now = until;
            }
            now += 35;
        }
        now
    };
    read(&mut pace, korea(19), 9);
    let begun = korea(20) + 26 * MINUTE;
    let cut_off = read(&mut pace, begun, 25);
    let evening = korea(21) + 6 * MINUTE;
    assert!(cut_off < evening);
    let ahead = pace.tell_ahead(evening, MAC, false, None);
    let morning = pace.hours.opens(korea(22));
    for (loads, from) in [(20, evening), (63, morning)] {
        let time = when_it_fits(&ahead, loads).unwrap();
        assert_eq!(evening + time.in_seconds, from, "{ahead:?}");
    }
    // No limit is full: the posts need not wait for that.
    assert!(act(&mut pace.clone(), evening).granted);
    // It does not hear the same again in the morning, and gets to what is new.
    let ahead = pace.tell_ahead(morning, MAC, false, Some(63));
    assert_eq!(when_it_fits(&ahead, 63).unwrap().in_seconds, 0, "{ahead:?}");
    assert!(read(&mut pace, morning, 63) < morning + 3 * HOUR);
}
