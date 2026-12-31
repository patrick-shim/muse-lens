use super::*;
use crate::base::hours::Hours;
use WaitReason::*;

mod ahead;
mod day;
mod developing;
mod together;
mod told;

const MINUTE: i64 = 60;
const HOUR: i64 = 3_600;
/// An ordinary time of the server's clock.
const T: i64 = 1_800_000_000;
const MAC: Uuid = Uuid::from_u128(1);
const PC: Uuid = Uuid::from_u128(2);

struct Rng(u64);
impl Rng {
    fn below(&mut self, most: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as i64
    }
}
fn new() -> LoginPace {
    LoginPace::new(T).with(Speed::Fast, Hours::off(), Counted::new())
}
/// A login that never had a sign, for example.
fn at_factor(factor: i64) -> LoginPace {
    LoginPace {
        factor,
        floor: factor,
        ..new()
    }
}
fn ask(pace: &mut LoginPace, now: i64, wanted: Wanted, report: Report) -> Allowance {
    pace.ask(now, (MAC, Uuid::new_v4()), wanted, false, report)
}
fn act(pace: &mut LoginPace, now: i64) -> Allowance {
    ask(pace, now, Wanted::Action, Report::default())
}
fn reason(allowance: Allowance) -> Option<(WaitReason, Option<i64>)> {
    allowance.wait.map(|wait| (wait.reason, wait.until))
}
/// Actions until the first refusal, a second apart.
fn burst(pace: &mut LoginPace, start: i64) -> (i64, Allowance) {
    (0..)
        .find_map(|n| {
            let allowance = act(pace, start + n);
            (!allowance.granted).then_some((n, allowance))
        })
        .unwrap()
}
/// Work without a pause of its own for this long. Follows every wait.
fn work(pace: &mut LoginPace, start: i64, seconds: i64) -> i64 {
    let mut now = start;
    while now < start + seconds {
        now = match act(pace, now).wait {
            Some(wait) => wait.until.unwrap(),
            None => now + 20,
        };
    }
    now
}
fn stored(pace: &LoginPace) -> LoginPace {
    let text = serde_json::to_string(pace).unwrap();
    let read = serde_json::from_str::<LoginPace>(&text).unwrap();
    // The speed is no part of the record. The server reads it from the owner's choice.
    LoginPace {
        speed: pace.speed,
        ..read.checked().unwrap()
    }
}

#[test]
fn values_equal_the_specification() {
    let stages = Speed::ALL.map(Speed::stage);
    assert_eq!(
        stages.map(|stage| stage.posts.map(|(_, most)| most)),
        [[15, 60, 300], [25, 100, 500], [35, 150, 1_000]]
    );
    assert_eq!(
        stages.map(|stage| (stage.lists_a_day, stage.lists_in_a_row)),
        [(250, 42), (400, 70), (500, 84)]
    );
    assert_eq!(Speed::default(), Speed::Normal);
    assert_eq!((LIST_REST, LISTS_A_DAY), (5 * MINUTE, 500));
    assert_eq!(SLOW_FACTOR, 2);
    assert_eq!((WORK, REST), (50 * MINUTE, 10 * MINUTE));
    assert_eq!((FACTOR_AFTER_429, FACTOR_MOST), (4, 8));
    assert_eq!((FACTOR_FALLS_AFTER, FLOOR_FALLS_AFTER_DAYS), (HOUR, 7));
    assert_eq!(
        (SIGN_LOADS, SIGN_MILLISECONDS, SIGN_TIMES_USUAL, SIGN_ERRORS),
        (10, 4_000, 2, 3)
    );
    assert_eq!((USUAL_LOADS, USUAL_SECONDS), (50, 7 * 24 * HOUR));
    assert_eq!(KEEP_JOB_WAIT, 10 * MINUTE);
}
#[test]
fn every_factor_divides_the_limits_rounded_down() {
    for (factor, most) in [(1, 35), (2, 17), (4, 8), (8, 4)] {
        let (done, refused) = burst(&mut at_factor(factor), T);
        assert_eq!(done, most);
        let (why, until) = reason(refused).unwrap();
        assert_eq!(why, Limit);
        // The first group is over, although its last permit was used late.
        assert_eq!(until, Some(T + GROUP + PERMIT_SECONDS + 600));
    }
}
#[test]
fn the_wait_for_a_limit_ends_when_the_server_says() {
    let mut pace = at_factor(1);
    let (_, refused) = burst(&mut pace, T);
    let until = refused.wait.unwrap().until.unwrap();
    assert!(!act(&mut pace, until - 1).granted);
    assert!(act(&mut pace, until).granted);
}
#[test]
fn gentler_doubles_the_factor_for_the_computer_that_asks() {
    for (factor, shown, most) in [(1, 2, 15), (2, 4, 7), (4, 8, 3), (8, 8, 1)] {
        let mut pace = at_factor(factor);
        let mut done = 0;
        loop {
            let asked = (MAC, Uuid::new_v4());
            let one = pace.ask(T + done, asked, Wanted::Action, true, Report::default());
            assert_eq!(one.factor, shown);
            if !one.granted {
                break;
            }
            done += 1;
        }
        assert_eq!(done, most);
        assert_eq!(pace.factor, factor);
    }
}
#[test]
fn a_speed_changes_the_limits_and_never_a_wait() {
    let at = |speed, factor| at_factor(factor).with(speed, Hours::off(), Counted::new());
    for (speed, factor, shown, most) in [
        (Speed::Slow, 1, 2, 15),
        (Speed::Normal, 1, 1, 25),
        (Speed::Fast, 1, 1, 35),
        (Speed::Fast, 4, 4, 8),
        (Speed::Normal, 4, 4, 6),
        (Speed::Slow, 4, 8, 3),
        (Speed::Slow, 8, 8, 1),
    ] {
        let mut pace = at(speed, factor);
        assert_eq!(
            ask(&mut pace, T, Wanted::Nothing, Report::default()).factor,
            shown
        );
        assert_eq!(burst(&mut pace, T).0, most, "{speed:?} {factor}");
    }
    // After a 429 every speed begins with a quarter of its day.
    assert_eq!(
        Speed::ALL.map(|speed| at(speed, 4).post_limits(false)[2].1),
        [75, 125, 250]
    );
    // No speed allows more than the next one, however slow the pace is.
    for factor in 1..=8 {
        let [slow, normal, fast] = Speed::ALL.map(|speed| at(speed, factor).post_limits(false));
        for ((slow, normal), fast) in slow.iter().zip(normal).zip(fast) {
            assert!(1 <= slow.1 && slow.1 <= normal.1 && normal.1 <= fast.1);
        }
    }
    // Together with the gentler setting of an app the slow choice counts once.
    let asked = (MAC, Uuid::new_v4());
    let gentler = at(Speed::Slow, 1).ask(T, asked, Wanted::Nothing, true, Report::default());
    assert_eq!(gentler.factor, 2);
    for speed in Speed::ALL {
        let mut pace = at(speed, 1);
        act(&mut pace, T);
        assert_eq!(reason(act(&mut pace, T + WORK)).unwrap().0, Rest);
        let refused = pace.slow_down(T + WORK, asked, 0, None, false);
        assert_eq!(reason(refused), Some((SlowDown, Some(T + WORK + 8 * HOUR))));
    }
}
#[test]
fn another_speed_holds_from_the_next_question_and_keeps_the_counts() {
    let mut pace = new().with(Speed::Normal, Hours::off(), Counted::new());
    assert_eq!(burst(&mut pace, T).0, 25);
    let lists = pace.lists().clone();
    let mut pace = pace.with(Speed::Fast, Hours::off(), lists.clone());
    assert_eq!(burst(&mut pace, T + 40).0, 10);
    let mut pace = pace.with(Speed::Slow, Hours::off(), lists);
    assert!(!act(&mut pace, T + 70).granted);
}
#[test]
fn lists_and_pages_have_limits_of_their_own() {
    let list = |pace: &mut LoginPace, now| ask(pace, now, Wanted::List, Report::default());
    let mut pace = new();
    for n in 0..84 {
        assert!(list(&mut pace, T + n).granted);
    }
    assert_eq!(reason(list(&mut pace, T + 84)).unwrap().0, Limit);
    assert_eq!(burst(&mut pace, T + 85).0, 35);
    let used = pace.used(T + 120);
    let both = Opened {
        posts: 35,
        lists: 84,
    };
    assert_eq!((used.last_hour, used.last_24_hours), (both, both));
    let later = pace.used(T + 2 * HOUR);
    assert_eq!(
        (later.last_hour, later.last_24_hours, later.busiest_hour),
        (Opened::default(), both, both)
    );
    // An earlier server reads the login without the lists, and this one adds them again.
    let login = serde_json::to_value(&pace).unwrap();
    assert!(login.get("lists").is_none() && login.get("speed").is_none());
    let mut again = stored(&pace).with(Speed::Fast, Hours::off(), pace.lists().clone());
    assert_eq!(again, pace);
    assert!(!list(&mut again, T + 120).granted);
}
#[test]
fn the_mixed_counts_of_an_earlier_server_are_taken_apart_once() {
    // Sixteen hours with 64 of both each, as an app with an earlier server counted them.
    let mut pace = new();
    for hour in 0..16 {
        for n in 0..64 {
            count(&mut pace.actions, T + hour * HOUR + n * 50, 1);
        }
    }
    let now = T + 16 * HOUR;
    let by_hand = Report {
        by_hand: 20,
        ..Report::default()
    };
    ask(&mut pace, now, Wanted::Nothing, by_hand);
    let mixed = pace.used(now).last_24_hours;
    assert!(mixed.lists == 0 && mixed.posts > 1_000);
    assert!(!act(&mut pace.clone(), now + 1).granted);
    // Five posts in each hour, told a little after they were opened. One time is from before
    // the record, and one post is known twice.
    let mut opened: Vec<_> = (0..80).map(|n| T + n / 5 * HOUR + n % 5 * 60 + 9).collect();
    opened.push(T - HOUR);
    opened.push(opened[7]);
    let apart = pace.clone().with_lists_apart(opened);
    let used = apart.used(now).last_24_hours;
    assert_eq!((used.posts, used.lists), (101, mixed.posts - 101));
    for hour in 0..16 {
        let from = T + hour * HOUR;
        let posts = apart.actions.iter();
        let posts = posts.filter(|(at, _)| (from..from + 5 * 60).contains(at));
        assert!(posts.map(|(_, count)| count).sum::<i64>() >= 5);
    }
    let all = |pace: &LoginPace| {
        let mut all: Vec<_> = pace.actions.iter().chain(&pace.lists).copied().collect();
        all.sort_unstable();
        all.dedup_by(|next, group| {
            let same = next.0 == group.0;
            group.1 += if same { next.1 } else { 0 };
            same
        });
        all
    };
    assert_eq!(all(&apart), all(&pace));
    let mut apart = stored(&apart).with(Speed::Fast, Hours::off(), apart.lists().clone());
    assert!(act(&mut apart, now + 1).granted);
    // More posts than counts, or none at all, only decide where the same counts are.
    let every = pace.clone().with_lists_apart(vec![now; 5_000]);
    assert_eq!(every, pace);
    let none = pace.clone().with_lists_apart(Vec::new());
    assert_eq!(none.used(now).last_24_hours.posts, 20);
    assert_eq!(new().with_lists_apart(vec![T]), new());
}
#[test]
fn photos_and_reports_cost_no_permit_but_photos_rest_too() {
    let mut pace = at_factor(8);
    burst(&mut pace, T);
    let photos = ask(&mut pace, T + 5, Wanted::Photos, Report::default());
    assert!(photos.granted);
    assert_eq!(photos.rest_at, Some(T + WORK));
    let nothing = ask(&mut pace, T + 6, Wanted::Nothing, Report::default());
    assert!(!nothing.granted);
    assert_eq!(nothing.wait.unwrap().reason, Limit);
    let resting = ask(&mut pace, T + WORK, Wanted::Photos, Report::default());
    assert_eq!(reason(resting), Some((Rest, Some(T + WORK + REST))));
}
#[test]
fn fifty_minutes_of_work_and_ten_of_rest_for_all_computers_together() {
    let mut pace = at_factor(1);
    assert_eq!(act(&mut pace, T).rest_at, Some(T + 50 * MINUTE));
    let late = T + 50 * MINUTE - 1;
    let pc = |pace: &mut LoginPace, now| {
        let asked = (PC, Uuid::new_v4());
        pace.ask(now, asked, Wanted::Action, false, Report::default())
    };
    // A computer that starts late rests with the other one.
    assert_eq!(pc(&mut pace, late).rest_at, Some(T + 50 * MINUTE));
    for now in [late + 1, T + 60 * MINUTE - 1] {
        assert_eq!(
            reason(pc(&mut pace, now)),
            Some((Rest, Some(T + 60 * MINUTE)))
        );
        assert!(!act(&mut pace, now).granted);
    }
    let again = act(&mut pace, T + 60 * MINUTE);
    assert_eq!(again.rest_at, Some(T + 110 * MINUTE));
    // Photos alone are work as well.
    let mut pace = at_factor(1);
    ask(&mut pace, T, Wanted::Photos, Report::default());
    assert_eq!(reason(act(&mut pace, T + WORK)).unwrap().0, Rest);
}
#[test]
fn what_the_owner_does_is_counted_and_only_the_program_waits() {
    let mut pace = at_factor(1);
    let by_hand = Report {
        by_hand: 34,
        requests: 400,
        ..Report::default()
    };
    ask(&mut pace, T, Wanted::Nothing, by_hand);
    assert!(pace.work_started_at.is_none());
    assert!(act(&mut pace, T).granted);
    assert_eq!(act(&mut pace, T).wait.unwrap().reason, Limit);
    // More than any limit is still only a wait.
    ask(
        &mut pace,
        T + 1,
        Wanted::Nothing,
        Report {
            by_hand: 1_000,
            ..by_hand
        },
    );
    let until = act(&mut pace, T + 2).wait.unwrap().until.unwrap();
    assert!(until > T + 24 * HOUR && act(&mut pace, until).granted);
    let day = &pace.days[0];
    assert_eq!((day.by_hand, day.requests, day.actions), (1_034, 800, 1));
}
#[test]
fn a_repeated_question_costs_a_permit_but_its_report_counts_once() {
    let mut pace = at_factor(1);
    let asked = (MAC, Uuid::new_v4());
    let report = Report {
        by_hand: 5,
        requests: 7,
        sign: Some(0),
        progress: None,
    };
    for _ in 0..2 {
        assert!(pace.ask(T, asked, Wanted::Action, false, report).granted);
    }
    assert_eq!(pace.actions, [(T, 7)]);
    assert_eq!((pace.days[0].requests, pace.factor), (7, 2));
}

#[test]
fn a_new_login_starts_at_the_normal_pace() {
    let mut pace = new();
    assert_eq!((pace.factor, pace.floor), (1, 1));
    assert_eq!(burst(&mut pace, T).0, 35);
}
#[test]
fn a_login_that_started_at_half_the_pace_goes_on_at_the_normal_one() {
    let half = |factor, change, round| {
        stored(&LoginPace {
            factor,
            floor: 2,
            change,
            round,
            ..new()
        })
    };
    let mut pace = half(2, 0, 0);
    assert_eq!((pace.factor, pace.floor), (1, 1));
    assert_eq!(burst(&mut pace, T).0, 35);
    // What Instagram caused stays: a sign until calm work ends it, and the floor after a 429.
    let mut signed = half(4, 1, 0);
    assert_eq!((signed.factor, signed.floor), (4, 1));
    work(&mut signed, T, 20 * HOUR);
    assert_eq!(signed.factor, 1);
    let slowed = half(2, 3, 1);
    assert_eq!((slowed.factor, slowed.floor), (2, 2));
}
#[test]
fn the_floor_after_a_429_falls_with_every_week_of_work() {
    let mut pace = new();
    pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
    let day = 24 * HOUR;
    let start = T + 8 * HOUR;
    for (week, floor) in [(0, 4), (1, 2), (2, 1)] {
        for n in 0..7 {
            work(&mut pace, start + (week * 7 + n) * day, 2 * HOUR);
            assert_eq!(
                (pace.floor, pace.factor),
                (floor, floor),
                "week {week}, day {n}"
            );
        }
    }
}
#[test]
fn days_without_work_do_not_lower_the_floor() {
    let mut pace = at_factor(2);
    act(&mut pace, T);
    for week in 1..=6 {
        act(&mut pace, T + week * 7 * 24 * HOUR);
        assert_eq!(pace.floor, 2, "week {week}");
    }
    act(&mut pace, T + 7 * 7 * 24 * HOUR);
    assert_eq!(pace.floor, 1);
}
#[test]
fn signs_double_the_factor_and_calm_work_halves_it() {
    let mut pace = at_factor(1);
    let mut now = T;
    for factor in [2, 4, 8, 8] {
        let sign = Report {
            sign: Some(pace.change),
            ..Report::default()
        };
        now += 1;
        assert_eq!(ask(&mut pace, now, Wanted::Nothing, sign).factor, factor);
        // The other computer reports the same time. It did not know the change yet.
        assert_eq!(ask(&mut pace, now, Wanted::Nothing, sign).factor, factor);
    }
    for factor in [4, 2, 1] {
        let change = pace.change;
        now = work(&mut pace, now, HOUR - 20);
        while pace.change == change {
            assert!(pace.factor > factor);
            now = work(&mut pace, now, 1);
            assert!(now < T + 24 * HOUR);
        }
        assert_eq!(pace.factor, factor);
    }
    work(&mut pace, now, 5 * HOUR);
    assert_eq!(pace.factor, 1);
}
#[test]
fn time_without_work_does_not_lower_the_factor() {
    let mut pace = LoginPace {
        factor: 8,
        ..at_factor(1)
    };
    for hour in 0..100 {
        act(&mut pace, T + hour * HOUR);
    }
    assert_eq!(pace.factor, 8);
}
#[test]
fn a_clock_that_moves_never_shortens_a_wait_or_keeps_one_for_ever() {
    for jump in [1, 45, HOUR, 400 * 24 * HOUR] {
        let mut pace = at_factor(1);
        let (_, refused) = burst(&mut pace, T);
        let left = refused.wait.unwrap().until.unwrap() - T - 35;
        // The refused question was the last one the server saw.
        let back = T + 35 - jump;
        assert_eq!(
            reason(act(&mut pace, back)),
            Some((Limit, Some(back + left)))
        );
        assert!(!act(&mut pace, back + left - 1).granted);
        assert!(act(&mut pace, back + left).granted);

        let mut pace = new();
        act(&mut pace, T);
        pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
        assert_eq!(
            reason(act(&mut pace, T - jump)),
            Some((SlowDown, Some(T - jump + 8 * HOUR)))
        );

        // Forward and back during work: the factor stays, and one jump is at most one day.
        let mut pace = LoginPace {
            factor: 8,
            ..at_factor(2)
        };
        for now in [T, T + 1, T + 1 + jump, T + 2, T + 3] {
            act(&mut pace, now);
            pace.actions.clear();
        }
        assert!(pace.calm_seconds <= HOUR && pace.calm_days <= 1);
        assert_eq!(pace.floor, 2);
    }
}

#[test]
fn three_automatic_resumes_and_the_fourth_429_stops() {
    let mut pace = new();
    let mut now = T;
    for hours in [8, 16, 24] {
        let before = act(&mut pace, now);
        assert!(before.granted);
        let refused = pace.slow_down(now, (MAC, Uuid::new_v4()), before.round, None, false);
        let until = now + hours * HOUR;
        assert_eq!(reason(refused), Some((SlowDown, Some(until))));
        assert_eq!((refused.round, refused.factor), (before.round + 1, 4));
        for wanted in [Wanted::Action, Wanted::Photos, Wanted::Nothing] {
            let early = ask(&mut pace, until - 1, wanted, Report::default());
            assert!(!early.granted && early.wait.unwrap().reason == SlowDown);
        }
        pace = stored(&pace);
        now = until;
    }
    let before = act(&mut pace, now);
    let stopped = pace.slow_down(now, (MAC, Uuid::new_v4()), before.round, None, false);
    assert_eq!(reason(stopped), Some((Stopped, None)));
    // No time ends it, only the owner, and only for the 429 the owner has seen.
    now += 90 * 24 * HOUR;
    assert_eq!(reason(act(&mut pace, now)), Some((Stopped, None)));
    pace.go_on(now, (PC, Uuid::new_v4()), before.round);
    assert_eq!(reason(act(&mut pace, now)), Some((Stopped, None)));
    let free = pace.go_on(now, (PC, Uuid::new_v4()), stopped.round);
    assert_eq!((free.wait, free.factor), (None, 4));
    let round = act(&mut pace, now).round;
    let again = pace.slow_down(now, (MAC, Uuid::new_v4()), round, None, false);
    assert_eq!(reason(again), Some((SlowDown, Some(now + 8 * HOUR))));
}
#[test]
fn real_progress_after_a_resume_starts_the_count_again() {
    let progress = |round| Report {
        progress: Some(round),
        ..Report::default()
    };
    let mut pace = new();
    let slow = |pace: &mut LoginPace, now, progress| {
        let round = act(pace, now).round;
        let wait = pace.slow_down(now, (MAC, Uuid::new_v4()), round, None, progress);
        wait.wait.unwrap().until.unwrap() - now
    };
    assert_eq!(slow(&mut pace, T, false), 8 * HOUR);
    // Uploads that ended during the wait are no progress after it.
    ask(&mut pace, T + 1, Wanted::Nothing, progress(1));
    let now = T + 8 * HOUR;
    ask(&mut pace, now, Wanted::Action, progress(1));
    assert_eq!(slow(&mut pace, now, false), 16 * HOUR);
    let now = now + 16 * HOUR;
    act(&mut pace, now);
    // Progress before the last 429 says nothing about this resume.
    ask(&mut pace, now + 1, Wanted::Action, progress(1));
    assert_eq!(pace.resumes, 2);
    ask(&mut pace, now + 2, Wanted::Action, progress(2));
    assert_eq!(slow(&mut pace, now + 3, false), 8 * HOUR);
    // Or told together with the next 429.
    let now = now + 9 * HOUR;
    assert_eq!(slow(&mut pace, now, true), 8 * HOUR);
}
#[test]
fn one_429_counts_once_for_all_computers() {
    let mut pace = new();
    let round = act(&mut pace, T).round;
    let first = pace.slow_down(T, (MAC, Uuid::new_v4()), round, None, false);
    for (computer, now) in [
        (MAC, T),
        (PC, T + 5),
        (PC, T + 7 * HOUR),
        (PC, T + 9 * HOUR),
    ] {
        let again = pace.slow_down(now, (computer, Uuid::new_v4()), round, None, false);
        assert_eq!(again.round, first.round);
        assert_eq!(pace.resumes, 1);
    }
    assert!(act(&mut pace, T + 9 * HOUR).granted);
}
#[test]
fn retry_after_only_makes_a_wait_longer() {
    for (asked, waited) in [
        (0, 8 * HOUR),
        (HOUR, 8 * HOUR),
        (30 * HOUR, 30 * HOUR),
        (i64::MAX, LONGEST_RETRY_AFTER),
        (-5, 8 * HOUR),
    ] {
        let mut pace = new();
        let answer = pace.slow_down(T, (MAC, Uuid::new_v4()), 0, Some(asked), false);
        assert_eq!(reason(answer), Some((SlowDown, Some(T + waited))));
        // The same 429, told by another computer with a later time.
        let later = pace.slow_down(T, (PC, Uuid::new_v4()), 0, Some(40 * HOUR), false);
        let until = T + waited.max(40 * HOUR);
        assert_eq!(reason(later), Some((SlowDown, Some(until))));
    }
    // After the fourth one the owner can go on, but not before Instagram's time.
    let mut pace = LoginPace {
        resumes: 3,
        ..new()
    };
    pace.slow_down(T, (MAC, Uuid::new_v4()), 0, Some(HOUR), false);
    let free = pace.go_on(T + 1, (MAC, Uuid::new_v4()), 1);
    assert_eq!(reason(free), Some((SlowDown, Some(T + HOUR))));
}
#[test]
fn a_429_keeps_a_higher_factor_and_raises_the_floor() {
    for (factor, after) in [(1, 4), (2, 4), (8, 8)] {
        let mut pace = at_factor(factor);
        pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
        assert_eq!((pace.factor, pace.floor), (after, 4));
        work(&mut pace, T + 8 * HOUR, 20 * HOUR);
        assert_eq!(pace.factor, 4);
    }
}
#[test]
fn the_screen_hears_which_computers_wait() {
    let mut pace = at_factor(8);
    let (_, refused) = burst(&mut pace, T);
    let until = refused.wait.unwrap().until.unwrap();
    pace.ask(
        T + 5,
        (PC, Uuid::new_v4()),
        Wanted::Photos,
        false,
        Report::default(),
    );
    let waiting: Vec<_> = pace.waiting(T + 9).collect();
    assert_eq!(waiting, [(MAC, refused.wait.unwrap())]);
    assert_eq!(pace.waiting(until).count(), 0);
}
#[test]
fn a_list_rests_five_minutes_after_a_thousand_posts() {
    let read = |pace: &mut LoginPace, now| ask(pace, now, Wanted::List, Report::default());
    // Reads until the first refusal: how many, when the last one was, and how long it rests.
    let row = |pace: &mut LoginPace, mut now| {
        let mut done = 0;
        loop {
            match read(pace, now).wait {
                None => (done, now) = (done + 1, now + 5),
                Some(wait) => return (done, wait.until.unwrap(), wait.until.unwrap() - now + 5),
            }
        }
    };
    for (speed, factor, most, minutes) in [
        (Speed::Fast, 1, 84, 5),
        (Speed::Normal, 1, 70, 5),
        (Speed::Slow, 1, 42, 10),
        // A sign or a 429 makes the rows shorter and the rests longer at every speed.
        (Speed::Fast, 2, 42, 10),
        (Speed::Fast, 4, 21, 20),
        (Speed::Slow, 8, 5, 40),
    ] {
        let mut pace = at_factor(factor).with(speed, Hours::off(), Counted::new());
        let mut now = T;
        for _ in 0..2 {
            let (done, until, rest) = row(&mut pace, now);
            assert_eq!(done, most, "{speed:?} {factor}");
            let rest = rest - minutes * MINUTE;
            assert!((0..=GROUP).contains(&rest), "{speed:?} {factor}: {rest}");
            assert!(!read(&mut pace, until - 1).granted);
            now = until;
        }
    }
    // A shorter rest does not begin a new row, and a longer one does.
    for (pause, left) in [(4 * MINUTE, 24), (6 * MINUTE, 84)] {
        let mut pace = new();
        for n in 0..60 {
            assert!(read(&mut pace, T + n).granted);
        }
        assert_eq!(row(&mut pace, T + 60 + pause).0, left);
    }
    // Also after the clock was set back, when the groups start at odd times.
    let mut pace = new();
    let (_, until, _) = row(&mut pace, T);
    let now = until - 4 * MINUTE - 3;
    assert!(!read(&mut pace, now).granted);
    let until = read(&mut pace, now).wait.unwrap().until.unwrap();
    assert_eq!(row(&mut pace, until).0, 84);
    // The day has its own end: 500 lists, whatever they rest.
    let mut pace = new();
    let (mut now, mut lists) = (T, 0);
    while now < T + 20 * HOUR {
        now = match read(&mut pace, now).wait {
            None => {
                lists += 1;
                now + 5
            }
            Some(wait) => wait.until.unwrap(),
        };
    }
    assert_eq!(lists, LISTS_A_DAY);
    assert!(now >= T + 24 * HOUR);
}
#[test]
fn a_stored_pace_continues_and_another_version_is_refused() {
    let mut pace = new();
    work(&mut pace, T, 3 * HOUR);
    assert_eq!(stored(&pace), pace);
    for broken in [
        LoginPace {
            version: 2,
            ..pace.clone()
        },
        LoginPace {
            factor: 0,
            ..pace.clone()
        },
        LoginPace {
            floor: 9,
            ..pace.clone()
        },
    ] {
        assert!(broken.checked().is_err());
    }
    let mut value = serde_json::to_value(&pace).unwrap();
    value["unknown"] = 1.into();
    assert!(serde_json::from_value::<LoginPace>(value).is_err());
}

/// One action and then seconds of photos, for each element. Lost answers are asked again,
/// and an action starts any time its permit allows. Returns the time it took.
/// `rough`: pages are slow at times, and the server's clock is set back at times.
fn simulate(jobs: &[Vec<i64>], mut pace: LoginPace, seed: u64, rough: bool) -> i64 {
    struct Computer {
        id: Uuid,
        now: i64,
        next: usize,
        /// Photos of the open page.
        left: i64,
        rest_at: i64,
    }
    let mut rng = Rng(seed);
    let mut computers: Vec<_> = (0..jobs.len())
        .map(|n| Computer {
            id: Uuid::from_u128(n as u128),
            now: T,
            next: 0,
            left: 0,
            rest_at: 0,
        })
        .collect();
    // Start of every action with the factor that allowed it.
    let mut actions: Vec<(i64, i64)> = vec![];
    let mut busy: Vec<(i64, i64)> = vec![];
    // How far the server's clock is behind the time of this test.
    let mut behind = 0;
    while let Some((n, computer)) = computers
        .iter_mut()
        .enumerate()
        .filter(|(n, computer)| computer.left > 0 || computer.next < jobs[*n].len())
        .min_by_key(|(_, computer)| computer.now)
    {
        let now = computer.now;
        if computer.left > 0 && now < computer.rest_at {
            let part = computer.left.min(computer.rest_at - now);
            busy.push((now, now + part));
            computer.left -= part;
            computer.now += part;
            continue;
        }
        let photos = computer.left > 0;
        let wanted = if photos {
            Wanted::Photos
        } else {
            Wanted::Action
        };
        let question = (computer.id, Uuid::new_v4());
        if rough && rng.below(150) == 0 {
            behind += rng.below(3 * HOUR);
        }
        let report = Report {
            sign: (rough && rng.below(100) == 0).then_some(pace.change),
            ..Report::default()
        };
        let answer = pace.ask(now - behind, question, wanted, false, report);
        let factor = answer.factor;
        if let Some(wait) = answer.wait {
            computer.now = wait.until.unwrap() + behind;
            assert!(computer.now > now);
            continue;
        }
        if rng.below(50) == 0 {
            computer.now += 1 + rng.below(20);
            continue;
        }
        computer.rest_at = answer.rest_at.unwrap() + behind;
        if photos {
            continue;
        }
        let start = now + rng.below(PERMIT_SECONDS.min(computer.rest_at - now) + 1);
        actions.push((start, factor));
        computer.left = jobs[n][computer.next] * answer.factor;
        computer.next += 1;
        computer.now = start + 2 + rng.below(9) * answer.factor;
    }
    actions.sort_unstable();
    for (span, limit) in Speed::Fast.stage().posts {
        let mut low = 0;
        for high in 0..actions.len() {
            while actions[high].0 - actions[low].0 >= span {
                low += 1;
            }
            // The factor can only have fallen meanwhile, so the lowest one allowed most.
            let factor = actions[low..=high].iter().map(|(_, f)| *f).min().unwrap();
            let most = limit / factor;
            assert!(
                (high - low + 1) as i64 <= most,
                "{span}: {}",
                high - low + 1
            );
        }
    }
    // No fifty minutes of work without ten minutes in which nothing happened.
    busy.extend(actions.iter().map(|(at, _)| (*at, *at)));
    busy.sort_unstable();
    let (mut started, mut end) = busy[0];
    for (from, to) in busy {
        if from - end >= REST {
            started = from;
        }
        end = end.max(to);
        // With a clock set back, work may last longer by the time since the last question.
        assert!(rough || end - started <= WORK, "{}", end - started);
    }
    end - T
}
#[test]
fn no_limit_is_passed_in_any_window() {
    let mut rng = Rng(99);
    let mut post = || 5 + rng.below(90);
    let mut daily = vec![];
    for _ in 0..100 {
        daily.extend([0, 0, post(), post()]);
    }
    let first_pass: Vec<_> = vec![0; 90]
        .into_iter()
        .chain((0..1_000).map(|_| post()))
        .collect();
    let scrolls = vec![0; 2_500];
    for (name, work) in [
        ("daily", daily),
        ("first pass", first_pass),
        ("scrolls", scrolls),
    ] {
        for computers in [1, 3] {
            let jobs: Vec<Vec<_>> = (0..computers)
                .map(|n| work.iter().skip(n).step_by(computers).copied().collect())
                .collect();
            for factor in [1, 2, 4, 8] {
                let seconds = simulate(&jobs, at_factor(factor), 7 + factor as u64, false);
                println!(
                    "{name}, {computers} computers, factor {factor}: {} h",
                    seconds / HOUR
                );
            }
        }
    }
    for seed in 1..300 {
        let jobs = vec![vec![0; 100]; 1 + seed % 3];
        simulate(
            &jobs,
            at_factor([1, 2, 4, 8][seed / 3 % 4]),
            seed as u64 * 7_919,
            false,
        );
    }
}

#[test]
fn a_slow_or_failing_instagram_is_a_sign() {
    let mut loads = PageLoads::default();
    // Only the four seconds count at first, and only for ten loads.
    let ten = |loads: &mut PageLoads, change, time| {
        let mut signs = (0..10).map(|_| loads.answered(T + 60, change, Some(time)));
        (
            signs.by_ref().take(9).any(|sign| sign),
            signs.next().unwrap(),
        )
    };
    assert_eq!(ten(&mut loads, 0, 4_000), (false, false));
    assert_eq!(ten(&mut loads, 1, 4_001), (false, true));
    // After a change the ten start again.
    assert_eq!(ten(&mut loads, 2, 4_001), (false, true));

    // A computer that is always slow is used to it.
    let mut loads = PageLoads::default();
    for n in 0..60 {
        loads.answered(T + n, 0, Some(3_000));
    }
    assert_eq!(ten(&mut loads, 1, 6_000), (false, false));
    assert_eq!(ten(&mut loads, 2, 6_001), (false, true));
    // A week later only new loads count, so again only the four seconds.
    for n in 0..9 {
        assert!(!loads.answered(T + 8 * 24 * HOUR + n, 3, Some(4_001)));
    }
    assert!(loads.answered(T + 8 * 24 * HOUR + 9, 3, Some(4_001)));

    let mut loads = PageLoads::default();
    let answers = [None, Some(100), None, Some(100), None];
    let signs = answers.map(|time| loads.answered(T, 0, time));
    assert_eq!(signs, [false, false, false, false, true]);
    // The first error has left the last ten.
    let mut loads = PageLoads::default();
    let mut answer = |time| loads.answered(T, 0, time);
    assert!(!answer(None) && !answer(None));
    assert!((0..9).all(|_| !answer(Some(100))));
    assert!(!answer(None) && !answer(None));
}
#[test]
fn page_loads_survive_a_restart_and_a_clock_set_back() {
    let mut loads = PageLoads::default();
    for n in 0..60 {
        loads.answered(T + n, 0, Some(3_000));
    }
    let text = serde_json::to_string(&loads).unwrap();
    let mut loads: PageLoads = serde_json::from_str(&text).unwrap();
    assert_eq!(loads.usual.len(), 60);
    loads.answered(T - HOUR, 0, Some(3_000));
    assert_eq!(loads.usual.len(), 1);
}

#[test]
fn a_new_run_checks_for_new_posts_first_and_the_longest_unchecked_first() {
    let profile = |id, needs_complete_pass, last_checked_at| RunProfile {
        id,
        priority: ProfilePriority::Normal,
        needs_complete_pass,
        last_checked_at,
    };
    let order = run_order(vec![
        profile(1, true, None),
        profile(2, false, Some(30)),
        profile(3, true, Some(5)),
        profile(4, false, Some(10)),
        profile(5, false, None),
        profile(6, false, Some(10)),
        profile(7, true, None),
    ]);
    assert_eq!(order, [5, 4, 6, 2, 1, 7, 3]);
    // The owner's priority comes before both, and within it the same order holds.
    let chosen = |id, priority, complete| RunProfile {
        priority,
        ..profile(id, complete, Some(10))
    };
    let order = run_order(vec![
        chosen(1, ProfilePriority::Normal, false),
        chosen(2, ProfilePriority::High, true),
        chosen(3, ProfilePriority::Highest, true),
        chosen(4, ProfilePriority::High, false),
    ]);
    assert_eq!(order, [3, 4, 2, 1]);
    for priority in [
        ProfilePriority::Normal,
        ProfilePriority::High,
        ProfilePriority::Highest,
    ] {
        assert_eq!(ProfilePriority::from_weight(priority.weight()), priority);
    }
    assert_eq!(ProfilePriority::from_weight(1000), ProfilePriority::Highest);
    assert!(run_order(Vec::<RunProfile<i64>>::new()).is_empty());
}

#[test]
fn no_limit_is_passed_with_signs_and_a_clock_that_is_set_back() {
    for seed in 1..200 {
        let mut rng = Rng(seed);
        let jobs: Vec<Vec<i64>> = (0..1 + rng.below(3))
            .map(|_| (0..rng.below(1_200)).map(|_| rng.below(20)).collect())
            .collect();
        if jobs.iter().any(|jobs| !jobs.is_empty()) {
            simulate(&jobs, at_factor(1), seed, true);
        }
    }
}
#[test]
fn a_429_during_a_wait_makes_it_longer_and_uses_up_no_resume() {
    let mut pace = new();
    act(&mut pace, T);
    pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
    // The owner browses by hand shortly before the wait ends.
    let now = T + 8 * HOUR - 1;
    for computer in [MAC, PC] {
        let answer = pace.slow_down(now, (computer, Uuid::new_v4()), 1, None, false);
        assert_eq!(reason(answer), Some((SlowDown, Some(now + 8 * HOUR))));
        assert_eq!((answer.round, pace.resumes), (2, 1));
    }
    // A longer wait stays as it is.
    let mut pace = LoginPace {
        wait_until: Some(T + 24 * HOUR),
        ..new()
    };
    let answer = pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
    assert_eq!(reason(answer), Some((SlowDown, Some(T + 24 * HOUR))));
}
#[test]
fn a_late_message_keeps_the_time_that_instagram_named() {
    let mut pace = new();
    act(&mut pace, T);
    pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
    let now = T + 9 * HOUR;
    let answer = pace.slow_down(now, (PC, Uuid::new_v4()), 0, Some(12 * HOUR), false);
    assert_eq!(reason(answer), Some((SlowDown, Some(now + 12 * HOUR))));
    assert_eq!((pace.round, pace.resumes), (1, 1));
}
#[test]
fn numbers_from_before_a_lost_record_still_count() {
    let mut pace = new();
    let sign = Report {
        sign: Some(9),
        ..Report::default()
    };
    ask(&mut pace, T, Wanted::Action, sign);
    assert_eq!(pace.factor, 2);
    let answer = pace.slow_down(T, (MAC, Uuid::new_v4()), 5, None, false);
    assert_eq!(reason(answer), Some((SlowDown, Some(T + 8 * HOUR))));
}
#[test]
fn a_page_finished_after_the_wait_is_progress() {
    let mut pace = new();
    act(&mut pace, T);
    pace.slow_down(T, (MAC, Uuid::new_v4()), 0, None, false);
    let now = T + 8 * HOUR;
    assert!(ask(&mut pace, now, Wanted::Photos, Report::default()).granted);
    let progress = Report {
        progress: Some(1),
        ..Report::default()
    };
    ask(&mut pace, now + 60, Wanted::Action, progress);
    assert_eq!(pace.resumes, 0);
}
#[test]
fn a_real_429_during_the_wait_of_a_late_message_counts() {
    let mut pace = LoginPace {
        round: 4,
        resumes: 3,
        ..new()
    };
    assert!(act(&mut pace, T).granted);
    pace.slow_down(T + 1, (PC, Uuid::new_v4()), 3, Some(60), false);
    let answer = pace.slow_down(T + 2, (MAC, Uuid::new_v4()), 4, None, false);
    assert_eq!(answer.wait.unwrap().reason, Stopped);
    assert_eq!((pace.factor, pace.floor), (4, 4));
    // The longer wait of the two stays.
    let mut pace = new();
    act(&mut pace, T);
    let mut late = LoginPace { round: 1, ..pace };
    late.slow_down(T, (PC, Uuid::new_v4()), 0, Some(12 * HOUR), false);
    let answer = late.slow_down(T, (MAC, Uuid::new_v4()), 1, None, false);
    assert_eq!(reason(answer), Some((SlowDown, Some(T + 12 * HOUR))));
    assert_eq!(late.resumes, 1);
}
#[test]
fn computers_with_the_same_old_numbers_count_once_after_a_lost_record() {
    let mut pace = new();
    for computer in [MAC, PC] {
        let sign = Report {
            sign: Some(9),
            ..Report::default()
        };
        let question = (computer, Uuid::new_v4());
        pace.ask(T, question, Wanted::Action, false, sign);
    }
    assert_eq!(pace.factor, 2);
    pace.slow_down(T, (MAC, Uuid::new_v4()), 5, None, false);
    let answer = pace.slow_down(T + 9 * HOUR, (PC, Uuid::new_v4()), 5, None, false);
    assert_eq!((answer.wait, answer.round, pace.resumes), (None, 6, 1));
}

#[test]
fn a_stop_the_owner_ended_is_no_longer_shown_for_the_other_computers() {
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    let mut pace = LoginPace::new(T);
    pace.stopped = true;
    pace.ask(
        T,
        (first, Uuid::new_v4()),
        Wanted::Action,
        false,
        Report::default(),
    );
    assert_eq!(
        pace.waiting(T).next().map(|(_, w)| w.reason),
        Some(WaitReason::Stopped)
    );
    let round = pace.round;
    pace.go_on(T + 1, (second, Uuid::new_v4()), round);
    assert_eq!(pace.waiting(T + 1).count(), 0);
}

/// 2026-12-28, an hour in Korea.
const fn korea(hour: i64) -> i64 {
    1_798_383_600 + hour * HOUR
}
fn with_hours(hours: Hours) -> LoginPace {
    LoginPace::new(korea(0)).with(Speed::Fast, hours, Counted::new())
}
#[test]
fn nothing_begins_outside_of_the_owners_hours() {
    let mut pace = with_hours(Hours::default());
    for wanted in [Wanted::Action, Wanted::List, Wanted::Nothing] {
        let closed = ask(&mut pace, korea(9), wanted, Report::default());
        assert_eq!(reason(closed), Some((Limit, Some(korea(10)))));
    }
    // The open post is finished also after the hour.
    let at = |pace: &mut LoginPace, now, wanted| ask(pace, now, wanted, Report::default());
    assert!(at(&mut pace, korea(13) - 1, Wanted::Action).granted);
    assert!(at(&mut pace, korea(13) + 60, Wanted::Photos).granted);
    // A rest within it ends as always, not at the next hours.
    let rest = at(&mut pace, korea(13) - 1 + WORK, Wanted::Photos);
    assert_eq!(
        reason(rest),
        Some((Rest, Some(korea(13) - 1 + WORK + REST)))
    );
    let closed = at(&mut pace, korea(13) + WORK, Wanted::List);
    assert_eq!(reason(closed), Some((Limit, Some(korea(17)))));
    // The owner set the hours aside.
    let free = Hours {
        free_until: Some(korea(13)),
        ..Hours::default()
    };
    let mut pace = with_hours(free);
    assert!(act(&mut pace, korea(3)).granted);
    assert_eq!(
        reason(act(&mut pace, korea(13))),
        Some((Limit, Some(korea(17))))
    );
}
#[test]
fn the_day_is_set_aside_until_a_time_and_then_counts_what_was_opened() {
    let free = Hours {
        free_until: Some(korea(13)),
        day_free_until: Some(korea(13)),
        ..Hours::default()
    };
    let mut pace = with_hours(free.clone());
    let mut opened = Vec::new();
    let mut now = korea(3);
    while now < korea(13) {
        let answer = act(&mut pace, now);
        if answer.granted {
            opened.push(now);
        }
        now = answer.wait.map_or(now + 5, |wait| wait.until.unwrap());
    }
    assert!(opened.len() > 1_000);
    for at in &opened {
        let hour = opened.iter().filter(|t| (0..HOUR).contains(&(*t - at)));
        assert!(hour.count() <= 150);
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
    ask(&mut pace, korea(1), Wanted::Nothing, hand);
    assert!(act(&mut pace, korea(3)).granted);
    let sign = Report {
        sign: Some(pace.change),
        ..Report::default()
    };
    assert!(!ask(&mut pace, korea(3) + 60, Wanted::Action, sign).granted);
}
#[test]
fn a_wait_after_a_429_ends_in_the_owners_hours() {
    let mut pace = with_hours(Hours::default());
    assert!(act(&mut pace, korea(11)).granted);
    let told = pace.slow_down(korea(11), (MAC, Uuid::new_v4()), 0, None, false);
    // Eight hours are over within the evening.
    assert_eq!(reason(told), Some((SlowDown, Some(korea(19)))));
    let mut pace = with_hours(Hours::default());
    assert!(act(&mut pace, korea(20)).granted);
    let told = pace.slow_down(korea(20), (MAC, Uuid::new_v4()), 0, None, false);
    assert_eq!(reason(told), Some((SlowDown, Some(korea(34)))));
}
#[test]
fn chosen_profiles_leave_a_fifth_of_every_window_to_the_others() {
    let mut pace = with_hours(Hours::default());
    let mut opened = Vec::new();
    let mut now = korea(10);
    // 400 of 1,000 posts are for the morning, and all of them until the evening ends.
    for (end, most) in [(13, 320), (22, 800)] {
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
