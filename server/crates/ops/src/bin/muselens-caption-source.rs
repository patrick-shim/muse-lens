//! Private operator transport of the apps up to 0.00.13. Later ones ask the server itself, by
//! the routes of `muselens_core::contracts::captions`. No listener, shell evaluation or photo output to terminals.
use muselens_core::{
    contracts::captions::{CaptionClaimWish, CaptionEnd},
    training::{self, COMPACT_REVISION, Frame, Outcome, PAIR_REVISION, REVISION},
};
use muselens_media::storage::FilesystemArchive;
use muselens_ops::{config::DeploymentSettings, probes};
use muselens_postgres::{
    caption_claims::{self, CaptionClaim},
    connection::DatabaseRole,
};
use std::{
    io::{self, BufRead, IsTerminal, Read, Write},
    time::Duration,
};
use uuid::Uuid;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn receive() -> Result<String> {
    let mut buf = String::new();
    io::stdin().lock().take(2048).read_line(&mut buf)?;
    Ok(buf.strip_suffix('\n').ok_or("frame")?.to_owned())
}
fn send(msg: Frame) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &msg)?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

/// The last value says whether the follower knows `Frame::Checked`. An older one leaves it out.
fn read_route(
    raw: &str,
    provider: &str,
    model: &str,
) -> Result<(String, String, &'static str, bool)> {
    let (command, provider, model, knows_checked): (String, String, String, bool) =
        if !raw.starts_with('[') {
            (raw.into(), provider.into(), model.into(), false)
        } else if let Ok(route) = serde_json::from_str(raw) {
            route
        } else {
            let (command, provider, model) = serde_json::from_str(raw)?;
            (command, provider, model, false)
        };
    if !training::writer(&provider, &model) {
        return Err("scope".into());
    }
    let revision = match command.as_str() {
        "read" => REVISION,
        "read-compact" if provider == "ollama" => COMPACT_REVISION,
        "read-pair" if provider == "ollama" => PAIR_REVISION,
        _ => return Err("request".into()),
    };
    Ok((provider, model, revision, knows_checked))
}
async fn run() -> Result<()> {
    if io::stdin().is_terminal() || io::stdout().is_terminal() {
        return Err("terminal".into());
    }
    let root = std::env::current_dir()?;
    let settings = DeploymentSettings::load(&root, &root.join("unified/settings/operator.env"))?;
    let (client, archive, model, revision, mut before, provider): (
        Uuid,
        Uuid,
        String,
        String,
        i64,
        String,
    ) = serde_json::from_str(&receive()?)?;
    if client.is_nil()
        || settings.archive_uuid != archive
        || settings.postgres_policy.database != "muselens_db"
        || revision != REVISION
        || !training::writer(&provider, &model)
    {
        return Err("scope".into());
    }
    let pool = probes::pool(&settings, DatabaseRole::Runtime).await?;
    probes::verify_compact_role_on(&pool, DatabaseRole::Runtime).await?;
    let fs = FilesystemArchive {
        archive_root: settings.archive_path,
        staging_root: settings.staging_path,
        archive_uuid: archive,
        require_mount: true,
    };
    // Descending keyset. A new scan starts at the newest file.
    loop {
        let photos = caption_claims::waiting(&pool, client, archive, before).await?;
        if photos.is_empty() {
            return send(Frame::End);
        }
        for (offer, kept) in photos {
            before = offer.photo;
            send(Frame::Offer(offer.photo))?;
            let raw = receive()?;
            if raw == "skip" {
                continue;
            }
            let (provider, model, recipe, knows_checked) = read_route(&raw, &provider, &model)?;
            let Some(bytes) = kept
                .places
                .iter()
                .find_map(|(folder, name)| fs.photo_bytes(folder, name, &kept.identity).ok())
            else {
                send(Frame::Unavailable)?;
                continue;
            };
            let start = std::time::Instant::now();
            let writer = CaptionClaimWish {
                provider,
                model,
                recipe: recipe.to_owned(),
            };
            let Some(claim) = CaptionClaim::take(&pool, client, offer.photo, &writer).await? else {
                send(Frame::Busy)?;
                continue;
            };
            if start.elapsed() > Duration::from_secs(30) {
                return Err("deadline".into());
            }
            send(if knows_checked && offer.person_checked {
                Frame::Checked(offer.identity)
            } else {
                Frame::Photo(offer.identity)
            })?;
            {
                let mut out = io::stdout().lock();
                out.write_all(&bytes)?;
                out.flush()?;
            }
            // The follower went away in the middle: the claim ends by itself.
            let outcome = Outcome::read(&receive()?);
            send(match claim.settle(&pool, outcome.as_ref()).await? {
                CaptionEnd::Saved => Frame::Saved,
                CaptionEnd::Noted => Frame::Noted,
                CaptionEnd::Rejected => Frame::Rejected,
            })?;
        }
    }
}
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    if run().await.is_err() {
        eprintln!("Archive caption channel closed.");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[test]
fn provenance_is_per_offer() {
    assert_eq!(
        read_route("read-pair", "ollama", "local").unwrap().2,
        PAIR_REVISION
    );
    assert_eq!(
        read_route(r#"["read","claude","vision"]"#, "ollama", "local").unwrap(),
        ("claude".into(), "vision".into(), REVISION, false)
    );
    assert_eq!(
        read_route(r#"["read","claude","vision",true]"#, "ollama", "local").unwrap(),
        ("claude".into(), "vision".into(), REVISION, true)
    );
    for raw in [
        r#"["read","dummy","x"]"#,
        r#"["read","openai",""]"#,
        r#"["read-pair","claude","x"]"#,
        r#"["read","ollama","x","yes"]"#,
    ] {
        assert!(read_route(raw, "ollama", "local").is_err());
    }
}
