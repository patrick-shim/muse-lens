//! Three computers share the few posts and lists that a day has after a 429, and none of them
//! reads its long list again and again without getting anywhere. The rules are those of the server
//! and of this app; only the time and the platform are made up.
use super::pass::{POSTS_A_LOAD, is_enough, loads_to_new_posts};
use muselens_core::{
    base::hours::{Hours, Window},
    collection::pace::{Allowance, Counted, LoginPace, Report, when_it_fits},
    contracts::pace::{Speed, Wanted},
};
use uuid::Uuid;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// 2026-12-31, an hour in Korea.
const fn korea(hour: i64) -> i64 {
    1_798_642_800 + hour * HOUR
}

enum Doing {
    Begins,
    /// Reads its list, of which so many posts were seen.
    Reads(usize),
    Opens,
    Done,
}
struct Computer {
    id: Uuid,
    /// The posts of its profile, those that its list showed, and those that were opened.
    posts: usize,
    known: usize,
    opened: usize,
    at: i64,
    doing: Doing,
}
fn ask(pace: &mut LoginPace, now: i64, id: Uuid, wanted: Wanted) -> Allowance {
    pace.ask(now, (id, Uuid::new_v4()), wanted, false, Report::default())
}
/// The evening of a day whose posts and lists are nearly used up, two days after a 429.
fn evening() -> LoginPace {
    let id = Uuid::from_u128(9);
    let mut pace = LoginPace::new(korea(-40));
    let told = pace.slow_down(korea(-40), (id, Uuid::new_v4()), 0, None, false);
    assert!(!told.granted && korea(-40) + 8 * HOUR < korea(8));
    for hour in [8, 10, 13] {
        let opened = Report {
            by_hand: 25,
            ..Report::default()
        };
        let question = (id, Uuid::new_v4());
        pace.ask(korea(hour), question, Wanted::Nothing, false, opened);
    }
    let mut lists = Counted::new();
    for (from, many) in [(-6, 22), (8, 40), (13, 60)] {
        for one in 0..many {
            lists.push_back((korea(from) + one / 21 * 32 * MINUTE + one % 21 * 35, 1));
        }
    }
    let window = |from: i64, to: i64| Window {
        from: from * 60,
        to: to * 60,
    };
    let hours = Hours {
        windows: vec![window(8, 10), window(13, 15), window(18, 22)],
        ..Hours::default()
    };
    pace.with(Speed::Normal, hours, lists)
}
impl Computer {
    /// All that wait for the next post ask in the same second. Whose question comes first is
    /// chance.
    fn chance(&self) -> u64 {
        let mixed =
            (self.at as u64 ^ (self.id.as_u128() as u64) << 40).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (mixed ^ mixed >> 32).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32
    }
    fn goes_on(&mut self, pace: &mut LoginPace) {
        let now = self.at;
        match self.doing {
            Doing::Begins => {
                let loads = loads_to_new_posts(self.known);
                let ahead = pace.tell_ahead(now, self.id, false, Some(loads));
                let fits = when_it_fits(&ahead, loads);
                self.at += fits.map_or(HOUR, |time| time.in_seconds);
                if self.at == now {
                    self.doing = Doing::Reads(0);
                }
            }
            Doing::Reads(seen) => match ask(pace, now, self.id, Wanted::List).wait {
                None => {
                    let seen = (seen + POSTS_A_LOAD).min(self.posts);
                    let new = seen.saturating_sub(self.known);
                    self.at += 35;
                    self.doing = Doing::Reads(seen);
                    if seen == self.posts || is_enough(new, seen, self.posts as u64, 4.0) {
                        self.shows(seen);
                    }
                }
                // The page is kept for an hour. After that the list begins at its top.
                Some(wait) if wait.until.unwrap() - now > HOUR => {
                    self.shows(seen);
                    if self.opened == self.known {
                        self.at = wait.until.unwrap();
                    }
                }
                Some(wait) => self.at = wait.until.unwrap(),
            },
            Doing::Opens if self.opened == self.known => {
                self.doing = if self.known == self.posts {
                    Doing::Done
                } else {
                    Doing::Begins
                };
            }
            Doing::Opens => match ask(pace, now, self.id, Wanted::Action).wait {
                None => (self.opened, self.at) = (self.opened + 1, now + 15),
                Some(wait) => self.at = wait.until.unwrap(),
            },
            Doing::Done => self.at += HOUR,
        }
    }
    fn shows(&mut self, seen: usize) {
        self.known = self.known.max(seen);
        self.doing = Doing::Opens;
    }
}

#[test]
fn three_computers_all_get_on_with_what_a_429_leaves_of_a_day() {
    for profiles in [
        [(47, 400), (36, 600), (97, 935)],
        [(300, 1_500), (400, 2_000), (97, 935)],
        [(600, 1_500), (700, 2_000), (97, 935)],
        [(300, 1_500), (700, 2_000), (500, 935)],
        [(700, 1_500), (700, 2_000), (700, 1_935)],
    ] {
        let mut pace = evening();
        let mut computers: Vec<_> = (0..)
            .zip(profiles)
            .map(|(n, (known, posts))| Computer {
                id: Uuid::from_u128(n + 1),
                posts,
                known,
                opened: known,
                at: korea(18) + 3 * n as i64,
                doing: Doing::Begins,
            })
            .collect();
        while let Some(next) = computers
            .iter_mut()
            .min_by_key(|one| (one.at, one.chance()))
            && next.at < korea(18) + 5 * DAY
        {
            next.goes_on(&mut pace);
        }
        let done: Vec<_> = (computers.iter().zip(profiles))
            .map(|(one, (before, _))| one.opened - before)
            .collect();
        // A day has 125 posts for all of them, of which its eight hours allow about 118. The first
        // evening has only a part of its lists, and three lists of 700 known posts need more than a day's lists for one look at each.
        assert!(done.iter().sum::<usize>() >= 7 * 118 / 2, "{done:?}");
        assert!(done.iter().all(|posts| *posts >= 72), "{done:?}");
    }
}
