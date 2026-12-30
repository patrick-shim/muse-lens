//! The connection of the server to its database. The server opens this by its outside
//! address only and asks for the password with every step. The check of the records is asked
//! for like everything else.
use super::{
    client::{Credentials, Server, secret},
    routes,
};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_language::say;
use muselens_terminal::Consent;
use serde_json::{Value, json};
use std::path::PathBuf;

const CSRF: &str = "muselens_database_csrf";

#[derive(clap::Args)]
pub(super) struct Target {
    /// Address of the database server
    #[arg(long)]
    host: String,
    /// Port of the database server
    #[arg(long, default_value_t = 5432)]
    port: u16,
    /// File with the password for the server. Not needed for the present connection
    #[arg(long)]
    runtime_password_file: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub(super) enum Database {
    /// The present connection, and the one after the next restart
    Show,
    /// Try to connect. Nothing is changed
    Check(Target),
    /// Check it and save it for the next restart of the server
    Save {
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        yes: Consent,
    },
    /// Check whether the records keep all their promises. It only reads, and ends with 1 when
    /// one is broken
    Verify,
    /// Make the tables in an empty database. One that is not empty is refused
    Initialize {
        #[command(flatten)]
        target: Target,
        /// File with the password of the account that makes the tables
        #[arg(long)]
        migration_password_file: PathBuf,
        #[command(flatten)]
        yes: Consent,
    },
}

impl Database {
    /// It needs a session, and the server a database.
    pub(super) const fn is_about_records(&self) -> bool {
        matches!(self, Self::Verify)
    }
}

type Fields = Vec<(&'static str, String)>;

impl Target {
    fn fields(&self) -> Result<Fields, Failure> {
        let password = self
            .runtime_password_file
            .as_deref()
            .map(secret)
            .transpose()?;
        Ok(vec![
            ("host", self.host.clone()),
            ("port", self.port.to_string()),
            ("runtime_password", password.unwrap_or_default()),
        ])
    }
}

async fn step(server: &Server, action: &str, fields: Fields) -> Result<Value, Failure> {
    let page = server.to(routes::DATABASE).outside().send().await?;
    let Some(token) = page.cookie(CSRF) else {
        return Err(page.done().err().unwrap_or_else(|| {
            Failure::unexpected(say!("The database settings do not open at this address."))
        }));
    };
    let Credentials { username, password } = server.credentials()?;
    let mut form = fields;
    form.extend([
        ("username", username),
        ("password", password),
        ("csrf_token", token.clone()),
        ("action", action.to_owned()),
    ]);
    let mut facts = server
        .to(routes::DATABASE_ACTION)
        .outside()
        .cookie(format!("{CSRF}={token}"))
        .form(form)
        .send()
        .await?;
    if matches!(facts.status, 401 | 429) {
        let message = show::text(&facts.facts["message"]);
        return Err(Failure::new(Exit::Refused, "invalid_credentials", message));
    }
    if let Some(fields) = facts.facts.as_object_mut() {
        for page_only in ["csrf", "title", "authenticated"] {
            fields.remove(page_only);
        }
    }
    facts.done()
}

/// The server answers with a page whatever it found.
fn wanted(facts: Value, results: &[&str]) -> Result<Value, Failure> {
    if facts["result"]
        .as_str()
        .is_some_and(|result| results.contains(&result))
    {
        return Ok(facts);
    }
    let code = facts["result"].as_str().unwrap_or("failed").to_owned();
    let message = show::text(&facts["message"]);
    Err(Failure::new(Exit::Refused, format!("database_{code}"), message).with(facts))
}

pub(super) async fn run(server: &Server, command: Database, out: &Out) -> Done {
    let facts = match command {
        Database::Verify => return verify(server, out).await,
        Database::Show => step(server, "authorize", Vec::new()).await?,
        Database::Check(target) => {
            let mut facts = step(server, "check", target.fields()?).await?;
            if let Some(fields) = facts.as_object_mut() {
                fields.remove("review_proof");
            }
            wanted(facts, &["empty", "current"])?
        }
        Database::Save { target, yes } => {
            agreed(
                yes,
                say!(
                    "This saves {host}:{port} as the database to use after the next restart.",
                    host = target.host,
                    port = target.port
                ),
                json!(null),
            )?;
            wanted(step(server, "save", target.fields()?).await?, &["saved"])?
        }
        Database::Initialize {
            target,
            migration_password_file,
            yes,
        } => {
            let checked = wanted(step(server, "check", target.fields()?).await?, &["empty"])?;
            agreed(
                yes,
                say!(
                    "This makes the tables in the empty {host}:{port}.",
                    host = target.host,
                    port = target.port
                ),
                json!(null),
            )?;
            let mut fields = target.fields()?;
            fields.extend([
                ("migration_password", secret(&migration_password_file)?),
                (
                    "review_proof",
                    checked["review_proof"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ),
                ("confirm", "initialize".to_owned()),
            ]);
            wanted(step(server, "initialize", fields).await?, &["current"])?
        }
    };
    out.tell(&facts, || show::facts(&facts));
    Ok(())
}

/// Whether the records keep what they promise.
pub(super) async fn verify(server: &Server, out: &Out) -> Done {
    let facts = server.to(routes::RECORDS_CHECK).done().await?;
    let examples = |row: &Value| {
        let examples = row["examples"].as_array().map_or(&[][..], Vec::as_slice);
        examples.iter().map(text).collect::<Vec<_>>().join(", ")
    };
    let columns: [show::Column<'_>; 3] = [
        (say!("Promise"), &|row| text(&row["means"])),
        (say!("Broken"), &|row| text(&row["broken"])),
        (say!("Example"), &examples),
    ];
    let checks = facts["checks"].as_array().map_or(&[][..], Vec::as_slice);
    out.tell(&facts, || show::table(&columns, checks));
    if facts["broken"] == 0 {
        return Ok(());
    }
    Err(Failure::new(
        Exit::Refused,
        "records_broken",
        say!("Some records break their promises. Nothing was changed."),
    ))
}
