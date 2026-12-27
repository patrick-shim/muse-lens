//! The connection of the server to its database. The server opens this by its outside
//! address only and asks for the password with every step.
use super::{
    client::{Credentials, Server, secret},
    routes,
};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    show,
};
use serde_json::{Value, json};
use std::path::PathBuf;

const CSRF: &str = "scrapper_database_csrf";

#[derive(clap::Args)]
pub(super) struct Target {
    #[arg(long)]
    host: String,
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
        #[arg(long)]
        yes: bool,
    },
    /// 빈 데이터베이스에 표 만들기. 비어 있지 않으면 거절합니다
    Initialize {
        #[command(flatten)]
        target: Target,
        /// 표를 만들 계정의 비밀번호가 든 파일
        #[arg(long)]
        migration_password_file: PathBuf,
        #[arg(long)]
        yes: bool,
    },
}

type Fields = Vec<(&'static str, String)>;

impl Target {
    fn fields(&self) -> Result<Fields, Failure> {
        let password = self
            .runtime_password_file
            .as_ref()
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
