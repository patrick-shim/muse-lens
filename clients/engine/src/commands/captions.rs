//! What the app and its setup ask about the program that writes captions. One line comes back.
use muselens_client_engine::captions::caption_home;
use serde_json::json;
use std::{ffi::OsString, path::PathBuf};

enum Asked<'a> {
    Look(&'a str),
    Keep,
    Forget,
}

/// `caption-home <folder> look <address>` tells what is there to write captions with, where an
/// Ollama of this computer listens at that address, and `caption-home <folder> keep`
/// has the system start the program beside the app. With `forget` it no longer does.
#[tokio::main(flavor = "current_thread")]
pub async fn home(arguments: impl Iterator<Item = OsString>) -> i32 {
    let words: Vec<_> = arguments.collect();
    let (folder, asked) = match &words[..] {
        [folder, word, address] if word == "look" => match address.to_str() {
            Some(address) if muselens_core::computers::app_settings::here(address) => {
                (folder, Asked::Look(address))
            }
            _ => return 1,
        },
        [folder, word] if word == "keep" => (folder, Asked::Keep),
        [folder, word] if word == "forget" => (folder, Asked::Forget),
        _ => return 1,
    };
    let folder = PathBuf::from(folder);
    let answer = match asked {
        Asked::Look(ollama) => json!(caption_home::look(&folder, ollama).await),
        Asked::Keep => match caption_home::keep(&folder) {
            Ok(kept) => json!({ "kept": kept }),
            Err(error) => json!({ "kept": false, "why": error.to_string() }),
        },
        Asked::Forget => match caption_home::forget(&folder) {
            Ok(forgotten) => json!({ "forgotten": forgotten }),
            Err(error) => json!({ "forgotten": false, "why": error.to_string() }),
        },
    };
    println!("{answer}");
    0
}
