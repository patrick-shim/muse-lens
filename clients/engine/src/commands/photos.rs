//! `--try-photos`: judges photos that the server hands out, for the screen where the owner
//! draws the line. One request on stdin, one line for each step back. It ends early when the
//! app ends it, and the next one clears away what was left.
use muselens_client_engine::{base::strict_json, photos::photo_trial};
use serde_json::{Value, json};
use std::io::Write;

const MAXIMUM: usize = 32_768;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
pub async fn run() -> i32 {
    if std::env::args().count() != 2 {
        return 1;
    }
    let Some(request) = strict_json::asked::<photo_trial::Request>(MAXIMUM) else {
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
