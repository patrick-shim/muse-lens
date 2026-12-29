//! What stays on this computer. Once the lines are known to arrive in the central log these are
//! warnings, errors, and what came just before an error. Until then it is everything.
use crate::read::Level;
use std::{
    collections::VecDeque,
    io::{self, Write},
};

/// Enough to see what a program did before it failed, and never more than 1.4 MB of memory.
const BEFORE: usize = 200;

pub(crate) struct Kept<W> {
    to: W,
    /// The central log has every line, too.
    arrives: bool,
    /// The last lines that were not written, as nothing had failed yet.
    before: VecDeque<String>,
}

impl<W: Write> Kept<W> {
    pub(crate) fn new(to: W, arrives: bool) -> Self {
        Self {
            to,
            arrives,
            before: VecDeque::with_capacity(BEFORE),
        }
    }
    /// The lines before an error come after the warnings among them. Whoever reads goes by time.
    pub(crate) fn write(&mut self, level: Level, line: &str) -> io::Result<()> {
        if self.arrives && level < Level::Warn {
            if self.before.len() == BEFORE {
                self.before.pop_front();
            }
            self.before.push_back(line.to_owned());
            return Ok(());
        }
        // Each line is tried, as the file counts what it could not take.
        let mut written = Ok(());
        if level == Level::Error {
            for earlier in self.before.drain(..) {
                written = written.and(self.to.write_all(earlier.as_bytes()));
            }
        }
        written
            .and(self.to.write_all(line.as_bytes()))
            .and_then(|()| self.to.flush())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_stays_alone_and_an_error_brings_what_led_to_it() {
        let mut kept = Kept::new(Vec::new(), true);
        for number in 0..BEFORE + 5 {
            kept.write(Level::Info, &format!("{number}\n")).unwrap();
        }
        kept.write(Level::Warn, "slow\n").unwrap();
        assert_eq!(kept.to, b"slow\n");
        kept.write(Level::Debug, "last\n").unwrap();
        kept.write(Level::Error, "failed\n").unwrap();
        let said = String::from_utf8(kept.to.clone()).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 1 + BEFORE + 1);
        assert_eq!(lines[..2], ["slow", "6"]);
        assert_eq!(lines[BEFORE..], ["last", "failed"]);
        kept.write(Level::Error, "again\n").unwrap();
        assert!(kept.to.ends_with(b"failed\nagain\n"));
    }

    #[test]
    fn everything_stays_while_nobody_knows_that_it_arrives() {
        let mut kept = Kept::new(Vec::new(), false);
        kept.write(Level::Info, "usual\n").unwrap();
        kept.write(Level::Error, "failed\n").unwrap();
        assert_eq!(kept.to, b"usual\nfailed\n");
    }
}
