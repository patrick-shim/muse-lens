//! What the app asks before it uses its data folder. Each answer is one line of JSON.
use scrapper_client_engine::former::{self, Computer};
use scrapper_core::app_folder::AppFolder;
use serde::Serialize;
use std::{
    ffi::OsString,
    io::{self, Write},
};

/// `app-folder` tells which folder is in use, `app-folder move` moves the former one, and
/// `app-folder forget [keys]` removes what only the versions before needed.
pub fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let words: Vec<_> = arguments.map(|word| word.into_string()).collect();
    let words: Vec<_> = words.iter().flatten().map(String::as_str).collect();
    let (Some(folder), Some(computer)) = (AppFolder::of_this_computer(), Computer::this()) else {
        return 1;
    };
    match words[..] {
        [] => tell(&former::look(&folder, &computer)),
        ["move"] => tell(&former::go(&folder, &computer)),
        ["forget"] => tell(&former::forget(&folder, &computer, false)),
        ["forget", "keys"] => tell(&former::forget(&folder, &computer, true)),
        _ => 1,
    }
}
fn tell(answer: &impl Serialize) -> i32 {
    let line = serde_json::to_string(answer).unwrap_or_default();
    i32::from(writeln!(io::stdout(), "{line}").is_err())
}
