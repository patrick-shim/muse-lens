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
use muselens_language::say;
use muselens_terminal::Pages;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Gallery {
    /// Photos, newest first. All photos of one folder are in the order of their posts
    List(List),
    /// How many photos are from today, from the last 7 days, without a caption and so on
    Counts,
    /// How many photos have no caption, by reason. To see them: list --view without-caption
    /// --reason
    Missing,
    /// How many photos each folder has, and for which profile
    Folders,
    /// Where one photo is, its post and its captions
    Show {
        /// Number of the photo, from the list
        photo: i64,
    },
    /// Save the photo as a file
    Save {
        /// Number of the photo, from the list
        photo: i64,
        /// File to save to
        file: PathBuf,
        /// The small picture instead of the original
        #[arg(long, value_parser = ["400", "1600"])]
        size: Option<String>,
        /// Replace a file that is there
        #[arg(long)]
        replace: bool,
    },
    /// Captions
    #[command(subcommand)]
    Caption(Caption),
}

#[derive(clap::Args)]
pub(super) struct List {
    /// Which photos to show
    #[arg(long, default_value = "all", value_parser = ["today", "week", "month", "all",
        "without-caption", "corrected", "added", "removed"])]
    view: String,
    /// Only photos of this folder
    #[arg(long)]
    folder: Option<String>,
    /// Only photos without a caption for this reason. missing has the names of the reasons
    #[arg(long)]
    reason: Option<String>,
    /// Only photos with all these words in the caption
    #[arg(long)]
    search: Option<String>,
    /// The next place, as the list before told it
    #[arg(long)]
    cursor: Option<String>,
    #[command(flatten)]
    pages: Pages,
    /// How many photos on a page
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u16).range(1..=200))]
    limit: u16,
}

#[derive(clap::Subcommand)]
pub(super) enum Caption {
    /// Write a caption yourself. The present one is kept as an earlier caption
    Set {
        /// Number of the photo, from the list
        photo: i64,
        /// New caption
        text: String,
    },
    /// See whether a text has a good length for training. It is not saved
    Length {
        /// Text for a caption
        text: String,
    },
    /// Use an earlier or a new caption. With the number of the present one it stays
    Choose {
        /// Number of the photo, from the list
        photo: i64,
        /// Number of the caption, from show
        caption: i64,
    },
    /// Ask for a new caption. The present one stays until you choose
    Rewrite {
        /// Number of the photo, from the list
        photo: i64,
    },
    /// Take back a request that has not begun
    Cancel {
        /// Number of the photo, from the list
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
                        (say!("Photos"), &|row| text(&row["photos"])),
                        (say!("Reason"), &|row| {
                            let reason = row["reason"].as_str().unwrap_or_default();
                            situations::unwritten(reason).to_owned()
                        }),
                        (say!("Its name"), &|row| text(&row["reason"])),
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
                        (say!("Folder"), &|row| text(&row["folder"])),
                        (say!("Photos"), &|row| text(&row["photos"])),
                        (say!("Profiles"), &|row| {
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
                    (say!("Number"), &|row| text(&row["id"])),
                    (say!("Folder"), &|row| text(&row["folder"])),
                    (say!("Profile"), &|row| text(&row["username"])),
                    (say!("Published"), &|row| text(&row["posted_on"])),
                    (say!("Caption"), &|row| {
                        text(&row["caption"]).chars().take(60).collect()
                    }),
                ],
                page["photos"].as_array().map_or(&[], Vec::as_slice),
            );
            match page["next_cursor"].as_str() {
                Some(next) => say!(
                    "{table}Next: --cursor {place}",
                    place = show::clean(&format!("{next:?}")),
                    table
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
        say!(
            "Saved: {file} ({bytes} bytes)",
            file = file.display(),
            bytes
        )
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
                Some(tokens) => say!(
                    "Length {tokens}, up to {most} for training",
                    most = length["most"],
                    tokens
                ),
                None => say!(
                    "The length cannot be counted because it has letters that are not English."
                )
                .to_owned(),
            });
            return Ok(());
        }
        Caption::Set { photo, text } => {
            if text.trim().is_empty() {
                return Err(Failure::new(
                    Exit::Refused,
                    "empty_caption",
                    say!("Write a caption."),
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
