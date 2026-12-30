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
use muselens_terminal::Consent;
use serde_json::{Value, json};
use std::path::PathBuf;

const CSRF: &str = "muselens_database_csrf";

#[derive(clap::Args)]
pub(super) struct Target {
    /// DB 서버의 주소
    #[arg(long)]
    host: String,
    /// DB 서버의 포트
    #[arg(long, default_value_t = 5432)]
    port: u16,
    /// 서버가 쓸 비밀번호가 든 파일. 지금 연결한 곳이면 없어도 됩니다
    #[arg(long)]
    runtime_password_file: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub(super) enum Database {
    /// 지금 연결과 다시 시작하면 쓸 연결
    Show,
    /// 연결해 보기. 바꾸는 것은 없습니다
    Check(Target),
    /// 확인하고, 다음에 서버를 다시 시작할 때 쓰도록 저장하기
    Save {
        #[command(flatten)]
        target: Target,
        #[command(flatten)]
        yes: Consent,
    },
    /// 기록이 지켜야 할 약속을 모두 지키는지 확인하기. 읽기만 하고, 어긋나면 1로 끝납니다
    Verify,
    /// 빈 데이터베이스에 표 만들기. 비어 있지 않으면 거절합니다
    Initialize {
        #[command(flatten)]
        target: Target,
        /// 표를 만들 계정의 비밀번호가 든 파일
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
            Failure::unexpected("이 주소에서는 데이터베이스 설정이 열리지 않습니다.")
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
                format!(
                    "다시 시작하면 {}:{}에 연결하도록 저장합니다.",
                    target.host, target.port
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
                format!("빈 {}:{}에 표를 만듭니다.", target.host, target.port),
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
        ("약속", &|row| text(&row["means"])),
        ("어긋남", &|row| text(&row["broken"])),
        ("예", &examples),
    ];
    let checks = facts["checks"].as_array().map_or(&[][..], Vec::as_slice);
    out.tell(&facts, || show::table(&columns, checks));
    if facts["broken"] == 0 {
        return Ok(());
    }
    Err(Failure::new(
        Exit::Refused,
        "records_broken",
        "약속과 어긋난 기록이 있습니다. 바꾼 것은 없습니다.",
    ))
}
