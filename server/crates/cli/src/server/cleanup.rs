//! Photos that are in the archive more than once, photos that look alike, and the trash.
//! Only `trash delete` removes files for good, and only out of the trash.
use super::{
    client::Server,
    routes::{self, Route},
};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_terminal::{Consent, Pages};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(clap::Args)]
pub(super) struct Part {
    /// 앞 목록이 알려 준 다음 자리
    #[arg(long)]
    cursor: Option<String>,
    #[command(flatten)]
    pages: Pages,
    /// 한 쪽에 몇 개
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=100))]
    limit: u16,
}

#[derive(clap::Subcommand)]
pub(super) enum Duplicates {
    /// 똑같은 파일이 여러 곳에 있는 사진, 새것부터. 남기면 좋은 파일이 먼저 나옵니다
    Same(Part),
    /// 사진마다 하나만 남기면 무엇이 휴지통으로 가는지 미리 보기. 아무것도 옮기지 않습니다
    Plan(Part),
    /// 비슷해 보이지만 파일은 다른 사진의 묶음
    Similar(Part),
    /// 이 파일만 남기고 같은 사진의 나머지를 휴지통으로 옮기기
    KeepOne {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
        /// 남길 파일의 번호
        place: i64,
        #[command(flatten)]
        yes: Consent,
    },
    /// 지금 있는 파일을 모두 두고 더는 묻지 않기
    KeepAll {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
    },
    /// 비슷한 사진의 묶음에서 빼기: 서로 다른 사진입니다
    Dismiss {
        /// 사진 번호 둘 이상
        #[arg(required = true, num_args = 2..)]
        photos: Vec<i64>,
    },
}

#[derive(clap::Subcommand)]
pub(super) enum Trash {
    /// 휴지통에 있는 파일, 마지막에 옮긴 것부터
    List(Part),
    /// 사진의 파일 하나를 휴지통으로 옮기기
    Put {
        /// 사진 번호. 목록에 있습니다
        photo: i64,
        /// 파일이 여럿이면 그중 하나의 번호
        #[arg(long)]
        place: Option<i64>,
        /// NAS에 남는 파일이 없어도 옮기기
        #[arg(long)]
        last: bool,
        #[command(flatten)]
        yes: Consent,
    },
    /// 원래 폴더로 되돌리기
    Restore {
        /// 휴지통 목록에 있는 파일의 번호
        #[arg(required = true)]
        places: Vec<i64>,
    },
    /// 휴지통에 있는 파일을 NAS에서 아주 지우기. 되돌릴 수 없습니다. --yes가 없으면 무엇을 지울지만 보여 줍니다
    Delete {
        /// 휴지통 목록에 있는 파일의 번호
        #[arg(required = true, num_args = 1..=500)]
        places: Vec<i64>,
        #[command(flatten)]
        yes: Consent,
    },
}

/// Pages of one list, each shown as it comes.
async fn pages(
    server: &Server,
    route: Route,
    part: Part,
    out: &Out,
    words: fn(&Value) -> String,
) -> Done {
    let limit = part.limit.to_string();
    let mut cursor = part.cursor;
    for _ in part.pages.each() {
        let mut pairs = vec![("limit", limit.as_str())];
        pairs.extend(cursor.as_deref().map(|cursor| ("cursor", cursor)));
        let page = server.to(route).pairs(&pairs).done().await?;
        out.tell(&page, || {
            let next = page["next_cursor"].as_str();
            let next = next.map_or(String::new(), |next| {
                format!("다음: --cursor {}", show::clean(next))
            });
            format!("모두 {}\n{}{next}", text(&page["total"]), words(&page))
        });
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(())
}
fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
/// Every row of the inner lists with the number of its group in `group`.
fn within(groups: &Value, inner: &str) -> Vec<Value> {
    let numbered = rows(groups).iter().enumerate();
    numbered
        .flat_map(|(at, group)| {
            rows(&group[inner]).iter().map(move |row| {
                let mut row = row.clone();
                row["group"] = json!(at + 1);
                row["of"] = group["id"].clone();
                row
            })
        })
        .collect()
}
fn state(row: &Value) -> String {
    if row["deleting"] == json!(true) {
        "지우는 중".into()
    } else if row["moving"] == json!(true) {
        "옮기는 중".into()
    } else {
        text(&row["problem"])
    }
}
fn same(page: &Value) -> String {
    show::table(
        &[
            ("사진", &|row| text(&row["of"])),
            ("파일", &|row| text(&row["place"])),
            ("폴더", &|row| text(&row["folder"])),
            ("이름", &|row| text(&row["name"])),
            ("상태", &state),
        ],
        &within(&page["photos"], "copies"),
    )
}
/// The reasons as `LeftToOwner` names them. A newer server may know more.
fn left_out(left: &Value) -> String {
    let why = match left["reason"].as_str().unwrap_or_default() {
        "several_folders" => "파일이 서로 다른 폴더에 있음",
        "moving" => "이미 옮기는 중",
        "refused" => "지난번에 옮기지 못함",
        "one_file" => "기록 둘이 같은 파일을 가리킴",
        _ => "그 밖의 까닭",
    };
    format!("직접 고를 사진 {}장: {why}\n", text(&left["photos"]))
}
fn planned(page: &Value) -> String {
    let files: Vec<_> = rows(&page["photos"])
        .iter()
        .flat_map(|photo| {
            let stays = std::iter::once((&photo["keep"], "남김"));
            let go = rows(&photo["trash"]).iter().map(|file| (file, "휴지통"));
            stays.chain(go).map(|(file, what)| {
                let mut row = file.clone();
                row["of"] = photo["id"].clone();
                row["what"] = json!(what);
                row
            })
        })
        .collect();
    let left: String = rows(&page["left_out"]).iter().map(left_out).collect();
    let megabytes = page["bytes"].as_u64().unwrap_or_default() / 1_000_000;
    format!(
        "휴지통으로 갈 파일 {}개, {megabytes}MB. 미리 보기이며 아무것도 옮기지 않습니다\n{left}{}",
        text(&page["files"]),
        show::table(
            &[
                ("사진", &|row| text(&row["of"])),
                ("할 일", &|row| text(&row["what"])),
                ("파일", &|row| text(&row["place"])),
                ("폴더", &|row| text(&row["folder"])),
                ("이름", &|row| text(&row["name"])),
            ],
            &files,
        )
    )
}
fn similar(page: &Value) -> String {
    show::table(
        &[
            ("묶음", &|row| text(&row["group"])),
            ("사진", &|row| text(&row["id"])),
            ("가로", &|row| text(&row["width"])),
            ("세로", &|row| text(&row["height"])),
            ("폴더", &|row| text(&row["folder"])),
            ("이름", &|row| text(&row["name"])),
        ],
        &within(&page["groups"], "photos"),
    )
}
fn trashed(page: &Value) -> String {
    show::table(
        &[
            ("파일", &|row| text(&row["place"])),
            ("사진", &|row| text(&row["photo"])),
            ("폴더", &|row| text(&row["folder"])),
            ("이름", &|row| text(&row["name"])),
            ("옮긴 때", &|row| text(&row["trashed_at"])),
            ("상태", &state),
        ],
        rows(&page["photos"]),
    )
}

async fn send(server: &Server, route: Route, mut body: Value) -> Result<Value, Failure> {
    body["request_id"] = json!(Uuid::new_v4());
    server.to(route).json(body).done().await
}
/// The files that the archive holds of a photo now.
async fn files(server: &Server, photo: i64) -> Result<Vec<Value>, Failure> {
    let request = server.to(routes::GALLERY_PHOTO).id(&photo.to_string());
    Ok(rows(&request.done().await?["places"]).to_vec())
}
fn unknown_file() -> Failure {
    Failure::new(
        Exit::Refused,
        "unknown_file",
        "이 사진에 그 번호의 파일이 없습니다.",
    )
}

/// These files as the trash holds them now, all of them.
async fn in_trash(server: &Server, places: &[i64]) -> Result<Vec<Value>, Failure> {
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut pairs = vec![("limit", "100")];
        pairs.extend(cursor.as_deref().map(|cursor| ("cursor", cursor)));
        let page = server.to(routes::TRASH).pairs(&pairs).done().await?;
        let wanted = |row: &&Value| row["place"].as_i64().is_some_and(|at| places.contains(&at));
        found.extend(rows(&page["photos"]).iter().filter(wanted).cloned());
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if found.len() >= places.len() {
            return Ok(found);
        }
        if cursor.is_none() {
            return Err(Failure::new(
                Exit::Refused,
                "not_in_trash",
                "휴지통에 없는 파일이 있습니다. 휴지통에 있는 파일만 아주 지울 수 있습니다.",
            ));
        }
    }
}
async fn delete(server: &Server, mut places: Vec<i64>, yes: Consent, out: &Out) -> Done {
    places.sort_unstable();
    places.dedup();
    let files = in_trash(server, &places).await?;
    let bytes: u64 = files.iter().filter_map(|file| file["bytes"].as_u64()).sum();
    let again = files
        .iter()
        .filter(|file| file["comes_back"] == json!(true));
    let again = match again.count() {
        0 => String::new(),
        count => {
            format!(" 이 가운데 {count}개는 그 프로필을 다시 수집하면 다시 받아질 수 있습니다.")
        }
    };
    let what = format!(
        "휴지통의 파일 {}개, {:.1}MB를 NAS에서 아주 지웁니다. 되돌릴 수 없습니다.{again}",
        files.len(),
        bytes as f64 / 1e6
    );
    let count = files.len();
    agreed(
        yes,
        what,
        json!({"files": count, "bytes": bytes, "trash": files}),
    )?;
    let body = json!({"places": places, "files": count, "bytes": bytes});
    let answer = send(server, routes::TRASH_DELETE, body).await?;
    out.tell(&answer, || {
        format!("파일 {count}개를 아주 지우고 있습니다.")
    });
    Ok(())
}

pub(super) async fn duplicates(server: &Server, command: Duplicates, out: &Out) -> Done {
    match command {
        Duplicates::Same(part) => pages(server, routes::SAME, part, out, same).await,
        Duplicates::Plan(part) => pages(server, routes::SAME_PLAN, part, out, planned).await,
        Duplicates::Similar(part) => pages(server, routes::SIMILAR, part, out, similar).await,
        Duplicates::KeepOne { photo, place, yes } => {
            let files = files(server, photo).await?;
            let (stays, go): (Vec<_>, Vec<_>) = files
                .into_iter()
                .partition(|file| file["place"] == json!(place));
            if stays.is_empty() {
                return Err(unknown_file());
            }
            if go.is_empty() {
                return Err(Failure::new(
                    Exit::Refused,
                    "only_file",
                    "이 사진의 파일은 하나뿐입니다.",
                ));
            }
            let facts = json!({"photo": photo, "keep": stays, "trash": go});
            let what = format!("파일 {}개를 휴지통으로 옮깁니다.", go.len());
            agreed(yes, what, facts)?;
            let trash: Vec<_> = go.iter().map(|file| file["place"].clone()).collect();
            let body = json!({"photo": photo, "keep": place, "trash": trash});
            let answer = send(server, routes::SAME_KEEP_ONE, body).await?;
            out.tell(&answer, || "휴지통으로 옮기고 있습니다.".into());
            Ok(())
        }
        Duplicates::KeepAll { photo } => {
            let files = files(server, photo).await?;
            let places: Vec<_> = files.iter().map(|file| file["place"].clone()).collect();
            let body = json!({"photo": photo, "places": places});
            let answer = send(server, routes::SAME_KEEP_ALL, body).await?;
            out.tell(&answer, || "모두 두었습니다.".into());
            Ok(())
        }
        Duplicates::Dismiss { photos } => {
            let answer = send(server, routes::SIMILAR_DISMISS, json!({"photos": photos})).await?;
            out.tell(&answer, || "서로 다른 사진으로 적어 두었습니다.".into());
            Ok(())
        }
    }
}

pub(super) async fn trash(server: &Server, command: Trash, out: &Out) -> Done {
    match command {
        Trash::List(part) => pages(server, routes::TRASH, part, out, trashed).await,
        Trash::Put {
            photo,
            place,
            last,
            yes,
        } => {
            let files = files(server, photo).await?;
            let file = match place {
                Some(place) => files.iter().find(|file| file["place"] == json!(place)),
                None if files.len() > 1 => {
                    let message = "이 사진의 파일이 여럿입니다. --place로 하나를 고르세요.";
                    return Err(Failure::usage(message).with(json!({"files": files})));
                }
                None => files.first(),
            }
            .ok_or_else(unknown_file)?;
            if files.len() == 1 && !last {
                let message =
                    "NAS에 이 사진의 다른 파일이 없습니다. 그래도 옮기려면 --last를 붙이세요.";
                return Err(Failure::new(Exit::Owner, "last_place", message));
            }
            agreed(
                yes,
                "파일 하나를 휴지통으로 옮깁니다.",
                json!({"photo": photo, "trash": file}),
            )?;
            let body = json!({"photo": photo, "place": file["place"], "last": last});
            let answer = send(server, routes::TRASH_PUT, body).await?;
            out.tell(&answer, || "휴지통으로 옮기고 있습니다.".into());
            Ok(())
        }
        Trash::Restore { places } => {
            for place in places {
                let answer = send(server, routes::TRASH_RESTORE, json!({"place": place})).await?;
                out.tell(&answer, || format!("되돌리고 있습니다: {place}"));
            }
            Ok(())
        }
        Trash::Delete { places, yes } => delete(server, places, yes, out).await,
    }
}
