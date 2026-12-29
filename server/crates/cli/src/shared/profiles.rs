//! Finding and changing profiles. The server's administration and the app offer the same
//! requests through different doors, so there is one set of commands.
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::{
    base::situations::{next_try, skip},
    contracts::web::NextTry,
    names::profiles::written_username,
};
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) enum Ask {
    /// The query, which is empty or begins with `?`.
    Find(String),
    Add,
    Edit(i64),
    Step(i64, Step),
    /// The skipped posts of a profile, with a query like that of `Find`.
    Skipped(i64, String),
    Retry(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Pause,
    Resume,
    Archive,
    Restore,
    Priority,
}

/// A profile as the owner writes it, also as the address of its page.
pub(crate) fn account(written: &str) -> Result<String, &'static str> {
    written_username(written).map_err(|_| {
        "프로필의 이름이나 주소가 아닙니다. 이름은 영문, 숫자, 점, 밑줄로 30자까지이고, 포스트의 주소로는 누구의 것인지 알 수 없습니다"
    })
}

/// How the request reaches the profiles of the server.
pub(crate) trait Door {
    async fn ask(&self, ask: Ask, body: Option<Value>) -> Result<Value, Failure>;
}

#[derive(clap::Subcommand)]
pub(crate) enum ProfileCommand {
    /// 프로필 찾기. 보관한 것은 --state archived
    List {
        /// 이름이나 폴더에 든 글자
        #[arg(long, default_value = "")]
        search: String,
        /// 이 상태인 것만
        #[arg(long, value_parser = ["on", "paused", "archived"])]
        state: Option<String>,
    },
    /// 프로필 추가
    Add {
        /// 프로필 이름
        #[arg(value_parser = account)]
        name: String,
        /// 사진을 저장할 폴더. 적지 않으면 이름과 같습니다
        #[arg(long)]
        folder: Option<String>,
    },
    /// 이름이나 폴더 바꾸기
    Edit {
        /// 프로필 이름
        #[arg(value_parser = account)]
        name: String,
        /// 새 이름
        #[arg(long, value_parser = account)]
        rename: Option<String>,
        /// 새 폴더
        #[arg(long)]
        folder: Option<String>,
    },
    /// 수집에서 잠시 빼기
    Pause {
        /// 프로필 이름, 여럿도 됩니다
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// 다시 수집하기
    Resume {
        /// 프로필 이름, 여럿도 됩니다
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// 목록에서 빼기. 사진과 기록은 남고 restore로 되돌립니다
    Archive {
        /// 프로필 이름, 여럿도 됩니다
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// 뺀 프로필 되돌리기
    Restore {
        /// 프로필 이름, 여럿도 됩니다
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// 모두 받을 때의 우선순위
    Priority {
        /// 프로필 이름
        #[arg(value_parser = account)]
        name: String,
        /// 보통, 높음, 가장 높음
        #[arg(value_parser = ["normal", "high", "highest"])]
        priority: String,
    },
    /// 건너뛴 포스트와 NAS에 사진이 없는 포스트, 그리고 언제 다시 받는지
    Skipped {
        /// 프로필 이름
        #[arg(value_parser = account)]
        name: String,
    },
    /// 그 포스트를 다음 수집에서 다시 받기. 지금까지의 횟수는 세지 않습니다
    Retry {
        /// 프로필 이름
        #[arg(value_parser = account)]
        name: String,
        /// 포스트 주소에 있는 코드. 적지 않으면 다시 받을 수 있는 모두
        #[arg(long = "post")]
        posts: Vec<String>,
        /// 그 포스트의 몇 번째 사진. 사람이 보이지 않아 받지 않은 사진도 판정과 상관없이 받습니다
        #[arg(long, requires = "posts")]
        slide: Option<u32>,
        /// 앱이 저장한 사진 가운데 가로가 이보다 좁은 것을, 인스타그램에 더 큰 것이 있으면 다시 받습니다. 있던 파일은 그대로 두고, 직접 넣거나 편집한 사진은 건드리지 않습니다
        #[arg(
            long,
            value_name = "PIXELS",
            requires = "since",
            conflicts_with = "slide"
        )]
        smaller_than: Option<u32>,
        /// 그날 0시(이 컴퓨터의 시간)부터 받은 사진만
        #[arg(long, value_name = "YYYY-MM-DD", requires = "smaller_than")]
        since: Option<chrono::NaiveDate>,
    },
}

fn table(profiles: &[Value]) -> String {
    let work = |row: &Value| match &row["work"] {
        Value::Null => "-".to_owned(),
        work if work["waiting"].is_null() => {
            let far = match (work["post"].as_u64(), work["posts"].as_u64()) {
                (Some(done), Some(all)) => format!(", 포스트 {done}/{all}"),
                _ => String::new(),
            };
            format!("수집 중 ({}{far})", text(&work["computer"]))
        }
        work => show::waits(&work["waiting"]),
    };
    show::table(
        &[
            ("프로필", &|row| text(&row["username"])),
            ("폴더", &|row| text(&row["folder"])),
            ("상태", &|row| text(&row["state"])),
            ("우선순위", &|row| text(&row["priority"])),
            ("사진", &|row| text(&row["photos"])),
            ("마지막 확인", &|row| text(&row["last_check"])),
            ("하는 일", &work),
        ],
        profiles,
    )
}

fn skipped_table(posts: &[Value]) -> String {
    let reason = |row: &Value| match row["reason"].as_str() {
        Some(reason) => skip(reason).to_owned(),
        None => text(&row["reason"]),
    };
    let next = |row: &Value| match serde_json::from_value(row["next"].clone()) {
        Ok(NextTry::OnRequest) => "retry로 요청할 때만".to_owned(),
        Ok(next) => next_try(next).to_owned(),
        Err(_) => text(&row["next"]),
    };
    show::table(
        &[
            ("포스트", &|row| text(&row["post"])),
            ("게시일", &|row| text(&row["published_at"])),
            ("NAS에 없는 사진", &|row| text(&row["missing_photos"])),
            ("마지막 이유", &reason),
            ("시도", &|row| text(&row["tries"])),
            ("마지막 시도", &|row| text(&row["last_try"])),
            ("다시 받기", &next),
        ],
        posts,
    )
}

/// Every page of the skipped posts of a profile.
async fn skipped(door: &impl Door, id: i64) -> Result<Vec<Value>, Failure> {
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let query = cursor
            .as_ref()
            .map_or(String::new(), |cursor| format!("?cursor={cursor}"));
        let mut page = door.ask(Ask::Skipped(id, query), None).await?;
        let Value::Array(posts) = page["posts"].take() else {
            return Err(Failure::unexpected("건너뛴 포스트를 읽지 못했습니다."));
        };
        found.extend(posts);
        let next = page["next_cursor"].as_str().map(str::to_owned);
        if next.is_none() || next == cursor {
            return Ok(found);
        }
        cursor = next;
    }
}

async fn find(door: &impl Door, search: &str, state: Option<&str>) -> Result<Vec<Value>, Failure> {
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut query = url::form_urlencoded::Serializer::new(String::from("?"));
        query.append_pair("q", search);
        if let Some(state) = state {
            query.append_pair("state", state);
        }
        if let Some(cursor) = &cursor {
            query.append_pair("cursor", cursor);
        }
        let mut page = door.ask(Ask::Find(query.finish()), None).await?;
        let Value::Array(profiles) = page["profiles"].take() else {
            return Err(Failure::unexpected("프로필 목록을 읽지 못했습니다."));
        };
        found.extend(profiles);
        let next = page["next_cursor"].as_str().map(str::to_owned);
        if next.is_none() || next == cursor {
            return Ok(found);
        }
        cursor = next;
    }
}

/// The profile of exactly this name.
async fn named(door: &impl Door, name: &str) -> Result<Value, Failure> {
    let name = name.trim_start_matches('@').to_lowercase();
    for state in [None, Some("archived")] {
        if let Some(profile) = find(door, &name, state)
            .await?
            .into_iter()
            .find(|profile| profile["username"].as_str() == Some(&name))
        {
            return Ok(profile);
        }
    }
    Err(Failure::new(
        Exit::Refused,
        "unknown_profile",
        format!("@{name} 프로필이 없습니다."),
    ))
}

fn id(profile: &Value) -> Result<i64, Failure> {
    profile["id"]
        .as_i64()
        .ok_or_else(|| Failure::unexpected("프로필을 읽지 못했습니다."))
}

async fn step(
    door: &impl Door,
    out: &Out,
    names: &[String],
    step: Step,
    more: Option<&str>,
) -> Done {
    if names.is_empty() {
        return Err(Failure::usage("프로필 이름을 적으세요."));
    }
    for name in names {
        let profile = named(door, name).await?;
        let mut body = json!({"request_id": Uuid::new_v4(), "version": profile["version"]});
        if let Some(priority) = more {
            body["priority"] = json!(priority);
        }
        let changed = door.ask(Ask::Step(id(&profile)?, step), Some(body)).await?;
        out.tell(&changed, || table(std::slice::from_ref(&changed)));
    }
    Ok(())
}

pub(crate) async fn run(door: &impl Door, command: ProfileCommand, out: &Out) -> Done {
    let changed = match command {
        ProfileCommand::List { search, state } => {
            let found = find(door, &search, state.as_deref()).await?;
            out.tell(&json!({"profiles": found}), || table(&found));
            return Ok(());
        }
        ProfileCommand::Add { name, folder } => {
            let folder = folder.as_deref().unwrap_or(&name);
            let body = json!({"request_id": Uuid::new_v4(), "username": name, "folder": folder});
            door.ask(Ask::Add, Some(body)).await?
        }
        ProfileCommand::Edit {
            name,
            rename,
            folder,
        } => {
            if rename.is_none() && folder.is_none() {
                return Err(Failure::usage("--rename이나 --folder를 붙이세요."));
            }
            let profile = named(door, &name).await?;
            let body = json!({
                "request_id": Uuid::new_v4(),
                "version": profile["version"],
                "username": rename.map_or(profile["username"].clone(), Value::from),
                "folder": folder.map_or(profile["folder"].clone(), Value::from),
            });
            door.ask(Ask::Edit(id(&profile)?), Some(body)).await?
        }
        ProfileCommand::Pause { names } => {
            return step(door, out, &names, Step::Pause, None).await;
        }
        ProfileCommand::Resume { names } => {
            return step(door, out, &names, Step::Resume, None).await;
        }
        ProfileCommand::Archive { names } => {
            return step(door, out, &names, Step::Archive, None).await;
        }
        ProfileCommand::Restore { names } => {
            return step(door, out, &names, Step::Restore, None).await;
        }
        ProfileCommand::Skipped { name } => {
            let profile = named(door, &name).await?;
            let posts = skipped(door, id(&profile)?).await?;
            out.tell(
                &json!({"profile": profile["username"], "posts": posts}),
                || skipped_table(&posts),
            );
            return Ok(());
        }
        ProfileCommand::Retry {
            name,
            posts,
            slide,
            smaller_than,
            since,
        } => {
            let profile = named(door, &name).await?;
            let id = id(&profile)?;
            if slide.is_some() && posts.len() != 1 {
                return Err(Failure::usage("--slide에는 --post를 하나만 적어 주세요."));
            }
            let mut body = json!({"request_id": Uuid::new_v4(), "posts": posts});
            if let Some(slide) = slide {
                body["slide"] = json!(slide);
            }
            if let (Some(pixels), Some(day)) = (smaller_than, since) {
                let start = day.and_time(chrono::NaiveTime::MIN);
                let since = start.and_local_timezone(chrono::Local).earliest();
                let since =
                    since.ok_or_else(|| Failure::usage("--since의 날짜를 읽지 못했습니다."))?;
                body["larger"] = json!({"narrower_than": pixels, "since": since.to_rfc3339()});
            }
            door.ask(Ask::Retry(id), Some(body)).await?;
            let posts = skipped(door, id).await?;
            out.tell(
                &json!({"profile": profile["username"], "posts": posts}),
                || skipped_table(&posts),
            );
            return Ok(());
        }
        ProfileCommand::Priority { name, priority } => {
            return step(door, out, &[name], Step::Priority, Some(&priority)).await;
        }
    };
    out.tell(&changed, || table(std::slice::from_ref(&changed)));
    Ok(())
}
