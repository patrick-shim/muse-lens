//! What the app asks before it uses its data folder.
use muselens_core::computers::app_folder;
use serde_json::json;
use std::{
    ffi::OsString,
    io::{self, Write},
    path::Path,
};

/// `app-folder check [FOLDER]` tells whether the app can keep its data there, in one line of
/// JSON. Without a folder it is about the one of the installed app.
pub fn run(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    if arguments.next().is_none_or(|word| word != "check") {
        return 1;
    }
    let folder = arguments.next().map(Into::into);
    let Some(folder) = folder.or_else(app_folder::installed) else {
        return 1;
    };
    let refused = app_folder::refused(Path::new(&folder)).map(|why| why.name());
    let answer = json!({"data": folder, "refused": refused});
    i32::from(writeln!(io::stdout(), "{answer}").is_err())
}
