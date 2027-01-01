//! Every case that the owner agreed to and that the server decides alone. That no two computers
//! get the same at one moment is checked with the database in `muselens-postgres/tests/rota.rs`.
use super::*;

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
const NOW: i64 = 1_800_000_000;

fn pc(number: u128) -> Uuid {
    Uuid::from_u128(number)
}
const MAC: Uuid = Uuid::from_u128(1);
const PC: Uuid = Uuid::from_u128(2);
const THIRD: Uuid = Uuid::from_u128(3);

/// So many profiles that are on, and three computers that were heard of just now.
fn facts(profiles: i64) -> Facts {
    Facts {
        now: NOW,
        profiles: (1..=profiles).map(|id| (id, None)).collect(),
        computers: [MAC, PC, THIRD].into(),
        ..Facts::default()
    }
}
/// Work that this computer began and touched so long ago.
fn work(computer: Uuid, ago: i64) -> Option<Work> {
    Some(Work {
        computer,
        worked: NOW - ago,
    })
}
/// A job that the computer that asks worked on at that time, and that ended.
fn ended(number: u128, worked: i64) -> Ended {
    Ended {
        job: Uuid::from_u128(1_000 + number),
        worked,
        nothing: false,
    }
}
fn on() -> Rota {
    Rota {
        on: true,
        ..Rota::default()
    }
}
fn after(turn: u64, became: RotaBecame) -> Option<RotaAfter> {
    Some(RotaAfter { turn, became })
}
impl Rota {
    fn of(&self, computer: Uuid) -> &Five {
        &self.computers[&computer]
    }
    /// The profile and the number of its turn.
    fn at(&self, computer: Uuid) -> (i64, u64) {
        let turn = self.of(computer).turn.as_ref().unwrap();
        (turn.profile, turn.number)
    }
    /// Asks as an app does that has nothing to tell, after a restart of the server.
    fn ask(&mut self, computer: Uuid, facts: &Facts) -> Step {
        *self = serde_json::from_value(serde_json::to_value(&*self).unwrap()).unwrap();
        self.next(computer, None, facts, facts.now as u64)
    }
    /// The work of this computer on the profile of its turn opened the fiftieth post just now.
    fn rests(&mut self, computer: Uuid, facts: &mut Facts) -> Step {
        let worked = Work {
            computer,
            worked: facts.now,
        };
        facts.profiles.insert(self.at(computer).0, Some(worked));
        facts.rest = Some(facts.now);
        self.ask(computer, facts)
    }
    /// Ends the turn of this computer as a job of its profile does.
    fn done(&mut self, computer: Uuid, facts: &mut Facts) -> i64 {
        let (profile, number) = self.at(computer);
        let job = ended(u128::from(number) << 64 | computer.as_u128(), facts.now);
        facts.ended.insert(profile, job);
        assert_eq!(self.ask(computer, facts).ended, Some(Why::Job));
        profile
    }
}
/// No profile is at two computers that still ask.
fn apart(rota: &Rota, now: i64) {
    let mut seen = BTreeSet::new();
    for five in rota.computers.values().filter(|five| !five.silent(now)) {
        assert!(five.profiles.len() <= FIVE);
        for profile in &five.profiles {
            assert!(seen.insert(*profile), "{profile} is at two computers");
        }
    }
}

#[test]
fn a_record_of_before_and_of_later_is_read() {
    let empty: Rota = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Rota::default());
    assert!(!empty.on);
    let later = r#"{"on":true,"new":1,"computers":{"00000000-0000-0000-0000-000000000001":
        {"profiles":[4,5],"turn":{"profile":4,"more":[1]},"later":"x"}},"ended":{"4":7}}"#;
    let later: Rota = serde_json::from_str(later).unwrap();
    assert_eq!(later.of(MAC).turn.as_ref().unwrap().number, 0);
    assert_eq!(later.ended[&4], 7);
}

#[test]
fn a_turn_lasts_until_a_job_ends_the_rest_begins_or_the_profile_cannot_be_had() {
    let (mut rota, mut facts) = (on(), facts(20));
    let step = rota.ask(MAC, &facts);
    assert_eq!((step.drawn, step.began, step.ended), (Some(5), true, None));
    let (first, number) = rota.at(MAC);
    assert_eq!(number, 1);
    // The night, a 429, a crash and Stop are nothing that the server sees: it goes on.
    for later in [60, 14 * HOUR, 2 * DAY] {
        facts.now = NOW + later;
        let before = rota.clone();
        assert_eq!(rota.ask(MAC, &facts), Step::default());
        assert_eq!(rota.at(MAC), (first, 1));
        assert_eq!(rota.of(MAC).profiles, before.of(MAC).profiles);
    }
    // Fifty posts were opened: the rest began.
    assert_eq!(rota.rests(MAC, &mut facts).ended, Some(Why::Rest));
    let (second, number) = rota.at(MAC);
    assert_ne!(second, first);
    assert_eq!(number, 2);
    // The same rest does not end the turn that began in it, however often it is asked.
    facts.now += 30 * 60;
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    // It had nothing new, so its job ended.
    assert_eq!(rota.done(MAC, &mut facts), second);
    let (third, number) = rota.at(MAC);
    assert_eq!(number, 3);
    // A turn of before says nothing, and neither does one that is still to come.
    for other in [1, 2, 4] {
        let told = after(other, RotaBecame::Unavailable);
        assert_eq!(
            rota.next(MAC, told.as_ref(), &facts, 9),
            Step::default(),
            "{other}"
        );
    }
    let told = after(3, RotaBecame::Unavailable);
    let step = rota.next(MAC, told.as_ref(), &facts, 9);
    assert_eq!(step.ended, Some(Why::Unavailable));
    let fourth = rota.at(MAC);
    // The answer was lost and the app says it again.
    assert_eq!(rota.next(MAC, told.as_ref(), &facts, 10), Step::default());
    assert_eq!(rota.at(MAC), fourth);
    let had: Vec<i64> = rota.of(MAC).had.iter().copied().collect();
    let mut all = vec![first, second, third];
    all.sort_unstable();
    assert_eq!(had, all);
    assert_eq!(rota.ended.len(), 3);
}

#[test]
fn a_job_that_ended_before_the_turn_does_not_end_it() {
    let (mut rota, mut facts) = (on(), facts(3));
    for id in 1..=3 {
        facts.ended.insert(id, ended(1, NOW));
    }
    rota.ask(MAC, &facts);
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    // A rest of the same second as the beginning ends it once.
    assert_eq!(rota.rests(MAC, &mut facts).ended, Some(Why::Rest));
    assert_eq!(rota.ask(MAC, &facts), Step::default());
}

#[test]
fn a_wait_for_lists_puts_a_profile_behind_the_others_once() {
    let (mut rota, mut facts) = (on(), facts(3));
    rota.ask(MAC, &facts);
    let order = rota.of(MAC).profiles.clone();
    let lists = |turn| after(turn, RotaBecame::Lists);
    let step = rota.next(MAC, lists(1).as_ref(), &facts, 1);
    assert_eq!((step.ended, step.began), (Some(Why::Lists), true));
    assert_eq!(rota.at(MAC), (order[1], 2));
    assert_eq!(rota.of(MAC).profiles, [order[1], order[2], order[0]]);
    assert!(rota.of(MAC).had.is_empty() && rota.ended.is_empty());
    // Said again after a lost answer.
    assert_eq!(
        rota.next(MAC, lists(1).as_ref(), &facts, 1),
        Step::default()
    );
    // The others wait for lists as well. After one pass the turn stays where it is.
    rota.next(MAC, lists(2).as_ref(), &facts, 1);
    assert_eq!(rota.at(MAC), (order[2], 3));
    assert_eq!(
        rota.next(MAC, lists(3).as_ref(), &facts, 1),
        Step::default()
    );
    // It went on and came to its end, so the others may be put behind once more.
    assert_eq!(rota.done(MAC, &mut facts), order[2]);
    assert_eq!(rota.at(MAC).0, order[0]);
    let number = rota.at(MAC).1;
    let step = rota.next(MAC, lists(number).as_ref(), &facts, 1);
    assert_eq!(step.ended, Some(Why::Lists));
    assert_eq!(rota.at(MAC).0, order[1]);
    // The only one that is left stays.
    rota.done(MAC, &mut facts);
    let number = rota.at(MAC).1;
    assert_eq!(
        rota.next(MAC, lists(number).as_ref(), &facts, 1),
        Step::default()
    );
    assert_eq!(rota.at(MAC), (order[0], number));
}

#[test]
fn the_next_five_leave_out_the_last_five() {
    let (mut rota, mut facts) = (on(), facts(12));
    rota.ask(MAC, &facts);
    let first = rota.of(MAC).profiles.clone();
    for _ in 0..4 {
        rota.done(MAC, &mut facts);
        assert_eq!(rota.of(MAC).profiles, first);
    }
    rota.done(MAC, &mut facts);
    let second = rota.of(MAC).profiles.clone();
    assert_eq!(rota.of(MAC).last, first);
    assert_eq!(second.len(), 5);
    assert!(second.iter().all(|id| !first.contains(id)));
    // Two are left that never had a turn. The one that waited longest is always drawn, so
    // both had theirs after two more fives.
    let mut seen: BTreeSet<i64> = first.iter().chain(&second).copied().collect();
    for _ in 0..2 {
        for _ in 0..5 {
            rota.done(MAC, &mut facts);
        }
        let next = rota.of(MAC);
        assert!(next.profiles.iter().all(|id| !next.last.contains(id)));
        seen.extend(&next.profiles);
    }
    assert_eq!(seen.len(), 12);
    assert_eq!(rota.turns, 16);
}

#[test]
fn few_profiles_are_enough() {
    // None: nothing is drawn, and the question can be asked again.
    let (mut rota, facts) = (on(), facts(0));
    let step = rota.ask(MAC, &facts);
    assert_eq!((step.drawn, step.began), (Some(0), false));
    assert_eq!(rota.of(MAC).turn, None);

    // One: the same again and again, each time as another turn.
    let (mut rota, mut facts) = (on(), self::facts(1));
    rota.ask(MAC, &facts);
    for number in 1..4 {
        assert_eq!(rota.at(MAC), (1, number));
        assert_eq!(rota.done(MAC, &mut facts), 1);
    }
    let told = after(4, RotaBecame::Unavailable);
    rota.next(MAC, told.as_ref(), &facts, 1);
    // It cannot be had, so nothing is free for the rest of the day.
    assert_eq!(rota.of(MAC).turn, None);
    facts.now += NOTHING_NEW;
    rota.next(MAC, told.as_ref(), &facts, 1);
    assert_eq!(rota.at(MAC), (1, 5));
    assert_eq!(rota.next(MAC, told.as_ref(), &facts, 1), Step::default());

    // Four: one computer has them all, and each comes once in four turns.
    let (mut rota, mut facts) = (on(), self::facts(4));
    rota.ask(MAC, &facts);
    let mut turns = Vec::new();
    for _ in 0..12 {
        turns.push(rota.done(MAC, &mut facts));
    }
    for round in turns.chunks(4) {
        let different: BTreeSet<&i64> = round.iter().collect();
        assert_eq!(different.len(), 4, "{turns:?}");
    }

    // Seven: five, then the two others with three of the last.
    let (mut rota, mut facts) = (on(), self::facts(7));
    rota.ask(MAC, &facts);
    let first = rota.of(MAC).profiles.clone();
    for _ in 0..5 {
        rota.done(MAC, &mut facts);
    }
    let second = &rota.of(MAC).profiles;
    assert_eq!(second.len(), 5);
    assert!((1..=7).all(|id| first.contains(&id) || second.contains(&id)));
}

#[test]
fn computers_that_ask_together_share_few_profiles() {
    let (mut rota, facts) = (on(), facts(4));
    rota.ask(MAC, &facts);
    // It was alone and took them all. The other one gets its part with the next question.
    assert_eq!(rota.of(MAC).profiles.len(), 4);
    assert_eq!(rota.ask(PC, &facts).drawn, Some(0));
    let turn = rota.at(MAC);
    rota.ask(MAC, &facts);
    assert_eq!((rota.at(MAC), rota.of(MAC).profiles.len()), (turn, 2));
    assert_eq!(rota.ask(PC, &facts).drawn, Some(2));
    // Both have some, so nobody gives up anything more.
    rota.ask(MAC, &facts);
    assert_eq!(rota.of(MAC).profiles.len(), 2);
    apart(&rota, NOW);
    assert_eq!(rota.held(None, NOW).len(), 4);
    assert_eq!(rota.held(Some(PC), NOW).len(), 2);
}

#[test]
fn where_nothing_was_found_nobody_looks_again_on_the_same_day() {
    let (mut rota, mut facts) = (on(), facts(3));
    rota.ask(MAC, &facts);
    let mut seen = BTreeSet::new();
    for _ in 0..3 {
        let (profile, number) = rota.at(MAC);
        let job = Ended {
            nothing: number != 2,
            ..ended(u128::from(number), facts.now)
        };
        facts.ended.insert(profile, job);
        rota.ask(MAC, &facts);
        seen.insert(profile);
        facts.now += 60;
    }
    assert_eq!(seen.len(), 3);
    // Only the one that gave posts comes again. It is looked at until it has nothing either.
    assert_eq!(rota.of(MAC).profiles.len(), 1);
    let (profile, number) = rota.at(MAC);
    let job = Ended {
        nothing: true,
        ..ended(u128::from(number), facts.now)
    };
    facts.ended.insert(profile, job);
    let step = rota.ask(MAC, &facts);
    assert_eq!((step.drawn, step.began), (Some(0), false));
    facts.now += NOTHING_NEW;
    assert_eq!(rota.ask(MAC, &facts).drawn, Some(3));
}

#[test]
fn what_was_begun_is_not_given_to_a_computer_that_has_none() {
    let (mut rota, mut facts) = (on(), facts(4));
    rota.ask(MAC, &facts);
    for id in 1..=4 {
        facts.profiles.insert(id, work(MAC, 0));
    }
    rota.ask(PC, &facts);
    rota.ask(MAC, &facts);
    assert_eq!(rota.of(MAC).profiles.len(), 4);
    // Nor for one that asked days ago.
    let (mut rota, mut facts) = (on(), self::facts(4));
    rota.ask(MAC, &facts);
    rota.ask(PC, &facts);
    facts.now = NOW + GONE;
    rota.ask(MAC, &facts);
    assert_eq!(rota.of(MAC).profiles.len(), 4);
}

#[test]
fn work_that_another_computer_began_stays_with_it_until_it_is_gone() {
    let (mut rota, mut facts) = (on(), facts(5));
    facts.profiles.insert(2, work(PC, 0));
    facts.profiles.insert(3, work(MAC, 0));
    rota.ask(MAC, &facts);
    let mut mine = rota.of(MAC).profiles.clone();
    mine.sort_unstable();
    assert_eq!(mine, [1, 3, 4, 5]);
    // The other one began it meanwhile, as its owner picked it there.
    facts.profiles.insert(4, work(PC, 0));
    rota.ask(MAC, &facts);
    assert!(!rota.of(MAC).profiles.contains(&4));
    // That computer did not touch them for three days and did not ask either.
    facts.profiles.insert(2, work(PC, GONE));
    facts.profiles.insert(4, work(PC, GONE));
    for _ in 0..3 {
        rota.done(MAC, &mut facts);
    }
    assert!(rota.of(MAC).profiles.contains(&2) && rota.of(MAC).profiles.contains(&4));
    // Or it was removed.
    let mut facts = self::facts(5);
    facts.profiles.insert(2, work(PC, 0));
    facts.computers.remove(&PC);
    rota = on();
    rota.ask(MAC, &facts);
    assert_eq!(rota.of(MAC).profiles.len(), 5);
}

/// The app of a computer is open, so the server hears of it, but it collects nothing for weeks.
#[test]
fn a_computer_that_is_open_and_stopped_keeps_its_begun_work_for_three_days_only() {
    let (mut rota, mut facts) = (on(), facts(3));
    rota.ask(PC, &facts);
    for id in 1..=3 {
        facts.profiles.insert(id, work(PC, 0));
    }
    // The night, a wait of a day after a 429 and a pause of two days: nobody takes it.
    for later in [14 * HOUR, DAY, 2 * DAY, GONE - 1] {
        facts.now = NOW + later;
        assert_eq!(rota.ask(MAC, &facts).drawn, Some(0), "{later}");
    }
    // It asks, so it is still at it, whenever it last worked.
    facts.now = NOW + 2 * DAY;
    rota.ask(PC, &facts);
    facts.now = NOW + GONE + DAY;
    assert_eq!(rota.ask(MAC, &facts).drawn, Some(0));
    // It works, so it is still at it, whenever it last asked.
    facts.now = NOW + 2 * GONE;
    facts.profiles.insert(1, work(PC, -2 * GONE + HOUR));
    rota.ask(MAC, &facts);
    assert_eq!(rota.of(MAC).profiles.len(), 2);
    assert!(!rota.of(MAC).profiles.contains(&1));
}

#[test]
fn only_a_job_that_this_computer_worked_on_within_the_turn_ends_it() {
    let (mut rota, mut facts) = (on(), facts(1));
    // It worked on a job an hour ago. The turn of then ended with the rest.
    facts.now = NOW - 2 * HOUR;
    rota.ask(MAC, &facts);
    facts.now = NOW - HOUR;
    assert_eq!(rota.rests(MAC, &mut facts).ended, Some(Why::Rest));
    facts.now = NOW;
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    let number = rota.at(MAC).1;
    // The app begins the profile anew and the server cancels what was left: that job ended
    // now, and this computer worked on it last, but before this turn.
    facts.ended.insert(1, ended(1, NOW - HOUR - 60));
    facts.now = NOW + 60;
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    assert_eq!(rota.at(MAC), (1, number));
    // A job that was running when the turn began and that it went on with ends it.
    facts.ended.insert(1, ended(2, NOW + 30));
    assert_eq!(rota.ask(MAC, &facts).ended, Some(Why::Job));
    // The same one does not end the next turn, though it was worked on in its very second.
    facts.ended.insert(1, ended(2, facts.now));
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    assert_eq!(rota.of(MAC).before, Some(Why::Job));
}

#[test]
fn a_rest_that_other_posts_brought_leaves_the_turn() {
    let (mut rota, mut facts) = (on(), facts(7));
    rota.ask(MAC, &facts);
    let turn = rota.at(MAC);
    // The owner collected from another one, or the work of the turn before came to its fifty. This
    // profile was last worked on before its turn.
    for (before, rest) in [(None, 60), (work(MAC, 1), 120)] {
        facts.profiles.insert(turn.0, before);
        facts.now = NOW + rest;
        facts.rest = Some(facts.now);
        assert_eq!(rota.ask(MAC, &facts), Step::default());
        assert_eq!(rota.at(MAC), turn);
    }
    // Its work begins when that rest is over, and the same rest does not end it then.
    facts.now += 2 * HOUR;
    facts.profiles.insert(turn.0, work(MAC, NOW - facts.now));
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    assert_eq!(rota.rests(MAC, &mut facts).ended, Some(Why::Rest));
}

#[test]
fn what_the_owner_of_another_computer_picked_there_is_not_drawn() {
    let (mut rota, mut facts) = (on(), facts(7));
    facts.picked = [2, 3].into();
    rota.ask(MAC, &facts);
    let mut mine = rota.of(MAC).profiles.clone();
    mine.sort_unstable();
    assert_eq!(mine, [1, 4, 5, 6, 7]);
    // Picked after it was drawn: the owner is told there, and what he does then wins.
    facts.picked = [4].into();
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    assert!(rota.of(MAC).profiles.contains(&4));
}

#[test]
fn a_reason_that_a_later_server_wrote_is_passed_over() {
    let later = r#"{"computers":{"00000000-0000-0000-0000-000000000001":{"before":"moon"},
        "00000000-0000-0000-0000-000000000002":{"before":"lists"}}}"#;
    let later: Rota = serde_json::from_str(later).unwrap();
    assert_eq!(later.of(MAC).before, None);
    assert_eq!(later.of(PC).before, Some(Why::Lists));
}

#[test]
fn profiles_come_and_go_in_the_middle_of_five() {
    let (mut rota, mut facts) = (on(), facts(6));
    rota.ask(MAC, &facts);
    let five = rota.of(MAC).profiles.clone();
    let (first, _) = rota.at(MAC);
    // The one of the turn is switched off, and one that waits is deleted.
    facts.profiles.remove(&first);
    facts.profiles.remove(&five[3]);
    facts.profiles.insert(7, None);
    let step = rota.ask(MAC, &facts);
    assert_eq!((step.ended, step.drawn), (Some(Why::Away), None));
    assert_eq!(rota.of(MAC).profiles, [five[1], five[2], five[4]]);
    assert_eq!(rota.at(MAC), (five[1], 2));
    // It had no turn, so it does not count as one that had.
    assert!(rota.ended.is_empty());
    for _ in 0..3 {
        rota.done(MAC, &mut facts);
    }
    // The new one and the one that was left over come now, and the first one when it is on again.
    let next = &rota.of(MAC).profiles;
    let left: i64 = (1..=6).find(|id| !five.contains(id)).unwrap();
    assert!(next.contains(&7) && next.contains(&left), "{next:?}");
    facts.profiles.insert(first, None);
    let mut seen = BTreeSet::new();
    for _ in 0..10 {
        seen.insert(rota.done(MAC, &mut facts));
    }
    assert!(seen.contains(&first));
}

#[test]
fn a_computer_that_is_gone_keeps_nothing_and_takes_nothing_back() {
    let (mut rota, mut facts) = (on(), facts(8));
    rota.ask(MAC, &facts);
    rota.ask(PC, &facts);
    apart(&rota, NOW);
    assert_eq!(rota.of(PC).profiles.len(), 3);
    let (at, number) = rota.at(PC);
    let pcs = rota.of(PC).profiles.clone();
    // The PC says nothing for three days. Its three are free for the Mac.
    facts.now = NOW + GONE;
    facts.computers.insert(MAC);
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    assert_eq!(rota.held(None, facts.now).len(), 5);
    for _ in 0..5 {
        rota.done(MAC, &mut facts);
    }
    let taken: Vec<i64> = rota.of(MAC).profiles.clone();
    assert!(pcs.iter().all(|id| taken.contains(id)), "{taken:?} {pcs:?}");
    // It comes back: what the Mac has now it does not take back, and gets others.
    facts.computers.insert(PC);
    let step = rota.ask(PC, &facts);
    assert_eq!(step.ended, Some(Why::Away));
    assert_ne!(rota.at(PC), (at, number));
    apart(&rota, facts.now);
    assert!(!rota.of(PC).profiles.is_empty());

    // One that was removed is forgotten at the next question of any other.
    facts.computers.remove(&PC);
    rota.ask(MAC, &facts);
    assert!(!rota.computers.contains_key(&PC));

    // One that comes back before anybody took its profiles goes on where it was.
    let (mut rota, mut facts) = (on(), self::facts(8));
    rota.ask(PC, &facts);
    let before = rota.at(PC);
    facts.now = NOW + 5 * DAY;
    assert_eq!(rota.ask(PC, &facts), Step::default());
    assert_eq!(rota.at(PC), before);
}

#[test]
fn a_clock_that_was_set_back_ends_no_turn() {
    let (mut rota, mut facts) = (on(), facts(9));
    rota.ask(MAC, &facts);
    rota.done(MAC, &mut facts);
    let before = rota.at(MAC);
    facts.now = NOW - DAY;
    assert_eq!(rota.ask(MAC, &facts), Step::default());
    assert_eq!(rota.at(MAC), before);
    assert!(rota.ended.values().all(|at| *at == facts.now));
    assert!(!rota.of(MAC).silent(facts.now));
}

#[test]
fn it_is_turned_on_and_off_once() {
    let mut rota = Rota::default();
    assert!(rota.switch(true, 5) && rota.on);
    assert!(!rota.switch(true, 9));
    assert_eq!(rota.since, 5);
    assert!(rota.switch(false, 12) && !rota.on);
}

#[test]
fn a_rest_while_nobody_drew_ends_no_turn() {
    let (mut rota, mut facts) = (on(), facts(7));
    rota.ask(MAC, &facts);
    let (profile, had) = (rota.at(MAC).0, rota.ended.clone());
    rota.switch(false, NOW + 1);
    facts.rest = Some(NOW + 2);
    facts.now = NOW + 3;
    rota.switch(true, facts.now);
    let step = rota.ask(MAC, &facts);
    assert_eq!((step.ended, step.began), (None, true));
    assert_eq!((rota.at(MAC).0, &rota.ended), (profile, &had));
}

/// Three computers for a month, and one more for a while. Every step is a question after a
/// restart, every seventh is asked twice as after a lost answer. Profiles come and go, a computer
/// is silent for days and another one is removed.
#[test]
fn a_month_with_several_computers_leaves_no_profile_behind_and_none_at_two() {
    const STEP: i64 = 600;
    struct Desk {
        opened: i64,
        rest: Option<i64>,
        until: i64,
    }
    let mut rota = on();
    let mut profiles: BTreeMap<i64, Option<Work>> = (1..=60).map(|id| (id, None)).collect();
    let mut ended: BTreeMap<Uuid, BTreeMap<i64, Ended>> = BTreeMap::new();
    let mut new_posts: BTreeMap<i64, i64> = BTreeMap::new();
    let mut desks: BTreeMap<Uuid, Desk> = BTreeMap::new();
    let mut heard: BTreeSet<Uuid> = BTreeSet::new();
    let mut turns: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    let mut numbers: BTreeMap<Uuid, u64> = BTreeMap::new();
    let (mut jobs, mut questions, mut fives) = (0_u128, 0_u64, 0);
    let fourth = pc(4);
    let start = NOW - NOW % DAY;
    for step in 0..30 * DAY / STEP {
        let now = start + step * STEP;
        let (day, hour) = ((now - start) / DAY, (now % DAY) / HOUR);
        if now % DAY == 0 {
            for id in profiles.keys() {
                // Some never have anything new, some have more than fifty a day.
                let most = [0, 3, 8, 20, 70][(*id % 5) as usize];
                *new_posts.entry(*id).or_default() += most;
            }
            match day {
                5 => drop(profiles.remove(&7)),
                6 => profiles.extend((61..=64).map(|id| (id, None))),
                8 => drop(profiles.remove(&12)),
                12 => drop(profiles.insert(7, None)),
                _ => {}
            }
        }
        // By day only, as the pace lets them.
        if !(9..22).contains(&hour) {
            continue;
        }
        let there = |id: Uuid| match id {
            // Silent for five days, and back.
            PC => !(10..15).contains(&day),
            // Removed for good.
            THIRD => day < 18,
            // Comes later and is turned off for long in between.
            id if id == fourth => (3..9).contains(&day) || day >= 20,
            _ => true,
        };
        for computer in [MAC, PC, THIRD, fourth] {
            if !there(computer) {
                if computer == THIRD {
                    heard.remove(&computer);
                    desks.remove(&computer);
                    // What it began is nobody's any more.
                    for one in profiles.values_mut() {
                        *one = one.filter(|work| work.computer != THIRD);
                    }
                }
                continue;
            }
            heard.insert(computer);
            let desk = desks.entry(computer).or_insert(Desk {
                opened: 0,
                rest: None,
                until: 0,
            });
            let facts = Facts {
                now,
                profiles: profiles.clone(),
                computers: heard.clone(),
                picked: BTreeSet::new(),
                ended: ended.get(&computer).cloned().unwrap_or_default(),
                rest: desk.rest,
            };
            // Profile 13 is private: the app can only say so.
            let at = rota
                .computers
                .get(&computer)
                .and_then(|five| five.turn.clone());
            let private = at.filter(|turn| turn.profile == 13);
            let told = private.map(|turn| RotaAfter {
                turn: turn.number,
                became: RotaBecame::Unavailable,
            });
            rota = serde_json::from_value(serde_json::to_value(&rota).unwrap()).unwrap();
            questions += 1;
            let step = rota.next(computer, told.as_ref(), &facts, questions);
            if questions % 7 == 0 {
                let once = rota.clone();
                let again = rota.next(computer, told.as_ref(), &facts, questions + 1);
                assert_eq!((again, &rota), (Step::default(), &once));
            }
            apart(&rota, now);
            let five = rota.of(computer);
            if step.drawn.is_some() {
                fives += 1;
                let free = |id: &&i64| {
                    rota.free_for(computer, **id, &facts)
                        && !rota.held(Some(computer), now).contains_key(id)
                        && !five.last.contains(id)
                };
                if profiles.keys().filter(free).count() >= FIVE {
                    assert_eq!(five.profiles.len(), FIVE);
                    assert!(five.profiles.iter().all(|id| !five.last.contains(id)));
                }
            }
            let Some(turn) = five.turn.clone() else {
                continue;
            };
            assert!(five.profiles.contains(&turn.profile) && !five.had.contains(&turn.profile));
            assert!(profiles.contains_key(&turn.profile));
            // A turn changes only with a reason, and its number never goes back.
            let number = numbers.insert(computer, turn.number).unwrap_or(0);
            assert!(turn.number >= number);
            assert_eq!(turn.number > number, step.began);
            if step.began {
                turns.entry(turn.profile).or_default().push(now);
            }
            if now < desk.until || turn.profile == 13 {
                continue;
            }
            // It works for ten minutes: up to eight posts, and never more than fifty before a rest.
            let known = profiles.get_mut(&turn.profile).unwrap();
            let left = new_posts.entry(turn.profile).or_default();
            let opens = (*left).min(8).min(50 - desk.opened);
            *left -= opens;
            desk.opened += opens;
            *known = Some(Work {
                computer,
                worked: now,
            });
            if desk.opened == 50 {
                desk.opened = 0;
                desk.rest = Some(now);
                desk.until = now + 65 * 60 + (questions as i64 % 56) * 60;
            } else if *left == 0 {
                jobs += 1;
                let job = self::ended(jobs, now);
                ended.entry(computer).or_default().insert(turn.profile, job);
                *known = None;
            }
        }
    }
    let end = start + 30 * DAY;
    assert!(fives > 100, "{fives}");
    // Whatever was on all the time came again and again, and never waited for a week.
    for id in (1..=60).filter(|id| ![7, 12].contains(id)) {
        let times = turns
            .get(&id)
            .unwrap_or_else(|| panic!("{id} never had a turn"));
        let mut before = start;
        for at in times.iter().chain([&end]) {
            assert!(
                at - before < 7 * DAY,
                "{id} waited {} days",
                (at - before) / DAY
            );
            before = *at;
        }
        assert!(times.len() >= 5, "{id}: {}", times.len());
    }
    // The ones that came later had theirs as well, and the one that was deleted has no trace.
    assert!((61..=64).all(|id| turns.contains_key(&id)));
    assert!(!rota.ended.contains_key(&12));
    assert!(!rota.computers.contains_key(&THIRD));
}

#[test]
fn the_numbers_of_turns_go_on_after_a_computer_was_removed_and_came_back() {
    let (mut rota, mut facts) = (on(), facts(20));
    rota.ask(MAC, &facts);
    rota.done(MAC, &mut facts);
    rota.done(MAC, &mut facts);
    let before = rota.at(MAC);
    facts.computers.remove(&MAC);
    rota.ask(PC, &facts);
    facts.computers.insert(MAC);
    rota.ask(MAC, &facts);
    assert!(rota.at(MAC).1 > before.1);
    // What its app still wanted to tell of a turn of before says nothing of this one.
    let told = after(before.1, RotaBecame::Unavailable);
    assert_eq!(rota.next(MAC, told.as_ref(), &facts, 1), Step::default());
}
