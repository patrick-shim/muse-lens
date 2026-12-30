//! What the commands of the server and of the app ask and tell alike.
pub(crate) mod checks;
pub(crate) mod hours;
pub(crate) mod licenses;
pub(crate) mod logs;
pub(crate) mod orders;
pub(crate) mod profiles;
pub(crate) mod show;
pub(crate) mod speed;
pub(crate) mod time;

/// The name of a computer, as the fields of the screens take it.
pub(crate) fn computer_name(name: &str) -> Result<String, String> {
    if (1..=64).contains(&name.encode_utf16().count()) {
        Ok(name.to_owned())
    } else {
        Err(muselens_language::say!("a name has 1 to 64 characters").into())
    }
}
