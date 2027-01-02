//! Several computers that wait for the same post.
use super::*;

const COMPUTERS: [Uuid; 3] = [MAC, PC, Uuid::from_u128(77)];

fn posts(pace: &LoginPace, computer: Uuid) -> i64 {
    pace.slices().get(&computer).map_or(0, Slice::opened)
}
/// The computers ask at the second that they were told, the first ones first, as their ways to the
/// server have it. Gives back when each post was allowed, and to whom.
fn collect(pace: &mut LoginPace, computers: &[Uuid], start: i64, seconds: i64) -> Vec<(i64, Uuid)> {
    let mut next = vec![start; computers.len()];
    let mut opened = vec![];
    for now in start..start + seconds {
        for (at, computer) in next.iter_mut().zip(computers) {
            if *at > now {
                continue;
            }
            let question = (*computer, Uuid::new_v4());
            let answer = pace.ask(now, question, Wanted::Action, false, Report::default());
            *at = match answer.wait {
                Some(wait) => wait.until.unwrap(),
                None => {
                    opened.push((now, *computer));
                    now + 20
                }
            };
            assert!(*at > now);
        }
    }
    opened
}
fn all(speed: Speed) -> LoginPace {
    new()
        .with(speed, Hours::off(), Counted::new())
        .with_slices(Slices::new())
}

#[test]
fn computers_that_wait_have_a_post_in_turn() {
    for speed in Speed::ALL {
        for count in 2..=3 {
            let mut pace = all(speed);
            let opened = collect(&mut pace, &COMPUTERS[..count], T, 45 * MINUTE);
            let each = COMPUTERS[..count]
                .iter()
                .map(|computer| posts(&pace, *computer));
            let (least, most) = (each.clone().min().unwrap(), each.max().unwrap());
            assert!(most - least <= 2, "{speed:?}: {least} to {most}");
            // Nobody waits for more than a round, after the first ones that follow at once.
            for turn in opened[6..].windows(count) {
                let mut who: Vec<_> = turn.iter().map(|(_, computer)| computer).collect();
                who.sort_unstable();
                who.dedup();
                assert_eq!(who.len(), count, "{speed:?}");
            }
        }
    }
}

#[test]
fn together_they_open_no_more_and_hardly_fewer() {
    for speed in Speed::ALL {
        let alone = collect(&mut all(speed), &COMPUTERS[..1], T, 25 * MINUTE).len();
        let three = collect(&mut all(speed), &COMPUTERS, T, 25 * MINUTE).len();
        assert!((alone - 2..=alone + 1).contains(&three), "{alone}, {three}");
    }
}

#[test]
fn one_that_went_away_holds_up_the_others_once() {
    let mut pace = all(Speed::Normal);
    collect(&mut pace, &COMPUTERS, T, 10 * MINUTE);
    let gone = posts(&pace, COMPUTERS[2]);
    let start = T + 10 * MINUTE;
    let opened = collect(&mut pace, &COMPUTERS[..2], start, 20 * MINUTE);
    assert_eq!(posts(&pace, COMPUTERS[2]), gone);
    let apart: Vec<_> = opened.windows(2).map(|two| two[1].0 - two[0].0).collect();
    assert!(opened.len() >= 18, "{apart:?}");
    assert!(apart[2..].iter().all(|seconds| *seconds <= 70), "{apart:?}");
}

#[test]
fn a_computer_alone_and_one_that_rests_change_nothing() {
    let mut pace = all(Speed::Normal);
    let opened = collect(&mut pace, &[MAC], T, 20 * MINUTE);
    // The other one waits for its long rest and not for a post.
    let mut beside = all(Speed::Normal);
    beside.remember(
        T,
        PC,
        Uuid::new_v4(),
        Some(Wait {
            reason: Rest,
            until: Some(T + 5 * MINUTE),
        }),
    );
    assert_eq!(collect(&mut beside, &[MAC], T, 20 * MINUTE), opened);
}
