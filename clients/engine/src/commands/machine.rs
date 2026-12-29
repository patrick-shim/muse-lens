//! `machine <folder>`: how busy this computer is, one line every two seconds until stdin ends,
//! which it does with the app. `--once` tells it once. `--window <handle>` stops measuring
//! while other windows hide that one, and tells so.
use muselens_client_engine::upkeep::machine::{Machine, Reading};
use serde::Serialize;
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::PathBuf,
    sync::mpsc::{RecvTimeoutError, channel},
    time::Duration,
};

const EVERY: Duration = Duration::from_secs(2);

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    Machine(Reading),
    Covered,
}

/// False when nobody reads any more.
fn tell(line: &Line) -> bool {
    let words = serde_json::to_string(line).expect("numbers only");
    let mut output = std::io::stdout().lock();
    writeln!(output, "{words}")
        .and_then(|()| output.flush())
        .is_ok()
}

pub fn run(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let Some(folder) = arguments.next().map(PathBuf::from) else {
        return 1;
    };
    let option = arguments.next();
    let window = match option.as_ref().and_then(|option| option.to_str()) {
        None => None,
        Some("--once") => {
            let mut machine = Machine::new(&folder);
            std::thread::sleep(Machine::SHORTEST.max(Duration::from_secs(1)));
            return i32::from(!tell(&Line::Machine(machine.look())));
        }
        Some("--window") => {
            let handle = arguments.next();
            match handle.and_then(|handle| handle.to_str()?.parse::<u64>().ok()) {
                Some(handle) => Some(handle),
                None => return 1,
            }
        }
        Some(_) => return 1,
    };
    let (ended, end) = channel::<()>();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        drop(ended);
    });
    // The first line comes soon, the others at their pace.
    let mut wait = Machine::SHORTEST;
    let mut machine = Some(Machine::new(&folder));
    loop {
        if end.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
            return 0;
        }
        wait = EVERY;
        if window.is_some_and(Machine::covered) {
            if machine.take().is_some() && !tell(&Line::Covered) {
                return 0;
            }
            continue;
        }
        let Some(machine) = &mut machine else {
            machine = Some(Machine::new(&folder));
            wait = Machine::SHORTEST;
            continue;
        };
        if !tell(&Line::Machine(machine.look())) {
            return 0;
        }
    }
}
