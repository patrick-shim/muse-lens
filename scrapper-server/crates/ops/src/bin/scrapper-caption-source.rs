//! Private operator transport. No listener, shell evaluation or photo output to terminals.
use scrapper_core::{
    media::ByteIdentity,
    training::{COMPACT_REVISION, Frame, Outcome, PAIR_REVISION, REVISION},
};
use scrapper_media::storage::FilesystemArchive;
use scrapper_ops::{config::DeploymentSettings, probes};
use scrapper_postgres::{caption_claims::CaptionClaim, connection::DatabaseRole};
use sqlx::Row;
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

fn destination(provider: &str, model: &str) -> bool {
    matches!(
        provider,
        "ollama" | "openai" | "open_ai_compatible" | "foundry" | "claude"
    ) && !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".:_-/".contains(&b))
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
    if !destination(&provider, &model) {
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
        || settings.postgres_policy.database != "instagram_scrapper_db"
        || revision != REVISION
        || !destination(&provider, &model)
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
        let rows = sqlx::query(include_str!(
            "../../../postgres/sql/compact/caption_offers.sql"
        ))
        .bind(before)
        .bind(archive)
        .bind(client)
        .fetch_all(&pool)
        .await?;
        if rows.is_empty() {
            return send(Frame::End);
        }
        for row in rows {
            let id: i64 = row.try_get("id")?;
            before = id;
            send(Frame::Offer(id))?;
            let raw = receive()?;
            if raw == "skip" {
                continue;
            }
            let (provider, model, recipe, knows_checked) = read_route(&raw, &provider, &model)?;
            let identity = ByteIdentity {
                byte_size: u64::try_from(row.try_get::<i64, _>("byte_size")?)?,
                sha256: row.try_get("sha256")?,
                sha512: row.try_get("sha512")?,
                blake3: row.try_get("blake3")?,
            };
            let folders: Vec<String> = row.try_get("folders")?;
            let names: Vec<String> = row.try_get("names")?;
            let Some(bytes) = folders
                .iter()
                .zip(names.iter())
                .find_map(|(folder, name)| fs.caption_bytes(folder, name, &identity).ok())
            else {
                send(Frame::Unavailable)?;
                continue;
            };
            let start = std::time::Instant::now();
            let ticket: Option<Uuid> =
                sqlx::query_scalar("SELECT library.claim_caption($1,$2,$5,$3,$4)")
                    .bind(id)
                    .bind(client)
                    .bind(&model)
                    .bind(recipe)
                    .bind(&provider)
                    .fetch_one(&pool)
                    .await?;
            let Some(ticket) = ticket else {
                send(Frame::Busy)?;
                continue;
            };
            if start.elapsed() > Duration::from_secs(30) {
                return Err("deadline".into());
            }
            send(if knows_checked && row.try_get("person_checked")? {
                Frame::Checked(identity)
            } else {
                Frame::Photo(identity)
            })?;
            {
                let mut out = io::stdout().lock();
                out.write_all(&bytes)?;
                out.flush()?;
            }
            // The follower went away in the middle: the claim ends by itself.
            let outcome = Outcome::read(&receive()?);
            send(settle(&pool, id, client, ticket, outcome).await?)?;
        }
    }
}
/// Every answer ends the claim, so a photo never waits for a lease that nobody uses.
async fn settle(
    pool: &sqlx::PgPool,
    photo: i64,
    client: Uuid,
    ticket: Uuid,
    outcome: Option<Outcome>,
) -> Result<Frame> {
    let claim = CaptionClaim {
        photo,
        client,
        ticket,
    };
    Ok(match outcome {
        Some(Outcome::Caption(text)) => {
            if claim.complete(pool, &text).await?.is_some() {
                Frame::Saved
            } else {
                Frame::Rejected
            }
        }
        Some(Outcome::NoPerson {
            policy_sha256,
            confidence,
        }) => {
            if claim.no_person(pool, &policy_sha256, confidence).await? {
                Frame::Noted
            } else {
                Frame::Rejected
            }
        }
        Some(Outcome::Refused { reason }) => {
            claim.release(pool, &reason).await?;
            Frame::Rejected
        }
        None => {
            claim.release(pool, "invalid_answer").await?;
            Frame::Rejected
        }
    })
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
