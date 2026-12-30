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
use muselens_language::say;
use muselens_terminal::{Consent, Pages};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(clap::Args)]
pub(super) struct Part {
    /// The next place, as the list before told it
    #[arg(long)]
    cursor: Option<String>,
    #[command(flatten)]
    pages: Pages,
    /// How many on a page
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=100))]
    limit: u16,
}

#[derive(clap::Subcommand)]
pub(super) enum Duplicates {
    /// Photos with the same file in several places, newest first. The best file to keep comes
    /// first
    Same(Part),
    /// Show what would go to the trash when one file of each photo stays. Nothing is moved
    Plan(Part),
    /// Groups of photos that look alike but are different files
    Similar(Part),
    /// Keep only this file and move the others of the same photo to the trash
    KeepOne {
        /// Number of the photo, from the list
        photo: i64,
        /// Number of the file to keep
        place: i64,
        #[command(flatten)]
        yes: Consent,
    },
    /// Keep all present files and do not ask again
    KeepAll {
        /// Number of the photo, from the list
        photo: i64,
    },
    /// Take photos out of a group that looks alike: they are different photos
    Dismiss {
        /// Two or more photo numbers
        #[arg(required = true, num_args = 2..)]
        photos: Vec<i64>,
    },
}

#[derive(clap::Subcommand)]
pub(super) enum Trash {
    /// Files in the trash, last moved first
    List(Part),
    /// Move one file of a photo to the trash
    Put {
        /// Number of the photo, from the list
        photo: i64,
        /// Number of one of its files, when it has several
        #[arg(long)]
        place: Option<i64>,
        /// Move it even when no file of it stays on the NAS
        #[arg(long)]
        last: bool,
        #[command(flatten)]
        yes: Consent,
    },
    /// Put back into its folder
    Restore {
        /// Number of the file in the list of the trash
        #[arg(required = true)]
        places: Vec<i64>,
    },
    /// Delete files in the trash from the NAS for good. This cannot be taken back. Without
    /// --yes it only shows what would be deleted
    Delete {
        /// Number of the file in the list of the trash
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
                say!("Next: --cursor {place}", place = show::clean(next))
            });
            say!(
                "Total {total}\n{rows}{next}",
                total = text(&page["total"]),
                rows = words(&page),
                next
            )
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
        say!("Deleting").into()
    } else if row["moving"] == json!(true) {
        say!("Moving").into()
    } else {
        text(&row["problem"])
    }
}
fn same(page: &Value) -> String {
    show::table(
        &[
            (say!("Photo"), &|row| text(&row["of"])),
            (say!("File"), &|row| text(&row["place"])),
            (say!("Folder"), &|row| text(&row["folder"])),
            (say!("Name"), &|row| text(&row["name"])),
            (say!("State"), &state),
        ],
        &within(&page["photos"], "copies"),
    )
}
/// The reasons as `LeftToOwner` names them. A newer server may know more.
fn left_out(left: &Value) -> String {
    let why = match left["reason"].as_str().unwrap_or_default() {
        "several_folders" => say!("Files are in different folders"),
        "moving" => say!("Already being moved"),
        "refused" => say!("Could not be moved the last time"),
        "one_file" => say!("Two records point to the same file"),
        _ => say!("Another reason"),
    };
    say!(
        "{count} photo to choose yourself: {why}\n|{count} photos to choose yourself: {why}\n",
        count = text(&left["photos"]),
        why
    )
}
fn planned(page: &Value) -> String {
    let files: Vec<_> = rows(&page["photos"])
        .iter()
        .flat_map(|photo| {
            let stays = std::iter::once((&photo["keep"], say!("Stays")));
            let go = rows(&photo["trash"])
                .iter()
                .map(|file| (file, say!("Trash")));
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
    say!(
        "{count} file would go to the trash, {megabytes}MB. This is a preview and moves nothing\n{left}{table}|{count} files would go to the trash, {megabytes}MB. This is a preview and moves nothing\n{left}{table}",
        count = text(&page["files"]),
        table = show::table(
            &[
                (say!("Photo"), &|row| text(&row["of"])),
                (say!("To do"), &|row| text(&row["what"])),
                (say!("File"), &|row| text(&row["place"])),
                (say!("Folder"), &|row| text(&row["folder"])),
                (say!("Name"), &|row| text(&row["name"])),
            ],
            &files,
        ),
        megabytes,
        left
    )
}
fn similar(page: &Value) -> String {
    show::table(
        &[
            (say!("Group"), &|row| text(&row["group"])),
            (say!("Photo"), &|row| text(&row["id"])),
            (say!("Width"), &|row| text(&row["width"])),
            (say!("Height"), &|row| text(&row["height"])),
            (say!("Folder"), &|row| text(&row["folder"])),
            (say!("Name"), &|row| text(&row["name"])),
        ],
        &within(&page["groups"], "photos"),
    )
}
fn trashed(page: &Value) -> String {
    show::table(
        &[
            (say!("File"), &|row| text(&row["place"])),
            (say!("Photo"), &|row| text(&row["photo"])),
            (say!("Folder"), &|row| text(&row["folder"])),
            (say!("Name"), &|row| text(&row["name"])),
            (say!("Moved at"), &|row| text(&row["trashed_at"])),
            (say!("State"), &state),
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
        say!("This photo has no file with that number."),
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
                say!(
                    "Some of these files are not in the trash. Only files in the trash can be deleted for good."
                ),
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
            say!(
                " {count} of them may be saved again when their profile is collected again.",
                count
            )
        }
    };
    let megabytes = format!("{:.1}", bytes as f64 / 1e6);
    let what = say!(
        "This deletes {count} file in the trash, {megabytes}MB, from the NAS for good. It cannot be taken back.{again}|This deletes {count} files in the trash, {megabytes}MB, from the NAS for good. It cannot be taken back.{again}",
        count = files.len(),
        megabytes,
        again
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
        say!(
            "Deleting {count} file for good.|Deleting {count} files for good.",
            count
        )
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
                    say!("This photo has only one file."),
                ));
            }
            let facts = json!({"photo": photo, "keep": stays, "trash": go});
            let what = say!(
                "This moves {count} file to the trash.|This moves {count} files to the trash.",
                count = go.len()
            );
            agreed(yes, what, facts)?;
            let trash: Vec<_> = go.iter().map(|file| file["place"].clone()).collect();
            let body = json!({"photo": photo, "keep": place, "trash": trash});
            let answer = send(server, routes::SAME_KEEP_ONE, body).await?;
            out.tell(&answer, || say!("Moving to the trash.").into());
            Ok(())
        }
        Duplicates::KeepAll { photo } => {
            let files = files(server, photo).await?;
            let places: Vec<_> = files.iter().map(|file| file["place"].clone()).collect();
            let body = json!({"photo": photo, "places": places});
            let answer = send(server, routes::SAME_KEEP_ALL, body).await?;
            out.tell(&answer, || say!("All of them stay.").into());
            Ok(())
        }
        Duplicates::Dismiss { photos } => {
            let answer = send(server, routes::SIMILAR_DISMISS, json!({"photos": photos})).await?;
            out.tell(&answer, || say!("Noted as different photos.").into());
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
                    let message = say!("This photo has several files. Choose one with --place.");
                    return Err(Failure::usage(message).with(json!({"files": files})));
                }
                None => files.first(),
            }
            .ok_or_else(unknown_file)?;
            if files.len() == 1 && !last {
                let message =
                    say!("The NAS has no other file of this photo. Add --last to move it anyway.");
                return Err(Failure::new(Exit::Owner, "last_place", message));
            }
            agreed(
                yes,
                say!("This moves one file to the trash."),
                json!({"photo": photo, "trash": file}),
            )?;
            let body = json!({"photo": photo, "place": file["place"], "last": last});
            let answer = send(server, routes::TRASH_PUT, body).await?;
            out.tell(&answer, || say!("Moving to the trash.").into());
            Ok(())
        }
        Trash::Restore { places } => {
            for place in places {
                let answer = send(server, routes::TRASH_RESTORE, json!({"place": place})).await?;
                out.tell(&answer, || say!("Putting it back: {place}", place));
            }
            Ok(())
        }
        Trash::Delete { places, yes } => delete(server, places, yes, out).await,
    }
}
