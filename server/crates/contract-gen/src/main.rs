//! `muselens-contract-gen` writes the generated files, `--check` only compares them.
use std::{path::Path, process::ExitCode};

use muselens_contract_gen::{
    check, check_pins, committed, outdated_message, spoken, write, write_pins,
};

fn run(checking: bool) -> Result<(), String> {
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (directory, contracts) = (server.join("generated"), server.join("contracts"));
    let files = committed()?;
    if checking {
        let outdated = check(&directory, &files).map_err(|error| error.to_string())?;
        if !outdated.is_empty() {
            return Err(outdated_message(&outdated));
        }
        check_pins(&contracts)?;
    } else {
        write(&directory, &files).map_err(|error| error.to_string())?;
        write_pins(&contracts)?;
        spoken::remember()?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let checking = match arguments.as_slice() {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => {
            eprintln!("Usage: muselens-contract-gen [--check]");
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
