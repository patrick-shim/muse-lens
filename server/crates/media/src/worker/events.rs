//! The one line that tells why the program ended, and what it was started with.
use super::*;

pub(super) const SERVICE: &str = "muselens-worker";

pub fn invalid_command_event() -> String {
    muselens_logs::Origin::here(SERVICE).failure("invalid_command")
}
pub fn runtime_failure_event(error: &Error) -> String {
    muselens_logs::Origin::here(SERVICE).failure(&error.code)
}
pub fn command_arguments(values: impl IntoIterator<Item = OsString>) -> Result<Vec<String>> {
    values
        .into_iter()
        .map(|value| {
            value
                .into_string()
                .map_err(|_| Error::invalid("A worker command argument is not valid UTF-8."))
        })
        .collect()
}
pub(super) fn worker_environment(
    values: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for (key, value) in values {
        let key = match key.into_string() {
            Ok(key) => key,
            Err(key) if key.to_string_lossy().starts_with("MUSELENS_") => {
                return Err(Error::invalid(
                    "A worker configuration name is not valid UTF-8.",
                ));
            }
            Err(_) => continue,
        };
        if key.starts_with("MUSELENS_") {
            let value = value
                .into_string()
                .map_err(|_| Error::invalid("A worker configuration value is not valid UTF-8."))?;
            result.insert(key, value);
        }
    }
    Ok(result)
}
