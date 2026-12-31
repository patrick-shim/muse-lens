//! One pace for whatever account of the owner an app is signed in with. Instagram may see that
//! they belong together, so what one of them does or meets counts for all.
use super::*;

/// What came to `base` in each of the `others`, which went on from it or never knew it.
fn added<K: Ord + Copy>(
    base: impl Fn(K) -> i64,
    others: impl Iterator<Item = (K, i64)>,
    into: &mut BTreeMap<K, i64>,
) {
    for (key, count) in others {
        *into.entry(key).or_insert_with(|| base(key)) += (count - base(key)).max(0);
    }
}
fn counted(base: Option<&Counted>, others: &[&Counted]) -> Counted {
    let mut sums: BTreeMap<i64, i64> = base.into_iter().flatten().copied().collect();
    let before = sums.clone();
    let before = |at| before.get(&at).copied().unwrap_or_default();
    for other in others {
        added(before, other.iter().copied(), &mut sums);
    }
    sums.into_iter().collect()
}
impl Day {
    /// The numbers that are simply counted.
    fn numbers(&mut self) -> [&mut i64; 6] {
        [
            &mut self.actions,
            &mut self.by_hand,
            &mut self.requests,
            &mut self.signs,
            &mut self.slow_downs,
            &mut self.lists,
        ]
    }
}
fn days(base: &[Day], others: &[LoginPace]) -> Vec<Day> {
    let mut sums: BTreeMap<i64, Day> = base.iter().map(|day| (day.day, day.clone())).collect();
    for day in others.iter().flat_map(|other| &other.days) {
        let empty = Day {
            day: day.day,
            ..Day::default()
        };
        let mut before = base
            .iter()
            .find(|known| known.day == day.day)
            .cloned()
            .unwrap_or_else(|| empty.clone());
        let sum = sums.entry(day.day).or_insert(empty);
        let mut now = day.clone();
        for ((sum, now), before) in sum
            .numbers()
            .into_iter()
            .zip(now.numbers())
            .zip(before.numbers())
        {
            *sum += (*now - *before).max(0);
        }
        let all = |hour: &Opened| hour.posts + hour.lists;
        if all(&day.busiest_hour) > all(&sum.busiest_hour) {
            sum.busiest_hour = day.busiest_hour;
        }
    }
    sums.into_values().collect()
}

impl LoginPace {
    /// The server's clock at the last question.
    pub fn seen_at(&self) -> i64 {
        self.seen_at
    }
    pub fn round(&self) -> i64 {
        self.round
    }
    /// Used so long ago that its limits say nothing about now. Only the owner ends a stop.
    pub fn is_old(&self, now: i64) -> bool {
        !self.stopped && self.seen_at + COUNTED_DAYS * DAY <= now
    }

    /// Everything that was opened counts once, and of the rests, waits and factors the strictest
    /// holds. `others` were counted apart: before there was one pace for all, when `base` is
    /// missing, or by an earlier server that went on from copies of it.
    pub fn together(mut base: Option<Self>, mut others: Vec<Self>, now: i64) -> Option<Self> {
        if others.is_empty() {
            return base;
        }
        // After the clock was set back the counts are moved as one, or their copies would no
        // longer be found in each other.
        let latest = others.iter().map(Self::seen_at).max().max(Some(now))?;
        let all = |of: fn(&Self) -> &Counted| {
            let others: Vec<_> = others.iter().map(of).collect();
            counted(base.as_ref().map(of), &others)
        };
        let mut opened = Self {
            seen_at: latest,
            actions: all(|pace| &pace.actions),
            lists: all(|pace| &pace.lists),
            ..Self::new(now)
        };
        opened.move_to(now);
        // What is over in one of them must not hide what lasts in another. Each is moved by as
        // much as it is ahead, so that a wait that began since then keeps its length.
        for pace in base.iter_mut().chain(&mut others) {
            pace.move_to(now);
        }
        let any = others.first()?;
        let most = |of: fn(&Self) -> i64| others.iter().map(of).max().unwrap_or_default();
        let (factor, floor) = (most(|pace| pace.factor), most(|pace| pace.floor));
        // The calm time belongs to what it lowers.
        let slowest = others.iter().filter(|pace| pace.factor == factor);
        let calm_seconds = slowest.map(|pace| pace.calm_seconds).min();
        let calmest = others.iter().filter(|pace| pace.floor == floor);
        let calm = calmest.min_by_key(|pace| pace.calm_days).unwrap_or(any);
        let mut computers = BTreeMap::new();
        for (id, computer) in base.iter().chain(&others).flat_map(|pace| &pace.computers) {
            let known: &mut Computer = computers.entry(*id).or_insert_with(|| computer.clone());
            if known.asked_at < computer.asked_at {
                *known = computer.clone();
            }
        }
        Some(Self {
            counted_from: None,
            of_chosen: Counted::new(),
            for_chosen: false,
            long_lists: LongLists::new(),
            developing: None,
            version: VERSION,
            seen_at: any.seen_at,
            actions: opened.actions,
            lists: opened.lists,
            speed: any.speed,
            hours: any.hours.clone(),
            work_started_at: others.iter().filter_map(|pace| pace.work_started_at).min(),
            last_action_at: others.iter().filter_map(|pace| pace.last_action_at).max(),
            factor,
            floor,
            change: most(|pace| pace.change),
            calm_seconds: calm_seconds.unwrap_or_default(),
            calm_days: calm.calm_days,
            calm_day_started_at: calm.calm_day_started_at,
            round: most(|pace| pace.round),
            resumes: others.iter().map(|pace| pace.resumes).max()?,
            // Without a 429 there is nothing to resume from.
            resumed: others.iter().all(|pace| pace.resumed || pace.round == 0),
            wait_until: others.iter().filter_map(|pace| pace.wait_until).max(),
            stopped: others.iter().any(|pace| pace.stopped),
            days: days(base.as_ref().map_or(&[], |pace| &pace.days), &others),
            computers,
        })
    }
}
