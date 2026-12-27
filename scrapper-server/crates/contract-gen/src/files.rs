//! The committed output. The directory belongs to the generator alone.
use std::{collections::BTreeMap, fs, io, path::Path};

fn present(directory: &Path) -> io::Result<Vec<String>> {
    match fs::read_dir(directory) {
        Ok(entries) => entries
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            // macOS and the NAS add their own files to a directory.
            .filter(|name: &io::Result<String>| {
                !matches!(name, Ok(name) if name.starts_with(['.', '@']))
            })
            .collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Names of the files that are missing, different or left over, in order.
pub fn check(directory: &Path, files: &BTreeMap<String, String>) -> io::Result<Vec<String>> {
    let mut outdated = Vec::new();
    for (name, content) in files {
        match fs::read(directory.join(name)) {
            // A checkout on Windows may end lines differently.
            Ok(found) if String::from_utf8_lossy(&found).replace("\r\n", "\n") == *content => {}
            Ok(_) => outdated.push(name.clone()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => outdated.push(name.clone()),
            Err(error) => return Err(error),
        }
    }
    outdated.extend(
        present(directory)?
            .into_iter()
            .filter(|name| !files.contains_key(name)),
    );
    outdated.sort();
    Ok(outdated)
}

/// Make the directory contain exactly these files.
pub fn write(directory: &Path, files: &BTreeMap<String, String>) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    for name in present(directory)? {
        if !files.contains_key(&name) {
            fs::remove_file(directory.join(name))?;
        }
    }
    for (name, content) in files {
        fs::write(directory.join(name), content)?;
    }
    Ok(())
}

pub fn outdated_message(outdated: &[String]) -> String {
    format!(
        "Generated contract files are not up to date: {}. Run `cargo run --locked -p scrapper-contract-gen` in scrapper-server and commit the result.",
        outdated.join(", ")
    )
}
