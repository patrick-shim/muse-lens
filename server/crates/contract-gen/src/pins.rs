//! The manifest that pins the contracts written by hand. The server's program compares it with
//! the files, and a client knows the server's version of the contract by it.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};

const MANIFEST: &str = "manifest.json";

/// The manifest as it is and as the files beside it want it.
fn compared(directory: &Path) -> Result<(String, String), String> {
    let read = |name: &str| {
        fs::read(directory.join(name)).map_err(|error| format!("contracts/{name}: {error}"))
    };
    let present = String::from_utf8(read(MANIFEST)?).map_err(|error| error.to_string())?;
    let parsed: serde_json::Value =
        serde_json::from_str(&present).map_err(|error| error.to_string())?;
    let files: BTreeMap<String, String> =
        serde_json::from_value(parsed["files"].clone()).map_err(|error| error.to_string())?;
    let mut right = present.clone();
    for (name, pinned) in &files {
        let sum: String = Sha256::digest(read(name)?)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        right = right.replace(
            &format!("\"{name}\": \"{pinned}\""),
            &format!("\"{name}\": \"{sum}\""),
        );
    }
    Ok((present, right))
}

pub fn check_pins(directory: &Path) -> Result<(), String> {
    let (present, right) = compared(directory)?;
    if present == right {
        return Ok(());
    }
    Err("contracts/manifest.json does not fit the contracts. Run `cargo run --locked -p muselens-contract-gen` in server and commit the result.".into())
}

pub fn write_pins(directory: &Path) -> Result<(), String> {
    let (present, right) = compared(directory)?;
    if present != right {
        fs::write(directory.join(MANIFEST), right).map_err(|error| error.to_string())?;
    }
    Ok(())
}
