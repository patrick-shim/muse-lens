//! Asks the person who sits at the terminal, also when the standard input is a script.
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, ErrorKind, Result, Write},
};

/// A second screen, as editors use it: what was on it is gone when it closes.
const ASIDE: &str = "\x1b[?1049h\x1b[H";
const BACK: &str = "\x1b[?1049l";

pub struct Person {
    says: BufReader<File>,
    sees: File,
}

impl Person {
    /// Nobody, when a clock or another program started this one.
    pub fn here() -> Option<Self> {
        let sees = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .ok()?;
        Some(Self {
            says: BufReader::new(sees.try_clone().ok()?),
            sees,
        })
    }
    pub fn tell(&mut self, text: &str) -> Result<()> {
        writeln!(self.sees, "{text}")
    }
    /// One line without the spaces around it.
    pub fn ask(&mut self, question: &str) -> Result<String> {
        write!(self.sees, "{question} ")?;
        self.sees.flush()?;
        let mut line = String::new();
        if self.says.read_line(&mut line)? == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        Ok(line.trim().to_owned())
    }
    /// Shows a secret and asks, and leaves nothing of it on the screen or above it.
    pub fn ask_aside(&mut self, secret: &str, question: &str) -> Result<String> {
        write!(self.sees, "{ASIDE}{secret}\n\n")?;
        let answer = self.ask(question);
        self.leave()?;
        answer
    }
    /// Back to the first screen, also after a program was stopped on the second.
    pub fn leave(&mut self) -> Result<()> {
        write!(self.sees, "{BACK}")?;
        self.sees.flush()
    }
}
