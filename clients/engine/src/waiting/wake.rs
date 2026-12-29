//! Sleep of the computer: how it is noticed, and time limits that stand still during it.
//!
//! Sleep is no error. A limit counts only the time the computer was awake, and a failure
//! that sleep explains uses up no attempt. A lease is the exception: the server counts its
//! time on the wall clock, so [`now`] does as well.
use crate::{
    base::error::{Error, Kind},
    platform::{Current, Platform},
};
use chrono::{DateTime, TimeDelta, Utc};
use muselens_core::base::retry::{Backoff, doubled};
use std::{
    cmp::Ordering,
    future::Future,
    ops::{Add, AddAssign},
    pin::pin,
    time::Duration,
};
use tokio::time;

/// The wall clock ran this much further than the clock that stops during sleep.
const JUMP: Duration = Duration::from_secs(30);
/// The system's own signal may come after the jump was already seen.
const SAME_SLEEP: Duration = Duration::from_secs(60);
/// So long after the server answered again, a failure may still come from the sleep.
const SETTLING: Duration = Duration::from_secs(5 * 60);
/// Smaller differences between two clocks are their precision.
const PRECISION: Duration = Duration::from_secs(1);
/// An answer tells the time in whole seconds and was on its way. Less than this is no difference.
const OFF: TimeDelta = TimeDelta::seconds(5);

/// The clock of the server, for times that it counts. The one of this computer can be minutes or
/// a day off, and then every lease would seem to be over.
pub(crate) fn now() -> DateTime<Utc> {
    with(|clock| wall() + clock.off)
}
/// The clock of this computer.
fn wall() -> DateTime<Utc> {
    #[cfg(test)]
    return testing::now();
    #[cfg(not(test))]
    Utc::now()
}

/// A moment on a clock that stops while the computer sleeps.
///
/// The clock of the standard library already does this on macOS and Linux. On Windows it
/// can keep running, so the time it ran during sleep is taken off.
#[derive(Clone, Copy, Debug)]
pub struct Instant {
    steady: time::Instant,
    slept: Duration,
}
impl Instant {
    pub fn now() -> Self {
        with(Clock::instant)
    }
    pub fn elapsed(self) -> Duration {
        Self::now().saturating_duration_since(self)
    }
    pub fn saturating_duration_since(self, earlier: Self) -> Duration {
        (self.steady + earlier.slept).saturating_duration_since(earlier.steady + self.slept)
    }
}
impl Add<Duration> for Instant {
    type Output = Self;
    fn add(self, time: Duration) -> Self {
        Self {
            steady: self.steady + time,
            ..self
        }
    }
}
impl AddAssign<Duration> for Instant {
    fn add_assign(&mut self, time: Duration) {
        self.steady += time;
    }
}
impl PartialEq for Instant {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Instant {}
impl PartialOrd for Instant {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Instant {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.steady + other.slept).cmp(&(other.steady + self.slept))
    }
}

#[derive(Debug)]
pub struct Elapsed;
/// Like the one of tokio, but time asleep does not count.
pub async fn timeout_at<F: Future>(end: Instant, work: F) -> Result<F::Output, Elapsed> {
    let mut work = pin!(work);
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match time::timeout(left, &mut work).await {
            Ok(output) => return Ok(output),
            Err(_) if Instant::now() < end => {}
            Err(_) => return Err(Elapsed),
        }
    }
}

/// Which sleep was the last one. Compared later with [`since`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark(u64);
enum Server {
    /// The last sleep is long over.
    Settled,
    /// No answer since the last sleep.
    Away,
    Answered(Instant),
}
struct Clock {
    /// Last look at the clock of tokio and at the one that stops during sleep.
    counted: Option<(time::Instant, Duration)>,
    /// How long the first one ran during sleep.
    slept: Duration,
    seen: Option<(Instant, DateTime<Utc>)>,
    sleeps: u64,
    /// When the last sleep was noticed.
    woke: Option<DateTime<Utc>>,
    server: Server,
    /// How far the clock of the server is ahead of the one here.
    off: TimeDelta,
    /// The owner knows of it.
    told: bool,
}
impl Clock {
    const fn new() -> Self {
        Self {
            counted: None,
            slept: Duration::ZERO,
            seen: None,
            sleeps: 0,
            woke: None,
            server: Server::Settled,
            off: TimeDelta::zero(),
            told: true,
        }
    }
    fn instant(&mut self) -> Instant {
        let steady = time::Instant::now();
        if let Some(awake) = awake() {
            if let Some((before, counted)) = self.counted {
                let extra = steady
                    .saturating_duration_since(before)
                    .saturating_sub(awake.saturating_sub(counted));
                if extra > PRECISION {
                    self.slept += extra;
                }
            }
            self.counted = Some((steady, awake));
        }
        Instant {
            steady,
            slept: self.slept,
        }
    }
    fn look(&mut self) {
        let (instant, wall) = (self.instant(), wall());
        if let Some((before, then)) = self.seen.replace((instant, wall))
            && let Ok(ran) = (wall - then).to_std()
            && ran >= instant.saturating_duration_since(before) + JUMP
        {
            self.wake();
        }
    }
    fn wake(&mut self) {
        self.sleeps += 1;
        self.woke = Some(wall());
        self.server = Server::Away;
    }
}
fn awake() -> Option<Duration> {
    #[cfg(test)]
    if let Some(awake) = testing::awake() {
        return Some(awake);
    }
    Current::awake()
}

#[cfg(not(test))]
fn with<T>(work: impl FnOnce(&mut Clock) -> T) -> T {
    static CLOCK: std::sync::Mutex<Clock> = std::sync::Mutex::new(Clock::new());
    work(
        &mut CLOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}
/// One computer for each test.
#[cfg(test)]
fn with<T>(work: impl FnOnce(&mut Clock) -> T) -> T {
    thread_local!(static CLOCK: std::cell::RefCell<Clock> = const { std::cell::RefCell::new(Clock::new()) });
    CLOCK.with_borrow_mut(work)
}

pub(crate) fn mark() -> Mark {
    with(|clock| {
        clock.look();
        Mark(clock.sleeps)
    })
}
/// Whether the computer slept after this mark.
pub(crate) fn since(mark: Mark) -> bool {
    self::mark() != mark
}
/// The system says that the computer woke at this time. This also notices a short sleep.
/// The signal may be read late, so a sleep that was noticed since then is the same one.
pub(crate) fn signal(at: DateTime<Utc>) {
    with(|clock| {
        clock.look();
        if clock
            .woke
            .is_none_or(|woke| (at - woke).to_std().is_ok_and(|later| later >= SAME_SLEEP))
        {
            clock.wake();
        }
    });
}
/// The server answered a request that was sent after this mark, at this time of its own.
pub(crate) fn answered(sent: Mark, at: Option<DateTime<Utc>>) {
    with(|clock| {
        clock.look();
        if let Some(at) = at {
            let off = at + PRECISION - wall();
            let before = std::mem::replace(
                &mut clock.off,
                if off.abs() < OFF {
                    TimeDelta::zero()
                } else {
                    off
                },
            );
            if (clock.off - before).abs() >= OFF {
                clock.told = false;
            }
        }
        if matches!(clock.server, Server::Away) && Mark(clock.sleeps) == sent {
            clock.server = Server::Answered(clock.instant());
        }
    });
}
/// How many minutes the clock of this computer is wrong, once for each time that this changed.
pub(crate) fn off() -> Option<u64> {
    with(|clock| {
        let minutes = clock.off.num_minutes().unsigned_abs();
        (!std::mem::replace(&mut clock.told, true) && minutes > 0).then_some(minutes)
    })
}
/// Awake again, but the server has not answered yet.
pub(crate) fn away() -> bool {
    with(|clock| {
        clock.look();
        matches!(clock.server, Server::Away)
    })
}
/// Whether a failure now may still come from the last sleep.
pub(crate) fn recent() -> bool {
    with(|clock| {
        clock.look();
        match clock.server {
            Server::Settled => false,
            Server::Away => true,
            Server::Answered(at) => {
                let recent = clock.instant().saturating_duration_since(at) < SETTLING;
                if !recent {
                    clock.server = Server::Settled;
                }
                recent
            }
        }
    })
}
/// Whether sleep explains that an attempt which began at this mark got no answer.
pub(crate) fn explains(mark: Mark, error: &Error) -> bool {
    since(mark) || (matches!(error.kind, Kind::Transport | Kind::Service) && recent())
}

/// The waits between two attempts after a sleep: 2 seconds, doubling to 60.
pub(crate) struct Pauses(Backoff);
impl Pauses {
    pub(crate) fn new() -> Self {
        Self(Backoff::new(
            Duration::from_secs(2),
            Duration::from_secs(60),
        ))
    }
    pub(crate) fn next(&mut self) -> f64 {
        self.0.next_delay().as_secs_f64()
    }
}

/// Seconds to wait before a request is tried again, which had failed `before` times already
/// when it failed now. The first and the longest wait come from the settings of the job.
pub(crate) fn retry_after(first: f64, longest: f64, before: u32) -> f64 {
    let seconds = |value| Duration::try_from_secs_f64(value).unwrap_or(Duration::MAX);
    doubled(seconds(first), seconds(longest), before).as_secs_f64()
}

/// A computer that sleeps when the test says so.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::cell::{Cell, RefCell};
    use tokio::task::JoinHandle;
    thread_local! {
        static AHEAD: Cell<Duration> = const { Cell::new(Duration::ZERO) };
        static TELLS: Cell<bool> = const { Cell::new(false) };
        /// Set where the clock of tokio runs during sleep: since when, and how long it did.
        static RAN: Cell<Option<(time::Instant, Duration)>> = const { Cell::new(None) };
        /// Since when the time of this test counts its turns, on both clocks.
        static COUNTED: Cell<Option<(time::Instant, DateTime<Utc>)>> = const { Cell::new(None) };
        static COUNTS: RefCell<Option<JoinHandle<()>>> = const { RefCell::new(None) };
    }
    /// The clock of this computer is ahead, and the server tells its own time.
    #[cfg(unix)]
    pub(crate) fn set_wrong(time: Duration) {
        AHEAD.set(time);
        TELLS.set(true);
    }
    /// What the server says about the time with each answer.
    pub(crate) fn told() -> Option<DateTime<Utc>> {
        TELLS.get().then(|| now() - AHEAD.get())
    }
    pub(super) fn now() -> DateTime<Utc> {
        COUNTED
            .get()
            .map_or_else(Utc::now, |(start, wall)| wall + start.elapsed())
            + AHEAD.get()
    }
    pub(super) fn awake() -> Option<Duration> {
        match (RAN.get(), COUNTED.get()) {
            (Some((start, slept)), _) => Some(start.elapsed().saturating_sub(slept)),
            (None, Some((start, _))) => Some(start.elapsed()),
            (None, None) => None,
        }
    }
    /// From now on time goes by with the work of this test and not with the computer: a little
    /// each time that everything ready had its turn and every pipe and connection was looked at.
    /// So a limit of milliseconds holds on a busy computer too, and waiting costs next to nothing.
    ///
    /// The paused clock of tokio alone would jump to the next limit while an answer is still
    /// on its way through a pipe.
    #[cfg(unix)]
    pub(crate) fn count_turns() {
        const TURN: Duration = Duration::from_micros(50);
        COUNTS.with_borrow_mut(|counts| {
            // It ends with the runtime of its test.
            if counts.as_ref().is_some_and(|task| !task.is_finished()) {
                return;
            }
            time::pause();
            COUNTED.set(Some((time::Instant::now(), Utc::now())));
            *counts = Some(tokio::spawn(async {
                loop {
                    time::advance(TURN).await;
                }
            }));
        });
    }
    /// macOS and Linux: only the wall clock goes on.
    pub(crate) fn sleep(time: Duration) {
        with(Clock::look);
        AHEAD.set(AHEAD.get() + time);
    }
    /// Windows: the clock of tokio runs too. Needs paused time.
    pub(crate) async fn sleep_with_running_clock(time: Duration) {
        let (start, slept) = RAN
            .get()
            .unwrap_or_else(|| (time::Instant::now(), Duration::ZERO));
        RAN.set(Some((start, slept)));
        with(Clock::look);
        RAN.set(Some((start, slept + time)));
        AHEAD.set(AHEAD.get() + time);
        time::advance(time).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const JUMPS: [Duration; 3] = [
        Duration::from_secs(60),
        Duration::from_secs(600),
        Duration::from_secs(36_000),
    ];

    #[test]
    fn the_time_of_the_server_counts_where_the_clock_here_is_wrong() {
        let wrong = |now: DateTime<Utc>| (now - Utc::now()).abs() > TimeDelta::seconds(3);
        let day = TimeDelta::days(1);
        for off in [day, -day, TimeDelta::minutes(3)] {
            answered(mark(), Some(Utc::now() + off));
            assert!(!wrong(now() - off), "{off}");
            assert!(super::off().is_some() && super::off().is_none());
        }
        // It was put right. A second is no difference, and nothing of this is a sleep.
        answered(mark(), Some(Utc::now() - PRECISION * 2));
        assert_eq!(with(|clock| clock.off), TimeDelta::zero());
        assert_eq!(super::off(), None);
        assert!(!recent());
    }
    #[test]
    fn a_wall_clock_that_ran_thirty_seconds_further_is_a_sleep() {
        let before = mark();
        testing::sleep(Duration::from_secs(29));
        assert!(!since(before) && !recent());
        for jump in JUMPS.into_iter().chain([JUMP + PRECISION]) {
            let before = mark();
            let end = Instant::now() + Duration::from_secs(25);
            testing::sleep(jump);
            assert!(since(before) && away() && recent());
            assert!(end.saturating_duration_since(Instant::now()) > Duration::from_secs(5));
        }
    }
    #[tokio::test(start_paused = true)]
    async fn limits_stand_still_on_a_clock_that_runs_during_sleep() {
        testing::sleep_with_running_clock(Duration::ZERO).await;
        for jump in JUMPS {
            let before = mark();
            let started = Instant::now();
            let end = started + Duration::from_secs(20);
            let work = tokio::spawn(timeout_at(end, std::future::pending::<()>()));
            time::sleep(Duration::from_secs(5)).await;
            assert!(!since(before));
            testing::sleep_with_running_clock(jump).await;
            assert!(since(before));
            assert_eq!(started.elapsed(), Duration::from_secs(5));
            assert!(Instant::now() < end);
            assert!(work.await.unwrap().is_err());
            assert!(started.elapsed() >= Duration::from_secs(20));
            assert!(started.elapsed() < Duration::from_secs(22));
        }
    }
    #[tokio::test(start_paused = true)]
    async fn the_signal_counts_one_sleep_once_and_also_a_short_one() {
        testing::sleep_with_running_clock(Duration::ZERO).await;
        let before = mark();
        signal(now());
        assert!(since(before) && away());
        let noticed = mark();
        signal(now());
        assert!(!since(noticed));
        signal(now() + SAME_SLEEP + PRECISION);
        assert!(since(noticed));
        let noticed = mark();
        testing::sleep(JUMPS[0]);
        assert!(since(noticed));
        let (noticed, woke) = (mark(), now());
        signal(woke);
        assert!(!since(noticed));
        // Read only after minutes of work, it still means the same sleep.
        time::advance(SAME_SLEEP * 5).await;
        signal(woke);
        assert!(!since(noticed));
    }
    #[tokio::test(start_paused = true)]
    async fn failures_count_again_some_time_after_the_server_answered() {
        // Paused time would look like a sleep to the real clock of Windows.
        testing::sleep_with_running_clock(Duration::ZERO).await;
        let sent = mark();
        testing::sleep(JUMPS[1]);
        // An answer to a question from before the sleep says nothing about the network now.
        answered(sent, None);
        assert!(away());
        time::advance(SETTLING * 10).await;
        assert!(recent());
        answered(mark(), None);
        assert!(!away() && recent());
        let during = mark();
        assert!(explains(during, &Error::new(Kind::Transport)));
        assert!(!explains(during, &Error::new(Kind::Download)));
        time::advance(SETTLING).await;
        assert!(!recent() && !explains(during, &Error::new(Kind::Transport)));
    }
    #[test]
    fn the_server_is_asked_after_two_seconds_doubling_to_sixty() {
        let mut pauses = Pauses::new();
        let asked: Vec<_> = (0..8).map(|_| pauses.next()).collect();
        assert_eq!(asked, [2.0, 4.0, 8.0, 16.0, 32.0, 60.0, 60.0, 60.0]);
        let again: Vec<_> = (0..4).map(|n| retry_after(0.25, 1.0, n)).collect();
        assert_eq!(again, [0.25, 0.5, 1.0, 1.0]);
        assert_eq!(retry_after(0.0, 0.0, 40), 0.0);
    }
}
