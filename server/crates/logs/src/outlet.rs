//! The way out: a queue of bounded size and one thread that writes. Whoever logs never waits
//! for a pipe that nobody reads or a disk that is full. What does not fit is counted and told.
use crate::{kept::Kept, read::Level};
use std::{
    io::Write,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

const QUEUED: usize = 4096;
/// Batches of the apps that may wait, a quarter of a megabyte each. The queue stays free for
/// what the server says itself.
const FORWARDED: usize = 16;
const PATIENCE: Duration = Duration::from_secs(1);

enum Message {
    Line(Level, String),
    /// For standard output alone.
    Forwarded(Vec<String>),
    /// Answered when everything before it is written.
    Reached(SyncSender<()>),
}

/// Where lines go.
pub type Place = Box<dyn Write + Send>;

pub(crate) struct Outlet {
    queue: SyncSender<Message>,
    lost: &'static AtomicU64,
    forwarded: &'static AtomicUsize,
}

impl Outlet {
    /// Everything goes `to` the first and to the file of this computer. When all `arrives` in the
    /// central log, the file gets only what is important.
    /// `gap` makes the line that tells how many are missing.
    pub(crate) fn open(
        to: Place,
        file: Option<Place>,
        arrives: bool,
        gap: impl Fn(u64) -> String + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::with_room(QUEUED, to, file, arrives, gap)
    }
    fn with_room(
        room: usize,
        to: Place,
        file: Option<Place>,
        arrives: bool,
        gap: impl Fn(u64) -> String + Send + 'static,
    ) -> std::io::Result<Self> {
        let (queue, waiting) = sync_channel(room);
        // One for each program, which logs until it ends.
        let lost: &'static AtomicU64 = Box::leak(Box::default());
        let forwarded: &'static AtomicUsize = Box::leak(Box::default());
        std::thread::Builder::new()
            .name("logs".into())
            .spawn(move || {
                let file = file.map(|file| Kept::new(file, arrives));
                write_all(&waiting, to, file, lost, forwarded, gap);
            })?;
        Ok(Self {
            queue,
            lost,
            forwarded,
        })
    }
    pub(crate) fn send(&self, level: Level, line: String) {
        if self.queue.try_send(Message::Line(level, line)).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
    /// All of them or, when too many wait, none.
    pub(crate) fn forward(&self, lines: Vec<String>) -> bool {
        let room = |waiting: usize| (waiting < FORWARDED).then_some(waiting + 1);
        let order = Ordering::Relaxed;
        if self.forwarded.fetch_update(order, order, room).is_err() {
            return false;
        }
        let taken = self.queue.try_send(Message::Forwarded(lines)).is_ok();
        if !taken {
            self.forwarded.fetch_sub(1, order);
        }
        taken
    }
    /// Waits a little until what was logged is written, for a program that ends.
    pub(crate) fn finish(&self) {
        let (reached, written) = sync_channel(1);
        let until = Instant::now() + PATIENCE;
        // A full queue has room again as soon as somebody reads.
        while self
            .queue
            .try_send(Message::Reached(reached.clone()))
            .is_err()
        {
            if Instant::now() > until {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = written.recv_timeout(PATIENCE);
    }
}

fn write_all(
    waiting: &Receiver<Message>,
    mut to: Place,
    mut file: Option<Kept<Place>>,
    lost: &AtomicU64,
    forwarded: &AtomicUsize,
    gap: impl Fn(u64) -> String,
) {
    let mut say = |lines: &[String]| {
        let mut lines = lines.iter();
        let _ = lines
            .try_for_each(|line| to.write_all(line.as_bytes()))
            .and_then(|()| to.flush());
    };
    // One that cannot be written does not keep the line from the other.
    let mut keep = |level, line: &str| {
        let _ = file.as_mut().map(|file| file.write(level, line));
    };
    loop {
        let message = waiting.recv_timeout(PATIENCE);
        let missing = lost.swap(0, Ordering::Relaxed);
        if missing > 0 {
            let line = gap(missing);
            keep(Level::Warn, &line);
            say(&[line]);
        }
        match message {
            Ok(Message::Line(level, line)) => {
                keep(level, &line);
                say(&[line]);
            }
            Ok(Message::Forwarded(lines)) => {
                say(&lines);
                forwarded.fetch_sub(1, Ordering::Relaxed);
            }
            Ok(Message::Reached(reached)) => drop(reached.try_send(())),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    /// A place that takes nothing while the test holds it.
    #[derive(Clone, Default)]
    struct Held(Arc<Mutex<String>>);
    impl Write for Held {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            self.0.lock().unwrap().push_str(&text);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::StorageFull.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn nobody_waits_for_a_place_that_takes_nothing() {
        let held = Held::default();
        let outlet = Outlet::with_room(
            10,
            Box::new(Broken),
            Some(Box::new(held.clone())),
            true,
            |lines| format!("{lines} lost\n"),
        )
        .unwrap();
        let stuck = held.0.lock().unwrap();
        let began = Instant::now();
        for number in 0..1000 {
            outlet.send(Level::Warn, format!("{number}\n"));
        }
        assert!(began.elapsed() < Duration::from_secs(1));
        drop(stuck);
        outlet.finish();
        outlet.send(Level::Warn, "last\n".into());
        outlet.finish();
        let told = held.0.lock().unwrap().clone();
        let lines: Vec<&str> = told.lines().collect();
        let lost: usize = lines
            .iter()
            .filter_map(|line| line.strip_suffix(" lost")?.parse::<usize>().ok())
            .sum();
        let written = lines.iter().filter(|line| !line.ends_with("lost")).count();
        assert!(lost > 0, "{told}");
        assert_eq!(lost + written, 1001);
        assert!(told.contains("last\n"));
    }

    #[test]
    fn what_the_apps_say_stays_in_no_file_and_never_piles_up() {
        let (first, second) = (Held::default(), Held::default());
        let outlet = Outlet::open(
            Box::new(first.clone()),
            Some(Box::new(second.clone())),
            true,
            |_| String::new(),
        )
        .unwrap();
        let batch = || vec!["one\n".to_owned(), "two\n".to_owned()];
        assert!(outlet.forward(batch()));
        outlet.send(Level::Error, "own\n".into());
        outlet.finish();
        assert_eq!(*first.0.lock().unwrap(), "one\ntwo\nown\n");
        assert_eq!(*second.0.lock().unwrap(), "own\n");
        let stuck = first.0.lock().unwrap();
        let taken = (0..100).filter(|_| outlet.forward(batch())).count();
        assert_eq!(taken, FORWARDED);
        drop(stuck);
        outlet.finish();
        assert!(outlet.forward(batch()));
    }
}
