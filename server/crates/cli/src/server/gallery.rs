//! The gallery: lists of photos, one photo with its captions, and its picture as a file.
use super::{
    client::Server,
    files,
    routes::{self, Route},
};
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::base::situations;
use muselens_terminal::Pages;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Gallery {
    /// 사진 목록, 새것부터. 한 폴더의 모든 사진은 최근 포스트부터
    List(List),
    /// 오늘, 최근 7일, 캡션 없는 사진 등이 몇 장인지
    Counts,
    /// 캡션이 없는 사진이 이유별로 몇 장인지. 그 사진은 list --view without-caption --reason
    Missing,
    /// 폴더마다 몇 장이고 어떤 프로필인지
    Folders,
    /// 사진 한 장의 자리, 포스트, 캡션
    Show {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
    },
    /// 사진을 파일로 저장
    Save {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
        /// 저장할 파일
        file: PathBuf,
        /// 원본 대신 작은 그림
        #[arg(long, value_parser = ["400", "1600"])]
        size: Option<String>,
        /// 이미 있는 파일을 바꾸기
        #[arg(long)]
        replace: bool,
    },
    /// 캡션
    #[command(subcommand)]
    Caption(Caption),
}

#[derive(clap::Args)]
pub(super) struct List {
    /// 어떤 사진을 볼지
    #[arg(long, default_value = "all", value_parser = ["today", "week", "month", "all",
        "without-caption", "corrected", "added", "removed"])]
    view: String,
    /// 이 폴더의 사진만
    #[arg(long)]
    folder: Option<String>,
    /// 이 이유로 캡션이 없는 사진만. 이유의 이름은 missing에 있습니다
    #[arg(long)]
    reason: Option<String>,
    /// 캡션에 이 낱말이 모두 있는 사진만
    #[arg(long)]
    search: Option<String>,
    /// 앞 목록이 알려 준 다음 자리
    #[arg(long)]
    cursor: Option<String>,
    #[command(flatten)]
    pages: Pages,
    /// 한 쪽에 몇 장
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u16).range(1..=200))]
    limit: u16,
}

#[derive(clap::Subcommand)]
pub(super) enum Caption {
    /// 직접 쓴 캡션으로 바꾸기. 지금 것은 이전 캡션으로 남습니다
    Set {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
        /// 새 캡션
        text: String,
    },
    /// 이 글이 학습에 알맞은 길이인지 보기. 저장하지 않습니다
    Length {
        /// 캡션으로 쓸 글
        text: String,
    },
    /// 이전 캡션이나 새 캡션을 쓰기. 지금 캡션의 번호면 그대로 둡니다
    Choose {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
        /// 캡션 번호. show에 있습니다
        caption: i64,
    },
    /// 새 캡션을 부탁하기. 지금 것은 고를 때까지 그대로입니다
    Rewrite {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
    },
    /// 아직 시작하지 않은 부탁을 거두기
    Cancel {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
    },
}

pub(super) async fn run(server: &Server, command: Gallery, out: &Out) -> Done {
    match command {
        Gallery::List(wanted) => list(server, wanted, out).await,
        Gallery::Counts => {
            let counts = server.to(routes::GALLERY_COUNTS).done().await?;
            out.tell(&counts, || show::facts(&counts));
            Ok(())
        }
        Gallery::Missing => {
            let facts = server.to(routes::GALLERY_CAPTIONS_MISSING).done().await?;
            out.tell(&facts, || {
                show::table(
                    &[
                        ("사진", &|row| text(&row["photos"])),
                        ("이유", &|row| {
                            let reason = row["reason"].as_str().unwrap_or_default();
                            situations::unwritten(reason).to_owned()
                        }),
                        ("이름", &|row| text(&row["reason"])),
                    ],
                    facts["reasons"].as_array().map_or(&[], Vec::as_slice),
                )
            });
            Ok(())
        }
        Gallery::Folders => {
            let facts = server.to(routes::GALLERY_FOLDERS).done().await?;
            out.tell(&facts, || {
                show::table(
                    &[
                        ("폴더", &|row| text(&row["folder"])),
                        ("사진", &|row| text(&row["photos"])),
                        ("프로필", &|row| {
                            let names = row["usernames"].as_array().into_iter().flatten();
                            names.map(text).collect::<Vec<_>>().join(", ")
                        }),
                    ],
                    facts["folders"].as_array().map_or(&[], Vec::as_slice),
                )
            });
            Ok(())
        }
        Gallery::Show { photo } => {
            let photo = detail(server, photo).await?;
            tell(&photo, out);
            Ok(())
        }
        Gallery::Save {
            photo,
            file,
            size,
            replace,
        } => save(server, photo, file, size, replace, out).await,
        Gallery::Caption(command) => caption(server, command, out).await,
    }
}

async fn list(server: &Server, wanted: List, out: &Out) -> Done {
    let (view, limit) = (wanted.view.replace('-', "_"), wanted.limit.to_string());
    let mut cursor = wanted.cursor;
    for _ in wanted.pages.each() {
        let mut pairs = vec![("view", view.as_str()), ("limit", limit.as_str())];
        for (name, value) in [
            ("folder", &wanted.folder),
            ("q", &wanted.search),
            ("reason", &wanted.reason),
            ("cursor", &cursor),
        ] {
            pairs.extend(value.as_deref().map(|value| (name, value)));
        }
        let page = server.to(routes::GALLERY).pairs(&pairs).done().await?;
        out.tell(&page, || {
            let table = show::table(
                &[
                    ("번호", &|row| text(&row["id"])),
                    ("폴더", &|row| text(&row["folder"])),
                    ("프로필", &|row| text(&row["username"])),
                    ("게시일", &|row| text(&row["posted_on"])),
                    ("캡션", &|row| {
                        text(&row["caption"]).chars().take(60).collect()
                    }),
                ],
                page["photos"].as_array().map_or(&[], Vec::as_slice),
            );
            match page["next_cursor"].as_str() {
                Some(next) => format!(
                    "{table}다음: --cursor {}",
                    show::clean(&format!("{next:?}"))
                ),
                None => table,
            }
        });
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}

async fn detail(server: &Server, photo: i64) -> Result<Value, Failure> {
    server
        .to(routes::GALLERY_PHOTO)
        .id(&photo.to_string())
        .done()
        .await
}
fn tell(photo: &Value, out: &Out) {
    out.tell(photo, || {
        // The reason is told in words, as the screen does.
        let mut shown = photo.clone();
        if let Some(reason) = shown.pointer_mut("/unwritten/reason") {
            let words = situations::unwritten(reason.as_str().unwrap_or_default());
            *reason = words.into();
        }
        show::facts(&shown)
    });
}

async fn save(
    server: &Server,
    photo: i64,
    file: PathBuf,
    size: Option<String>,
    replace: bool,
    out: &Out,
) -> Done {
    let request = match &size {
        Some(size) => server
            .to(routes::GALLERY_SMALL)
            .id(&photo.to_string())
            .id(size),
        None => server.to(routes::GALLERY_ORIGINAL).id(&photo.to_string()),
    };
    let bytes = files::keep(request, &file, replace).await?;
    let facts = json!({"photo": photo, "file": file.display().to_string(), "bytes": bytes});
    out.tell(&facts, || {
        format!("저장했습니다: {} ({}바이트)", file.display(), bytes)
    });
    Ok(())
}

async fn caption(server: &Server, command: Caption, out: &Out) -> Done {
    let send = async |route: Route, photo: i64, mut body: Value| {
        body["request_id"] = json!(Uuid::new_v4());
        let request = server.to(route).id(&photo.to_string());
        request.json(body).done().await
    };
    // The one that counts at this moment is the one that is replaced.
    let shown = async |photo: i64| -> Result<Value, Failure> {
        let mut now = detail(server, photo).await?;
        Ok(now["caption"]["id"].take())
    };
    let photo = match command {
        Caption::Length { text } => {
            let request = server.to(routes::GALLERY_CAPTION_LENGTH);
            let body = json!({"request_id": Uuid::new_v4(), "text": text});
            let length = request.json(body).done().await?;
            out.tell(&length, || match length["tokens"].as_u64() {
                Some(tokens) => format!("길이 {tokens}, 학습에는 {}까지", length["most"]),
                None => "영어가 아닌 글자가 있어 길이를 셀 수 없습니다.".to_owned(),
            });
            return Ok(());
        }
        Caption::Set { photo, text } => {
            if text.trim().is_empty() {
                return Err(Failure::new(
                    Exit::Refused,
                    "empty_caption",
                    "캡션을 적어 주세요.",
                ));
            }
            let body = json!({"shown": shown(photo).await?, "text": text});
            send(routes::GALLERY_CAPTION, photo, body).await?
        }
        Caption::Choose { photo, caption } => {
            let body = json!({"shown": shown(photo).await?, "caption": caption});
            send(routes::GALLERY_CAPTION_CHOOSE, photo, body).await?
        }
        Caption::Rewrite { photo } => {
            send(routes::GALLERY_CAPTION_REWRITE, photo, json!({})).await?
        }
        Caption::Cancel { photo } => send(routes::GALLERY_CAPTION_CANCEL, photo, json!({})).await?,
    };
    tell(&photo, out);
    Ok(())
}
