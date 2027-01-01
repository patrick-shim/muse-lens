//! Fifty posts of one computer, and then its long rest.
use super::*;

fn resting(speed: Speed) -> LoginPace {
    new()
        .with(speed, Hours::off(), Counted::new())
        .with_slices(Slices::new())
}
fn of(pace: &mut LoginPace, computer: Uuid, now: i64, wanted: Wanted) -> Allowance {
    let question = (computer, Uuid::new_v4());
    pace.ask(now, question, wanted, false, Report::default())
}
/// Posts until the rest begins, and when that is.
fn slice(pace: &mut LoginPace, computer: Uuid, start: i64) -> (i64, i64) {
    let (mut now, mut posts) = (start, 0);
    loop {
        match of(pace, computer, now, Wanted::Action).wait {
            None => (now, posts) = (now + 20, posts + 1),
            Some(wait) if wait.until.unwrap() - now > KEEP_JOB_WAIT => return (posts, now),
            Some(wait) => now = wait.until.unwrap(),
        }
    }
}
/// As the server keeps it between two questions.
fn kept(pace: &LoginPace) -> LoginPace {
    let slices = serde_json::to_string(&pace.slices()).unwrap();
    LoginPace {
        lists: pace.lists.clone(),
        ..stored(pace).with_slices(serde_json::from_str(&slices).unwrap())
    }
}

#[test]
fn after_fifty_posts_a_computer_rests_for_one_to_two_hours() {
    for speed in Speed::ALL {
        let mut pace = resting(speed);
        let mut now = T;
        let mut lengths = vec![];
        for _ in 0..4 {
            let (posts, at) = slice(&mut pace, MAC, now);
            assert_eq!(posts, 50);
            let answer = of(&mut pace, MAC, at, Wanted::Nothing);
            let (why, until) = reason(answer).unwrap();
            assert_eq!(why, Rest);
            lengths.push(until.unwrap() - at);
            now = until.unwrap();
        }
        // The last post was allowed up to 20 seconds before.
        assert!(
            lengths
                .iter()
                .all(|l| (64 * MINUTE..=120 * MINUTE).contains(l))
        );
        lengths.sort_unstable();
        lengths.dedup();
        assert!(lengths.len() > 1);
    }
}
#[test]
fn in_the_long_rest_nothing_begins_and_the_last_post_is_finished() {
    let mut pace = resting(Speed::Normal);
    let (_, at) = slice(&mut pace, MAC, T);
    let until = pace.rests_until(at);
    for now in [at, at + HOUR, until.unwrap() - 1] {
        for wanted in [Wanted::Action, Wanted::List, Wanted::Nothing] {
            let answer = of(&mut pace, MAC, now, wanted);
            assert_eq!(reason(answer), Some((Rest, until)), "{wanted:?}");
        }
        // No list is promised before its end, also when little of it is left.
        let ahead = pace.tell_ahead(now, MAC, false, Some(3));
        assert_eq!(Some(now + ahead[0].in_seconds), until);
    }
    assert!(of(&mut pace.clone(), MAC, at, Wanted::Photos).granted);
    // The screens name the same time.
    assert_eq!(
        pace.as_told_to(MAC).posts_from(at),
        Some((until.unwrap(), None))
    );
    let until = until.unwrap();
    assert!(of(&mut pace, MAC, until, Wanted::Action).granted);
    // And from then on it is fifty again.
    assert_eq!(slice(&mut pace, MAC, until + 20).0, 49);
}
#[test]
fn each_computer_rests_for_itself() {
    let mut pace = resting(Speed::Fast);
    let (_, at) = slice(&mut pace, MAC, T);
    assert_eq!(pace.as_told_to(PC).rests_until(at), None);
    assert!(of(&mut pace, PC, at, Wanted::List).granted);
    assert_eq!(slice(&mut pace, PC, at).0, 50);
}
#[test]
fn a_new_start_changes_nothing_of_it() {
    let mut pace = resting(Speed::Normal);
    for n in 0..30 {
        let at = T + n * 2 * MINUTE;
        if !of(&mut pace, MAC, at, Wanted::Action).granted {
            pace.work_started_at = None;
            assert!(of(&mut pace, MAC, at, Wanted::Action).granted);
        }
    }
    pace.work_started_at = None;
    let mut pace = kept(&pace);
    let (posts, at) = slice(&mut pace, MAC, T + HOUR);
    assert_eq!(posts, 20);
    assert_eq!(
        kept(&pace).as_told_to(MAC).rests_until(at),
        pace.rests_until(at)
    );
}
#[test]
fn an_hour_without_a_post_was_a_rest_for_whatever_reason() {
    for (gap, left) in [(HOUR - 1, 40), (HOUR, 50)] {
        let mut pace = resting(Speed::Fast);
        for n in 0..10 {
            assert!(of(&mut pace, MAC, T + n * MINUTE, Wanted::Action).granted);
        }
        let now = T + 9 * MINUTE + gap;
        // A list is no post, and a question counts for nothing.
        of(&mut pace, MAC, now - 1, Wanted::List);
        of(&mut pace, MAC, now - 1, Wanted::Nothing);
        pace.work_started_at = None;
        assert_eq!(slice(&mut pace, MAC, now).0, left);
    }
}
#[test]
fn a_rest_into_the_night_is_told_as_the_night() {
    let hours = Hours::off().of(MAC);
    let mut pace = resting(Speed::Normal).with(Speed::Normal, hours.clone(), Counted::new());
    pace.seen_at = korea(0);
    let (_, at) = slice(&mut pace, MAC, korea(20));
    assert!((korea(20)..korea(22)).contains(&at));
    let until = pace.rests_until(at).unwrap();
    let answer = of(&mut pace, MAC, at, Wanted::Action);
    if until >= korea(22) {
        assert_eq!(reason(answer), Some((Limit, Some(hours.opens(until)))));
        assert_eq!(pace.told(answer.wait.unwrap(), at).1, Some(Limited::Hours));
    } else {
        assert_eq!(reason(answer), Some((Rest, Some(until))));
    }
    // The next morning it begins with fifty.
    assert_eq!(slice(&mut pace, MAC, korea(36)).0, 50);
}
#[test]
fn a_clock_that_was_set_back_moves_the_rest_with_it() {
    let mut pace = resting(Speed::Normal);
    let (_, at) = slice(&mut pace, MAC, T);
    let until = pace.rests_until(at).unwrap();
    let answer = of(&mut pace, MAC, at - HOUR, Wanted::Action);
    assert_eq!(reason(answer), Some((Rest, Some(until - HOUR))));
}
#[test]
fn developer_mode_sets_the_long_rest_aside_and_a_refusal_does_not_shorten_it() {
    let mut pace = resting(Speed::Fast);
    let (_, at) = slice(&mut pace, MAC, T);
    let mut free = pace.clone();
    free.develop(at).unwrap();
    assert!(of(&mut free, MAC, at, Wanted::List).granted);
    assert_eq!(free.lists_ahead(at, false, MAC)[0].0, at);
    let refused = pace.slow_down(at, (MAC, Uuid::new_v4()), 0, None, false);
    assert!(reason(refused).unwrap().1 >= pace.rests_until(at));
}
#[test]
fn a_hundred_posts_take_about_as_long_as_is_told() {
    for speed in Speed::ALL {
        let mut minutes = vec![];
        for day in 0..20 {
            let (mut pace, start) = (resting(speed), T + day * DAY);
            pace.seen_at = start;
            let (_, at) = slice(&mut pace, MAC, start);
            let until = pace.rests_until(at).unwrap();
            let (_, end) = slice(&mut pace, MAC, until);
            minutes.push((end - start) / 60);
        }
        let mean = minutes.iter().sum::<i64>() / 20;
        let told = i64::from(speed.stage().minutes_for_100_posts);
        assert!((told - 10..=told + 10).contains(&mean), "{speed:?}: {mean}");
    }
}
#[test]
fn the_beginning_of_the_last_long_rest_is_known_after_the_next_post() {
    let mut pace = resting(Speed::Fast);
    let (_, at) = slice(&mut pace, MAC, T);
    let began = pace.slices()[&MAC].rest_began().unwrap();
    assert!((at - 20..=at).contains(&began));
    let until = pace.rests_until(at).unwrap();
    // Its app was killed and opens a post before it asks for its next profile.
    assert!(of(&mut pace, MAC, until, Wanted::Action).granted);
    assert_eq!(kept(&pace).slices()[&MAC].rest_began(), Some(began));
    // Two days later it is still known, and after three it is forgotten.
    of(&mut pace, MAC, until + 2 * 24 * HOUR, Wanted::Nothing);
    assert_eq!(pace.slices()[&MAC].rest_began(), Some(began));
    of(&mut pace, MAC, until + 4 * 24 * HOUR, Wanted::Nothing);
    assert!(!pace.slices().contains_key(&MAC));
}
