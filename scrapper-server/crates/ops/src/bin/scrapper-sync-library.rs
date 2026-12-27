//! Command line for the library synchronization. All behavior is in the library.
use clap::{Parser, Subcommand};
use scrapper_ops::library_sync::{LibrarySync, import_captions};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "scrapper-sync-library",
    version = scrapper_core::PRODUCT_LINE.as_str(),
    about = "Make the library match the photo archive"
)]
struct Arguments {
    #[command(subcommand)]
    command: Operation,
}
#[derive(Subcommand)]
enum Operation {
    /// Read the archive and report what would change. Writes only the cache.
    Preview {
        archive: PathBuf,
        cache: PathBuf,
        #[arg(long, default_value_t = 8)]
        workers: usize,
    },
    /// Write exactly the reviewed preview, in one transaction.
    Apply {
        archive: PathBuf,
        cache: PathBuf,
        preview: String,
        #[arg(long, default_value_t = 8)]
        workers: usize,
    },
    /// Import captions from a closed SQLite snapshot with this SHA-256.
    Captions { snapshot: PathBuf, sha256: String },
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let outcome = match Arguments::parse().command {
        Operation::Preview {
            archive,
            cache,
            workers,
        } => LibrarySync::new(&archive, &cache, workers).run(None).await,
        Operation::Apply {
            archive,
            cache,
            preview,
            workers,
        } => {
            LibrarySync::new(&archive, &cache, workers)
                .run(Some(&preview))
                .await
        }
        Operation::Captions { snapshot, sha256 } => import_captions(&snapshot, &sha256).await,
    };
    let Err(error) = outcome else {
        return std::process::ExitCode::SUCCESS;
    };
    // Bounded diagnostics. No paths, connection details or stored content.
    match error.downcast_ref::<sqlx::Error>() {
        Some(sqlx::Error::Database(e)) => eprintln!(
            "database state={} constraint={}",
            e.code().unwrap_or_default(),
            e.constraint().unwrap_or("-")
        ),
        Some(_) => eprintln!("database connection failed"),
        None if error.downcast_ref::<std::io::Error>().is_some() => {
            eprintln!("archive read failed")
        }
        None => eprintln!("{error}"),
    }
    std::process::ExitCode::FAILURE
}
