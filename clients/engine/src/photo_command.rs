//! `--try-photos`: judges photos that the server hands out, for the screen where the owner
//! draws the line. One request on stdin, one line for each step back. It ends early when the
//! app ends it, and the next one clears away what was left.
use muselens_client_engine::{photo_trial, strict_json};
use serde_json::{Value, json};
use std::io::{Read, Write};

const MAXIMUM: usize = 32_768;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
pub async fn run() -> i32 {
    if std::env::args().count() != 2 {
        return 1;
    }
    let mut bytes = Vec::new();
    let read = std::io::stdin()
        .take(MAXIMUM as u64 + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > MAXIMUM {
        return 1;
    }
    let Some(request) = strict_json::parse(&bytes, MAXIMUM)
        .ok()
        .and_then(|value| serde_json::from_value::<photo_trial::Request>(value).ok())
    else {
        return 1;
    };
    let mut tell = |line: Value| {
        // Nobody reads any more: the app is gone, and so is the reason to go on.
        if writeln!(std::io::stdout(), "{line}").is_err() {
            std::process::exit(1);
        }
    };
    let ended = photo_trial::run(&request, &mut tell).await;
    tell(json!({"type": "end", "why": ended.err()}));
    0
}
