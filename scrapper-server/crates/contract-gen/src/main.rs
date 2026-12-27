//! `scrapper-contract-gen` writes the generated files, `--check` only compares them.
use std::{path::Path, process::ExitCode};

use scrapper_contract_gen::{check, committed, outdated_message, write};

fn run(checking: bool) -> Result<(), String> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generated");
    let files = committed()?;
    if checking {
        let outdated = check(&directory, &files).map_err(|error| error.to_string())?;
        if !outdated.is_empty() {
            return Err(outdated_message(&outdated));
        }
    } else {
        write(&directory, &files).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let checking = match arguments.as_slice() {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => {
            eprintln!("Usage: scrapper-contract-gen [--check]");
            return ExitCode::from(2);
        }
    };
    match run(checking) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
