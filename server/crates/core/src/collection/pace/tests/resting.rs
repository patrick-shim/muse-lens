//! The rest after work, which only a slowed login has.
use super::*;

#[test]
fn a_slowed_login_rests_ten_minutes_after_fifty_on_all_computers_together() {
    let mut pace = at_factor(2);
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
    let mut pace = at_factor(2);
    ask(&mut pace, T, Wanted::Photos, Report::default());
    assert_eq!(reason(act(&mut pace, T + WORK)).unwrap().0, Rest);
}
#[test]
fn a_login_that_was_not_slowed_down_has_no_rest_but_every_limit() {
    let mut pace = at_factor(1);
    for minute in 0..120 {
        let now = T + minute * MINUTE;
        let photos = ask(&mut pace, now, Wanted::Photos, Report::default());
        // The apps get a time as always, and it is never over.
        assert_eq!(photos.rest_at, Some(now + WORK));
        assert!(act(&mut pace, now).granted);
    }
    let now = T + 120 * MINUTE;
    burst(&mut pace, now);
    assert_eq!(act(&mut pace, now).wait.unwrap().reason, Limit);
    // A 429 brings the rest back, after its own wait.
    let refused = pace.slow_down(now, (MAC, Uuid::new_v4()), 0, None, true);
    assert_eq!(reason(refused).unwrap().0, SlowDown);
    let later = now + 8 * HOUR;
    assert_eq!(act(&mut pace, later).rest_at, Some(later + WORK));
    assert_eq!(
        reason(act(&mut pace, later + WORK)),
        Some((Rest, Some(later + WORK + REST)))
    );
}
