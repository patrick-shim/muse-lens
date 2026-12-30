//! What a program of the server is started with, before anything of it is believed.
use crate::{Error, Result};
use std::{collections::BTreeMap, ffi::OsString};

/// The settings among the environment. A name or value of another program may be anything.
pub fn environment(
    values: impl IntoIterator<Item = (OsString, OsString)>,
) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    for (key, value) in values {
        let key = match key.into_string() {
            Ok(key) => key,
            Err(key) if key.to_string_lossy().starts_with("MUSELENS_") => {
                return Err(Error::invalid("A configuration name is not valid UTF-8."));
            }
            Err(_) => continue,
        };
        if key.starts_with("MUSELENS_") {
            let value = value
                .into_string()
                .map_err(|_| Error::invalid("A configuration value is not valid UTF-8."))?;
            result.insert(key, value);
        }
    }
    Ok(result)
}

pub fn arguments(values: impl IntoIterator<Item = OsString>) -> Result<Vec<String>> {
    values
        .into_iter()
        .map(|value| {
            value
                .into_string()
                .map_err(|_| Error::invalid("A command argument is not valid UTF-8."))
        })
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn input_that_is_no_text_is_refused_only_when_it_is_ours() {
        let broken = |start: &str| OsString::from_vec([start.as_bytes(), &[0xff]].concat());
        let level = || OsString::from("MUSELENS_LOG_LEVEL");
        let kept = environment([
            (broken("UNRELATED_"), broken("")),
            (level(), OsString::from("info")),
        ])
        .unwrap();
        assert_eq!(
            kept.into_iter().collect::<Vec<_>>(),
            [("MUSELENS_LOG_LEVEL".to_owned(), "info".to_owned())]
        );
        assert!(environment([(broken("MUSELENS_"), OsString::from("value"))]).is_err());
        assert!(environment([(level(), broken("value"))]).is_err());
        assert!(arguments([broken("--healthcheck")]).is_err());
    }
}
