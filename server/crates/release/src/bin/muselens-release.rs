//! Makes the publishing key, and describes, signs and checks a release.
use clap::{Parser, Subcommand};
use muselens_core::{
    CLIENT_BUILD, CLIENT_VERSION, SERVER_BUILD, SERVER_VERSION, base::contract::Contract,
};
use muselens_release::{
    MANIFEST_FILE, Manifest, Package, Refused, SIGNATURE_FILE, ServerPart, Signer, Target,
    TrustedKeys,
};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf, process::ExitCode};

/// The environment variable that holds the private key while signing.
const KEY: &str = "MUSELENS_UPDATE_KEY";

#[derive(Parser)]
#[command(name = "muselens-release", version, about)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make a publishing key. The private half goes to a new private file, the public half
    /// is printed. It belongs in `signature.rs`.
    NewKey { file: PathBuf },
    /// Print the public half of the key in MUSELENS_UPDATE_KEY.
    PublicKey,
    /// Write and sign the manifest of the packages in a folder.
    Sign {
        folder: PathBuf,
        #[arg(long)]
        commit: String,
        /// Text file with one line for each change of the app.
        #[arg(long)]
        notes: Option<PathBuf>,
        /// The same in English.
        #[arg(long)]
        notes_en: Option<PathBuf>,
        /// The same for the server.
        #[arg(long)]
        server_notes: Option<PathBuf>,
        #[arg(long)]
        server_notes_en: Option<PathBuf>,
        /// The manifest of the release before this one. A side with the same build is not
        /// raised: what is told about it is taken from there.
        #[arg(long)]
        previous: Option<PathBuf>,
        /// Apps before this build install it only when the owner clicks.
        #[arg(long, default_value_t = 0)]
        asks_below: i64,
        /// Identity of the database schema, `identity.sha256`.
        #[arg(long)]
        database: PathBuf,
        /// For example `mac-arm64=MuseLens-0.00.12.dmg`. Once for each package.
        #[arg(long = "package", required = true)]
        packages: Vec<String>,
    },
    /// Check a release folder as an installed program would.
    Check {
        folder: PathBuf,
        /// Another public key instead of the built-in ones, for tests.
        #[arg(long)]
        key: Option<String>,
    },
}

fn signer() -> Result<Signer, Refused> {
    Signer::from_hex(&std::env::var(KEY).map_err(|_| Refused::NoKey)?)
}

fn lines(file: Option<PathBuf>) -> Result<Vec<String>, Refused> {
    let text = match file {
        Some(file) => fs::read_to_string(file)?,
        None => String::new(),
    };
    Ok(text
        .lines()
        .map(|line| line.trim().trim_start_matches("- ").to_owned())
        .filter(|line| !line.is_empty())
        .collect())
}

fn run(command: Command) -> Result<(), Refused> {
    match command {
        Command::NewKey { file } => {
            let signer = Signer::new();
            let mut private = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(file)?;
            private.write_all(signer.secret_hex().as_bytes())?;
            private.sync_all()?;
            println!("{}", signer.public_hex());
        }
        Command::PublicKey => println!("{}", signer()?.public_hex()),
        Command::Sign {
            folder,
            commit,
            notes,
            notes_en,
            server_notes,
            server_notes_en,
            previous,
            asks_below,
            database,
            packages,
        } => {
            let signer = signer()?;
            let packages = packages
                .iter()
                .map(|named| {
                    let (target, file) =
                        named.split_once('=').ok_or(Refused::Manifest("package"))?;
                    let target = Target::named(target).ok_or(Refused::Manifest("target"))?;
                    Package::describe(target, &folder.join(file))
                })
                .collect::<Result<_, _>>()?;
            let previous: Option<Manifest> = match previous {
                Some(file) => Some(
                    serde_json::from_slice(&fs::read(file)?)
                        .map_err(|_| Refused::Manifest("fields"))?,
                ),
                None => None,
            };
            let mut manifest = Manifest {
                format: 1,
                version: CLIENT_VERSION.to_owned(),
                build: CLIENT_BUILD,
                commit,
                notes: lines(notes)?,
                notes_en: lines(notes_en)?,
                asks_below,
                database: fs::read_to_string(database)?.trim().to_owned(),
                contract: Contract::CLIENT,
                server: Some(ServerPart {
                    version: SERVER_VERSION.to_owned(),
                    build: SERVER_BUILD,
                    notes: lines(server_notes)?,
                    notes_en: lines(server_notes_en)?,
                    contract: Contract::SERVER,
                }),
                packages,
            };
            if let Some(previous) = previous {
                manifest.keep_unraised(&previous)?;
            }
            manifest.validate()?;
            let bytes = serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::from)?;
            fs::write(folder.join(MANIFEST_FILE), &bytes)?;
            fs::write(folder.join(SIGNATURE_FILE), signer.sign(&bytes))?;
            let server = manifest.server();
            println!(
                "signed client {} build {}, server {} build {}",
                manifest.version, manifest.build, server.version, server.build
            );
        }
        Command::Check { folder, key } => {
            let keys = match key {
                Some(key) => TrustedKeys::from_hex(&[&key])?,
                None => TrustedKeys::built_in()?,
            };
            let manifest = Manifest::open(
                &fs::read(folder.join(MANIFEST_FILE))?,
                &fs::read_to_string(folder.join(SIGNATURE_FILE))?,
                &keys,
            )?;
            for package in &manifest.packages {
                package.verify(&folder.join(&package.file))?;
                println!("{} {}", package.target, package.file);
            }
            println!("genuine {} build {}", manifest.version, manifest.build);
            if manifest.asks_below > 0 {
                println!("apps before build {} ask", manifest.asks_below);
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Arguments::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
