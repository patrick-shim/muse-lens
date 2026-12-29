//! What the app asks before it uses its data folder. Each answer is one line of JSON.
use muselens_client_engine::upkeep::former::{self, Computer};
use muselens_core::computers::app_folder::{self, AppFolder};
use serde::Serialize;
use serde_json::json;
use std::{
    ffi::OsString,
    io::{self, Write},
    path::Path,
};

/// `app-folder` tells which folder is in use, `app-folder move` moves the former one, and
/// `app-folder forget [keys]` removes what only the versions before needed.
/// `app-folder check [FOLDER]` tells whether the app can keep its data there.
pub fn run(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let first = arguments.next();
    if first.as_deref().is_some_and(|word| word == "check") {
        return check(arguments.next());
    }
    let words: Vec<_> = first
        .into_iter()
        .chain(arguments)
        .map(|word| word.into_string())
        .collect();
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
fn check(folder: Option<OsString>) -> i32 {
    let Some(folder) = folder
        .map(Into::into)
        .or_else(|| Some(AppFolder::of_this_computer()?.own))
    else {
        return 1;
    };
    let refused = app_folder::refused(Path::new(&folder)).map(|why| why.name());
    tell(&json!({"data": folder, "refused": refused}))
}
fn tell(answer: &impl Serialize) -> i32 {
    let line = serde_json::to_string(answer).unwrap_or_default();
    i32::from(writeln!(io::stdout(), "{line}").is_err())
}
