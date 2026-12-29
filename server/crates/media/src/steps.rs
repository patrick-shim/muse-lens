//! How long each step of a task took, for one line of the log.
use std::{
    fmt,
    time::{Duration, Instant},
};

pub(crate) struct Steps {
    started: Instant,
    last: Instant,
    done: Vec<(&'static str, Duration)>,
}
impl Steps {
    pub(crate) fn start() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last: now,
            done: Vec::new(),
        }
    }
    /// The step that ends now. It began when the one before it ended.
    pub(crate) fn done(&mut self, step: &'static str) {
        let now = Instant::now();
        self.done.push((step, now - self.last));
        self.last = now;
    }
    /// From the start until now, also what no step was named for.
    pub(crate) fn total_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}
/// `staged=3 inspect=41 write=210`, in milliseconds. The last one named is the last that was done.
impl fmt::Display for Steps {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, (step, took)) in self.done.iter().enumerate() {
            let space = if at == 0 { "" } else { " " };
            write!(to, "{space}{step}={}", took.as_millis())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_stand_in_their_order() {
        let mut steps = Steps::start();
        assert_eq!(steps.to_string(), "");
        steps.done("staged");
        std::thread::sleep(Duration::from_millis(20));
        steps.done("write");
        let text = steps.to_string();
        let write = text.strip_prefix("staged=0 write=").unwrap();
        assert!((20..=steps.total_ms()).contains(&write.parse().unwrap()));
    }
}
