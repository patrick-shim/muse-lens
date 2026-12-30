//! Every case that the owner agreed to and that the server decides alone. What is taken from a
//! run of all, and what counts for the day, is with the jobs and with the pace.
use super::*;
use crate::contracts::chosen::ChosenBefore;
use Every::{Month, TwoWeeks, Week};

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;

/// A time in Korea.
fn at(text: &str) -> i64 {
    DateTime::parse_from_rfc3339(&format!("{text}:00+09:00"))
        .unwrap()
        .timestamp()
}
const A: i64 = 1;
const B: i64 = 2;
const C: i64 = 3;

fn facts(known: &[(i64, Option<i64>)]) -> Facts {
    let one = |done: Option<i64>| Known {
        on: true,
        done,
        worked: done,
    };
    known.iter().map(|(id, done)| (*id, one(*done))).collect()
}
fn nothing_done() -> Facts {
    facts(&[(A, None), (B, None), (C, None)])
}
fn change(profiles: &[i64], take: &[i64]) -> ChosenChange {
    ChosenChange {
        profiles: profiles.to_vec(),
        every: TwoWeeks,
        set: None,
        take: take.to_vec(),
        computer: None,
        was: None,
    }
}
fn in_set(set: u8, profiles: &[i64], take: &[i64]) -> ChosenChange {
    ChosenChange {
        set: Some(set),
        ..change(profiles, take)
    }
}
/// How the turn stands on a computer with this set only.
fn turn(plan: &Plan, facts: &Facts, now: i64, there: i64) -> Turn {
    let of = Uuid::from_u128(1);
    let plans = Plans(BTreeMap::from([(of, vec![plan.clone()])]));
    plan.turn(facts, now, there, plans.worked(of, facts))
}
fn choose(
    plans: &mut Plans,
    computer: Uuid,
    change: &ChosenChange,
    removed: &BTreeSet<Uuid>,
    now: i64,
) -> Result<Vec<Held>> {
    let picked = &Picks::default();
    plans.choose(
        computer,
        change,
        &Others {
            picked,
            removed,
            now,
        },
    )
}
fn held(profile: i64, computer: Uuid, set: Option<u8>) -> Held {
    Held {
        profile,
        computer,
        set,
    }
}

#[test]
fn the_next_turn_is_counted_from_the_day_on_which_the_last_one_ended() {
    for (every, done, next) in [
        (Week, "2026-12-29T21:30", "2027-01-05T00:00"),
        (TwoWeeks, "2026-12-29T00:00", "2027-01-12T00:00"),
        (Month, "2026-12-29T10:00", "2027-01-29T00:00"),
        // There is no such day in the next month.
        (Month, "2027-01-31T10:00", "2027-02-28T00:00"),
        (Month, "2028-01-31T10:00", "2028-02-29T00:00"),
    ] {
        assert_eq!(every.after(at(done)), at(next), "{every:?} after {done}");
    }
}

#[test]
fn what_takes_longer_than_two_weeks_goes_on_and_nothing_piles_up() {
    let start = at("2026-12-01T10:00");
    let mut plan = Plan::new(1, vec![A, B, C], TwoWeeks, start);
    let now = start + 20 * DAY;
    let some = facts(&[(A, Some(start + DAY)), (B, Some(now - HOUR)), (C, None)]);
    plan.settle(&some, now);
    assert_eq!(plan.due, start);
    assert_eq!(turn(&plan, &some, now, 0).left, [C]);
    // The day on which the last one was done counts.
    let end = start + 21 * DAY;
    let all = facts(&[(A, Some(start + DAY)), (B, Some(now)), (C, Some(end))]);
    plan.settle(&all, end + DAY);
    assert_eq!((plan.done, plan.due), (Some(end), at("2027-01-05T00:00")));
    assert_eq!(turn(&plan, &all, end + DAY, 0), Turn::default());
}

#[test]
fn a_computer_that_missed_many_turns_has_one() {
    let done = at("2026-10-01T12:00");
    let mut plan = Plan::new(1, vec![A], Week, done - DAY);
    let known = facts(&[(A, Some(done))]);
    let now = done + 60 * DAY;
    plan.settle(&known, now);
    assert_eq!(plan.due, at("2026-10-08T00:00"));
    let known = facts(&[(A, Some(now + HOUR))]);
    plan.settle(&known, now + HOUR);
    assert_eq!(plan.due, Week.after(now + HOUR));
}

#[test]
fn what_nobody_began_for_three_days_is_late() {
    let due = at("2026-12-20T00:00");
    let plan = Plan::new(1, vec![A, B], Week, due);
    let none = nothing_done();
    assert!(!turn(&plan, &none, due + 3 * DAY - 1, 0).late);
    assert!(turn(&plan, &none, due + 3 * DAY, 0).late);
    // Work that goes on is not late, however long it takes. Work that broke off is in the end.
    let mut begun = none.clone();
    begun.get_mut(&A).unwrap().worked = Some(due + 9 * DAY);
    assert!(!turn(&plan, &begun, due + 10 * DAY, 0).late);
    assert!(turn(&plan, &begun, due + 12 * DAY, 0).late);
    // The server or its archive was away, so nobody could begin.
    let there = due + 5 * DAY;
    assert!(!turn(&plan, &none, there + 3 * DAY - 1, there).late);
    assert!(turn(&plan, &none, there + 3 * DAY, there).late);
}

#[test]
fn whoever_collected_from_it_since_the_day_has_done_it() {
    let due = at("2026-12-20T00:00");
    let mut plan = Plan::new(1, vec![A, B], Week, due);
    // The run of all on another computer was at it when the day came.
    let known = facts(&[(A, Some(due + HOUR)), (B, Some(due - HOUR))]);
    plan.settle(&known, due + 2 * HOUR);
    assert_eq!(turn(&plan, &known, due + 2 * HOUR, 0).left, [B]);
}

#[test]
fn one_that_cannot_be_had_does_not_hold_up_the_others() {
    let due = at("2026-12-20T00:00");
    let mut plan = Plan::new(1, vec![A, B, C], Week, due);
    let now = due + HOUR;
    // The word is of another turn, or of a profile that this computer does not have.
    plan.pass(A, due - DAY, now);
    plan.pass(9, due, now);
    assert_eq!(turn(&plan, &nothing_done(), now, 0).left, [A, B, C]);
    plan.pass(A, due, now);
    let mut known = facts(&[(A, None), (B, Some(now)), (C, None)]);
    // The owner switched it off.
    known.get_mut(&C).unwrap().on = false;
    plan.settle(&known, now + HOUR);
    assert_eq!((plan.done, plan.due), (Some(now), at("2026-12-27T00:00")));
    // It has its turn again the next time.
    assert_eq!(turn(&plan, &known, plan.due, 0).left, [A, B]);
}

#[test]
fn a_turn_ends_also_when_all_are_switched_off() {
    let due = at("2026-12-20T00:00");
    let mut plan = Plan::new(1, vec![A], Week, due);
    plan.settle(&Facts::new(), due + HOUR);
    assert_eq!(plan.due, at("2026-12-27T00:00"));
}

#[test]
fn a_clock_that_was_set_back_makes_no_turn_longer() {
    let now = at("2026-12-20T12:00");
    let mut plan = Plan::new(1, vec![A], Week, now + 300 * DAY);
    plan.done = Some(now + 290 * DAY);
    plan.settle(&nothing_done(), now);
    assert_eq!((plan.done, plan.due), (Some(now), at("2026-12-27T00:00")));
}

#[test]
fn a_profile_belongs_to_the_computer_that_chose_it_first() {
    let (mac, pc) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let (none, now) = (BTreeSet::new(), at("2026-12-20T12:00"));
    let mut plans = Plans::default();
    let mut choose = |computer, change: ChosenChange, removed: &BTreeSet<Uuid>, now| {
        let elsewhere = super::tests::choose(&mut plans, computer, &change, removed, now);
        (elsewhere, plans.clone())
    };
    assert_eq!(choose(mac, change(&[A, B], &[]), &none, now).0.unwrap(), []);
    let (elsewhere, plans) = choose(pc, change(&[B, C], &[]), &none, now + DAY);
    assert_eq!(elsewhere.unwrap(), [held(B, mac, Some(1))]);
    assert_eq!(plans.0[&mac][0].profiles, [A, B]);
    assert_eq!(plans.0[&pc][0].profiles, [C]);
    // The same once more changes nothing.
    assert_eq!(choose(pc, change(&[C], &[]), &none, now + 2 * DAY).1, plans);
    // The owner says that this one takes it. Nothing is left on the other when it had one.
    let (elsewhere, plans) = choose(pc, change(&[C, A], &[A]), &none, now + DAY);
    assert_eq!(elsewhere.unwrap(), []);
    assert_eq!(plans.0[&mac][0].profiles, [B]);
    assert_eq!(plans.0[&pc][0].profiles, [C, A]);
    // Those of a computer that was removed are free.
    let gone = BTreeSet::from([pc]);
    let laptop = Uuid::from_u128(3);
    let (elsewhere, plans) = choose(laptop, change(&[A, C], &[]), &gone, now + 9 * DAY);
    assert_eq!(elsewhere.unwrap(), []);
    assert!(!plans.0.contains_key(&pc));
    // Their turn goes on where it was.
    assert_eq!(plans.0[&laptop][0].due, now + DAY);
    // It gives up what it has.
    let (_, plans) = choose(laptop, change(&[], &[]), &none, now);
    assert_eq!(plans.0.keys().collect::<Vec<_>>(), [&mac]);
}

#[test]
fn one_set_has_ten_at_most() {
    let mut plans = Plans::default();
    let mac = Uuid::from_u128(1);
    let mut refused = |profiles: &[i64], take: &[i64]| {
        let change = change(profiles, take);
        choose(&mut plans, mac, &change, &BTreeSet::new(), 0).is_err()
    };
    assert!(!refused(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], &[]));
    assert!(refused(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], &[]));
    assert!(refused(&[1, 1], &[]));
    assert!(refused(&[1], &[2]));
}

#[test]
fn another_rhythm_counts_from_the_last_time() {
    let mac = Uuid::from_u128(1);
    let done = at("2026-12-20T12:00");
    let mut plan = Plan::new(1, vec![A], TwoWeeks, done);
    plan.settle(&facts(&[(A, Some(done))]), done);
    let mut plans = Plans(BTreeMap::from([(mac, vec![plan])]));
    let weekly = ChosenChange {
        every: Week,
        ..change(&[A, B], &[])
    };
    choose(&mut plans, mac, &weekly, &BTreeSet::new(), done + DAY).unwrap();
    assert_eq!(plans.0[&mac][0].due, at("2026-12-27T00:00"));
}

#[test]
fn what_was_picked_is_forgotten_after_three_days() {
    let (mac, now) = (Uuid::new_v4(), at("2026-12-29T10:00"));
    let ten: Vec<i64> = (1..=10).collect();
    let eleven: Vec<i64> = (1..=11).collect();
    let mut picks = Picks::default();
    assert!(picks.say(mac, &eleven, now).is_err());
    assert!(picks.say(mac, &[A, A], now).is_err());
    picks.say(mac, &ten, now).unwrap();
    picks.settle(now + LATE - 1);
    assert_eq!(picks.0[&mac].profiles, ten);
    // A clock that was set back keeps them no longer than that.
    picks.settle(now - DAY);
    assert_eq!(picks.0[&mac].at, now - DAY);
    picks.settle(now - DAY + LATE);
    assert_eq!(picks, Picks::default());
}

#[test]
fn a_change_never_covers_another_one() {
    let (mac, pc) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let plan = Plan::new(2, vec![A, B], Week, 0);
    let plans = Plans(BTreeMap::from([(pc, vec![plan])]));
    let from_mac = |profiles: &[i64], was: Option<(&[i64], Every)>| {
        let was = was.map(|(profiles, every)| ChosenBefore {
            profiles: profiles.to_vec(),
            every,
        });
        let change = ChosenChange {
            computer: Some(pc),
            every: Week,
            was,
            ..in_set(2, profiles, &[])
        };
        plans.unchanged(mac, &change).is_ok()
    };
    assert!(from_mac(&[A], Some((&[A, B], Week))));
    assert!(from_mac(&[], Some((&[A, B], Week))));
    assert!(from_mac(&[A], None));
    // Another order, another rhythm, one more, or no such set yet.
    for was in [
        (&[B, A][..], Week),
        (&[A, B], Month),
        (&[A], Week),
        (&[], Week),
    ] {
        assert!(!from_mac(&[A], Some(was)));
    }
    // Asked for once more, as the answer was lost.
    assert!(from_mac(&[A, B], Some((&[A], Week))));
    // Nobody begins a set for another computer.
    let first = ChosenChange {
        computer: Some(pc),
        ..in_set(1, &[C], &[])
    };
    assert!(plans.unchanged(mac, &first).is_err());
    assert!(plans.unchanged(pc, &first).is_ok());
}

#[test]
fn a_computer_has_three_sets_and_a_profile_is_in_one_of_all() {
    let (mac, pc) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let (none, now) = (BTreeSet::new(), at("2026-12-20T12:00"));
    let mut plans = Plans::default();
    choose(&mut plans, mac, &in_set(1, &[A, B], &[]), &none, now).unwrap();
    let weekly = ChosenChange {
        every: Week,
        ..in_set(3, &[B, C], &[])
    };
    // It stays where it is, also on the same computer, until the owner says that it moves.
    let elsewhere = choose(&mut plans, mac, &weekly, &none, now + DAY).unwrap();
    assert_eq!(elsewhere, [held(B, mac, Some(1))]);
    let elsewhere = choose(&mut plans, pc, &in_set(1, &[C, 4], &[]), &none, now).unwrap();
    assert_eq!(elsewhere, [held(C, mac, Some(3))]);
    let sets = |plans: &Plans, of| -> Vec<(u8, Every, Vec<i64>)> {
        let sets = plans.of(of).iter();
        sets.map(|one| (one.set, one.every, one.profiles.clone()))
            .collect()
    };
    assert_eq!(
        sets(&plans, mac),
        [(1, TwoWeeks, vec![A, B]), (3, Week, vec![C])]
    );
    let moves = in_set(3, &[C, B], &[B]);
    assert_eq!(
        choose(&mut plans, mac, &moves, &none, now + DAY).unwrap(),
        []
    );
    assert_eq!(
        sets(&plans, mac),
        [(1, TwoWeeks, vec![A]), (3, TwoWeeks, vec![C, B])]
    );
    // One that ends leaves the others and their numbers alone.
    choose(&mut plans, mac, &in_set(1, &[], &[]), &none, now).unwrap();
    assert_eq!(sets(&plans, mac), [(3, TwoWeeks, vec![C, B])]);
    // An app that knows one set only changes the first.
    choose(&mut plans, mac, &change(&[C], &[]), &none, now).unwrap();
    assert_eq!(sets(&plans, mac), [(3, TwoWeeks, vec![C])]);
    for wrong in [0, 4] {
        assert!(choose(&mut plans, mac, &in_set(wrong, &[A], &[]), &none, now).is_err());
    }
}

#[test]
fn what_was_chosen_before_there_were_sets_is_the_first() {
    let mac = Uuid::from_u128(1);
    let stored = json!({mac.to_string(): {"profiles":[1,2],"every":"week","due":7,"done":5,"passed":{"2":6}}});
    let mut plans: Plans = serde_json::from_value(stored).unwrap();
    let [first] = plans.of(mac) else {
        panic!("{plans:?}")
    };
    assert_eq!((first.set, first.due, first.done), (1, 7, Some(5)));
    assert_eq!(first.passed, BTreeMap::from([(2, 6)]));
    choose(&mut plans, mac, &in_set(2, &[C], &[]), &BTreeSet::new(), 9).unwrap();
    let stored = json!(plans);
    // An earlier server goes on with the first.
    assert_eq!(stored[mac.to_string()]["profiles"], json!([1, 2]));
    assert_eq!(serde_json::from_value::<Plans>(stored).unwrap(), plans);
}

#[test]
fn what_one_computer_collects_now_no_other_picks() {
    let (mac, pc) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let now = at("2026-12-29T10:00");
    let none = BTreeSet::new();
    let mut plans = Plans::default();
    choose(&mut plans, pc, &in_set(2, &[A], &[]), &none, now).unwrap();
    let mut picks = Picks::default();
    // As it was before there was this rule: the Mac is at one that is in a set of the PC.
    picks.say(mac, &[A, B], now).unwrap();
    let others = |now| Others {
        picked: &picks,
        removed: &none,
        now,
    };
    assert_eq!(
        plans.refuses(pc, &[A, B, C], &others(now)),
        [held(B, mac, None)]
    );
    assert_eq!(
        plans.refuses(mac, &[A, B], &others(now)),
        [held(A, pc, Some(2))]
    );
    // Nobody waits for one that says nothing any more.
    assert_eq!(plans.refuses(pc, &[B], &others(now + SILENT)), []);
    // The set of the PC stays as it is, and what the Mac collects now does not come to it.
    let elsewhere = plans.choose(pc, &in_set(2, &[A, B, C], &[]), &others(now));
    assert_eq!(elsewhere.unwrap(), [held(B, mac, None)]);
    assert_eq!(plans.of(pc)[0].profiles, [A, C]);
    let elsewhere = plans.choose(pc, &in_set(2, &[A, B, C], &[B]), &others(now));
    assert_eq!(elsewhere.unwrap(), []);
}

#[test]
fn a_set_that_waits_for_another_of_its_computer_is_not_late() {
    let (mac, due) = (Uuid::from_u128(1), at("2026-12-20T00:00"));
    let sets = vec![
        Plan::new(1, vec![A], Week, due),
        Plan::new(2, vec![B], Week, due),
    ];
    let plans = Plans(BTreeMap::from([(mac, sets)]));
    let mut known = nothing_done();
    known.get_mut(&A).unwrap().worked = Some(due + 5 * DAY);
    let worked = plans.worked(mac, &known);
    assert!(!plans.of(mac)[1].turn(&known, due + 6 * DAY, 0, worked).late);
    assert!(plans.of(mac)[1].turn(&known, due + 8 * DAY, 0, worked).late);
}

#[test]
fn the_sets_of_a_computer_that_is_gone_go_on_elsewhere_or_end() {
    let (sold, new) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let due = at("2026-12-20T00:00");
    let mut first = Plan::new(1, vec![A], Week, due);
    first.passed.insert(A, due + 5);
    let sets = vec![first.clone(), Plan::new(3, vec![B], Month, due)];
    let own = Plan::new(1, vec![C], Week, due);
    let before = Plans(BTreeMap::from([(sold, sets), (new, vec![own.clone()])]));

    // They keep all but the number, which may be in use.
    let mut plans = before.clone();
    assert_eq!(plans.leave(sold, None, Leaves::To(new)).unwrap(), 2);
    assert_eq!(plans.leave(sold, None, Leaves::To(new)).unwrap(), 0);
    let moved = Plan { set: 2, ..first };
    assert_eq!(plans.of(new)[..2], [own, moved]);
    assert_eq!((plans.of(new)[2].set, plans.of(new)[2].every), (3, Month));
    assert!(plans.of(sold).is_empty());

    // Without room for all of them nothing moves.
    let mut plans = before.clone();
    plans
        .0
        .get_mut(&new)
        .unwrap()
        .push(Plan::new(2, vec![9], Week, due));
    let full = plans.clone();
    assert!(plans.leave(sold, None, Leaves::To(new)).is_err());
    assert_eq!(plans, full);
    assert_eq!(plans.leave(sold, Some(3), Leaves::To(new)).unwrap(), 1);
    assert_eq!(plans.of(sold).len(), 1);

    let mut plans = before;
    assert_eq!(plans.leave(sold, None, Leaves::Stay).unwrap(), 0);
    assert_eq!(plans.leave(sold, None, Leaves::To(sold)).unwrap(), 0);
    assert_eq!(plans.leave(sold, Some(1), Leaves::End).unwrap(), 1);
    assert_eq!(plans.of(sold)[0].set, 3);
    assert_eq!(plans.leave(sold, None, Leaves::End).unwrap(), 1);
    assert_eq!(plans.0.len(), 1);
}

#[test]
fn a_turn_comes_also_on_a_day_without_a_midnight() {
    // Havana goes on from midnight to one o'clock on that day.
    let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().timestamp();
    let havana = Zone::named("America/Havana").unwrap();
    let done = at("2027-03-07T12:00:00-05:00");
    let turn = Every::Week.after_in(havana, done);
    assert_eq!(turn, at("2027-03-14T01:00:00-04:00"));
}
