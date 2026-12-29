//! One group of a plan in one transaction, after everything it needs was checked again.
use super::{
    FileRow, Run, add_places, known_photos, mark_missing, open_paths, photo_facts, refresh, split,
    write_photos,
};
use crate::{
    archive::places::{NewPath, link_edited, record_paths},
    database_error, rule_error,
};
use chrono::{DateTime, Utc};
use muselens_core::{
    Error, ErrorKind, Result,
    archive::archive_plan::{Action, Bytes, Now, PhotoFacts, Stamp, Step},
    names::photo_names::collision_key,
    photos::media::ByteIdentity,
};
use serde_json::Value;
use sqlx::{PgConnection, PgPool, Row};
use std::collections::{BTreeSet, HashMap, HashSet};

/// A fresh look at the NAS while the rows are locked.
#[async_trait::async_trait]
pub trait Eyes: Send + Sync {
    /// The files that are at exactly these paths, from a mount that was proven after the
    /// last look.
    async fn stamps(&self, paths: Vec<String>) -> Result<HashMap<String, Stamp>>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// Something changed since the plan was made. Nothing was written.
    Changed,
}
/// The bytes that were read for the plan, by path, with their rows for `write_photos`.
pub type Read = HashMap<String, (ByteIdentity, Value)>;

pub async fn apply(
    pool: &PgPool,
    root: &str,
    group: &[Step],
    read: &Read,
    hash_profile: &str,
    eyes: &dyn Eyes,
    run: &Run,
) -> Result<Applied> {
    let mut transaction = pool.begin().await.map_err(database_error)?;
    let result = carry_out(&mut transaction, root, group, read, hash_profile, eyes, run).await;
    match result {
        Ok(Applied::Done) => {
            transaction.commit().await.map_err(rule_error)?;
            Ok(Applied::Done)
        }
        // A unique index or a rule of the library refused it.
        Err(error) if error.kind != ErrorKind::Conflict => Err(error),
        Ok(Applied::Changed) | Err(_) => Ok(Applied::Changed),
    }
}

async fn carry_out(
    db: &mut PgConnection,
    root: &str,
    group: &[Step],
    read: &Read,
    hash_profile: &str,
    eyes: &dyn Eyes,
    run: &Run,
) -> Result<Applied> {
    let work = Work::new(group, read)?;
    lock(db, root, group, &work).await?;
    let fresh = Fresh::load(db, root, group, &work, eyes).await?;
    if !group.iter().all(|step| step.still_true(&fresh)) {
        return Ok(Applied::Changed);
    }
    write_photos(db, &work.rows, hash_profile, &run.now).await?;
    // Names become free before anything takes them.
    for (places, reason) in [(&work.gone, "absent"), (&work.replaced, "content_changed")] {
        expect(mark_missing(db, places, reason, run).await?, places.len())?;
    }
    let (moved, returned): (Vec<NewPath<'_>>, Vec<NewPath<'_>>) = work
        .paths
        .iter()
        .partition(|path| fresh.on_nas.contains(&path.place));
    record_paths(db, &moved, run.actor).await?;
    bring_back(db, &returned, run).await?;
    let added = add_places(db, root, &work.new_files, &run.now).await?;
    expect(added, work.new_files.len())?;
    expect(refresh(db, &work.seen, &run.now).await?, work.seen.len())?;
    for (copy, original) in &work.edits {
        let copy = match copy {
            Bytes::Known(photo) => *photo,
            Bytes::New(identity) => known_photos(db, &[identity])
                .await?
                .pop()
                .flatten()
                .ok_or_else(|| Error::conflict("The new photo is not recorded."))?,
        };
        link_edited(db, copy, *original).await?;
    }
    set_absences(db, &work.absent).await?;
    Ok(Applied::Done)
}
fn expect(done: u64, wanted: usize) -> Result<()> {
    if done == wanted as u64 {
        return Ok(());
    }
    Err(Error::conflict("A file changed meanwhile."))
}

/// What the steps of a group do, sorted by the statement that does it.
#[derive(Default)]
struct Work<'a> {
    rows: Vec<Value>,
    gone: Vec<i64>,
    replaced: Vec<i64>,
    /// Places that change their path or only their name collision.
    paths: Vec<NewPath<'a>>,
    new_files: Vec<FileRow<'a>>,
    seen: Vec<(i64, Stamp)>,
    edits: Vec<(Bytes, i64)>,
    absent: Vec<(i64, Option<DateTime<Utc>>)>,
    /// Photos whose captions can be carried over.
    captions: BTreeSet<i64>,
    identities: Vec<&'a ByteIdentity>,
    photos: Vec<i64>,
}
impl<'a> Work<'a> {
    fn new(group: &'a [Step], read: &'a Read) -> Result<Self> {
        let mut work = Self::default();
        for step in group {
            work.add(step, read)?;
        }
        Ok(work)
    }
    fn file(&mut self, path: &'a str, stamp: Stamp, read: &'a Read) -> Result<()> {
        let (identity, row) = read
            .get(path)
            .ok_or_else(|| Error::internal("A planned file was not read."))?;
        self.rows.push(row.clone());
        self.identities.push(identity);
        self.new_files.push(FileRow {
            path,
            identity,
            modified_ns: stamp.modified_ns,
        });
        Ok(())
    }
    fn path(&mut self, place: i64, path: &'a str, conflicting: bool) {
        let (folder, name) = split(path);
        self.paths.push(NewPath {
            place,
            folder,
            name,
            conflicting,
        });
    }
    fn add(&mut self, step: &'a Step, read: &'a Read) -> Result<()> {
        match &step.action {
            Action::Add {
                path, stamp, bytes, ..
            } => {
                if let Bytes::Known(photo) = bytes {
                    self.photos.push(*photo);
                }
                self.file(path, *stamp, read)?;
            }
            Action::Move {
                place,
                path,
                stamp,
                conflicting,
            } => {
                self.path(*place, path, *conflicting);
                self.seen.push((*place, *stamp));
            }
            Action::Edit {
                place,
                path,
                stamp,
                old_photo,
                new,
                ..
            } => {
                self.replaced.push(*place);
                self.file(path, *stamp, read)?;
                self.captions.insert(*old_photo);
                self.edits.push((Bytes::New(new.clone()), *old_photo));
            }
            Action::EditedCopy {
                place,
                old_photo,
                photo,
            } => {
                self.replaced.push(*place);
                self.captions.extend([*old_photo, *photo]);
                self.photos.push(*photo);
                self.edits.push((Bytes::Known(*photo), *old_photo));
            }
            Action::Confirm {
                place,
                stamp,
                collision_ended,
            } => {
                // The only look is at the path where it is registered.
                if let (true, Some(look)) = (*collision_ended, step.looks.first()) {
                    self.path(*place, &look.path, false);
                }
                self.seen.push((*place, *stamp));
            }
            Action::SeenAgain { place } => self.absent.push((*place, None)),
            Action::FirstAbsence { place, since } => self.absent.push((*place, Some(*since))),
            Action::Gone { place } => self.gone.push(*place),
        }
        Ok(())
    }
}

fn places(group: &[Step]) -> Vec<i64> {
    let places = group.iter().filter_map(|step| step.row);
    places.map(|(place, _)| place).collect()
}
/// In the order of the whole library: folder, caption, photo, place.
async fn lock(db: &mut PgConnection, root: &str, group: &[Step], work: &Work<'_>) -> Result<()> {
    sqlx::query("SELECT set_config('lock_timeout','5s',true)")
        .execute(&mut *db)
        .await
        .map_err(database_error)?;
    let folders: Vec<&str> = group
        .iter()
        .flat_map(|step| &step.looks)
        .map(|look| split(&look.path).0)
        .collect();
    sqlx::query(
        "SELECT library.lock_folder($1,folder) FROM (
          SELECT DISTINCT ON (library.portable_key(folder) COLLATE \"C\") folder FROM unnest($2::text[]) every(folder)
          ORDER BY library.portable_key(folder) COLLATE \"C\") sorted",
    )
    .bind(root)
    .bind(folders)
    .execute(&mut *db)
    .await
    .map_err(rule_error)?;
    for photo in &work.captions {
        sqlx::query("SELECT library.lock_captions($1,$1)")
            .bind(photo)
            .execute(&mut *db)
            .await
            .map_err(rule_error)?;
    }
    let places = places(group);
    let mut photos = work.photos.clone();
    photos.extend(
        known_photos(db, &work.identities)
            .await?
            .into_iter()
            .flatten(),
    );
    photos.extend(&work.captions);
    sqlx::query(
        "SELECT FROM library.photos WHERE id=ANY(ARRAY(SELECT unnest($1::bigint[])
          UNION SELECT file_id FROM library.photo_locations WHERE id=ANY($2))) ORDER BY id FOR NO KEY UPDATE",
    )
    .bind(photos)
    .bind(&places)
    .execute(&mut *db)
    .await
    .map_err(rule_error)?;
    sqlx::query("SELECT FROM library.photo_locations WHERE id=ANY($1) ORDER BY id FOR UPDATE")
        .bind(&places)
        .execute(db)
        .await
        .map_err(rule_error)?;
    Ok(())
}

/// The NAS and the locked rows.
struct Fresh {
    on_nas: HashSet<i64>,
    versions: HashMap<i64, i64>,
    stamps: HashMap<String, Stamp>,
    open: HashSet<String>,
    registered: HashMap<String, i64>,
    known: HashSet<ByteIdentity>,
    facts: HashMap<i64, PhotoFacts>,
}
impl Fresh {
    async fn load(
        db: &mut PgConnection,
        root: &str,
        group: &[Step],
        work: &Work<'_>,
        eyes: &dyn Eyes,
    ) -> Result<Self> {
        let rows: Vec<(i64, i64, bool)> = sqlx::query_as(
            "SELECT id,xmin::text::bigint,state IN ('retained','conflicting') FROM library.photo_locations WHERE id=ANY($1)",
        )
        .bind(places(group))
        .fetch_all(&mut *db)
        .await
        .map_err(database_error)?;
        let versions = rows.iter().map(|(id, version, _)| (*id, *version));
        let on_nas = rows.iter().filter(|row| row.2).map(|row| row.0);
        let paths: BTreeSet<&str> = group
            .iter()
            .flat_map(|step| &step.looks)
            .map(|look| look.path.as_str())
            .collect();
        let paths: Vec<String> = paths.into_iter().map(str::to_owned).collect();
        // The present one first, then the older one, as `archive_plan::Look::place` says. Each
        // state by itself, because each has an index of its own.
        let names = sqlx::query(
            "SELECT DISTINCT ON (l.relative_path) l.relative_path,l.id FROM unnest($2::text[]) wanted(path) CROSS JOIN LATERAL (
              (SELECT l.id,l.state,l.relative_path FROM library.photo_locations l WHERE l.storage_location_key=$1 AND l.state='retained'
               AND library.portable_key(l.relative_path) COLLATE \"C\"=library.portable_key(wanted.path) COLLATE \"C\" LIMIT 1)
              UNION ALL SELECT l.id,l.state,l.relative_path FROM library.photo_locations l WHERE l.storage_location_key=$1 AND l.state='conflicting'
               AND library.portable_key(l.relative_path) COLLATE \"C\"=library.portable_key(wanted.path) COLLATE \"C\") l
             WHERE l.relative_path=wanted.path ORDER BY l.relative_path,l.state='conflicting',l.id",
        )
        .bind(root)
        .bind(&paths)
        .fetch_all(&mut *db)
        .await
        .map_err(database_error)?;
        let registered = names
            .into_iter()
            .map(|row| (row.get("relative_path"), row.get("id")))
            .collect();
        let known = known_photos(db, &work.identities).await?;
        let known = known.into_iter().zip(&work.identities);
        let captions: Vec<i64> = work.captions.iter().copied().collect();
        let open = open_paths(db, root).await?;
        Ok(Self {
            versions: versions.collect(),
            on_nas: on_nas.collect(),
            registered,
            open: open.iter().map(|path| collision_key(path)).collect(),
            known: known
                .filter_map(|(id, bytes)| id.map(|_| (*bytes).clone()))
                .collect(),
            facts: photo_facts(db, &captions).await?,
            // Last, so that as little time as possible passes until the commit.
            stamps: eyes.stamps(paths).await?,
        })
    }
}
impl Now for Fresh {
    fn row_version(&self, place: i64) -> Option<i64> {
        self.versions.get(&place).copied()
    }
    fn stamp(&self, path: &str) -> Option<Stamp> {
        self.stamps.get(path).copied()
    }
    fn has_open_intent(&self, path: &str) -> bool {
        self.open.contains(&collision_key(path))
    }
    fn place_at(&self, path: &str) -> Option<i64> {
        self.registered.get(path).copied()
    }
    fn knows(&self, bytes: &ByteIdentity) -> bool {
        self.known.contains(bytes)
    }
    fn facts(&self, photo: i64) -> Option<PhotoFacts> {
        self.facts.get(&photo).copied()
    }
}

/// The files of places that had ended are there again, perhaps under another name.
async fn bring_back(db: &mut PgConnection, places: &[NewPath<'_>], run: &Run) -> Result<()> {
    if places.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = places.iter().map(|path| path.place).collect();
    let folders: Vec<&str> = places.iter().map(|path| path.folder).collect();
    let names: Vec<&str> = places.iter().map(|path| path.name).collect();
    let done = sqlx::query(
        "WITH n AS (SELECT * FROM unnest($1::bigint[],$2::text[],$3::text[]) n(id,folder,name)),
         was AS (SELECT l.id,l.state,l.relative_directory,l.filename FROM library.photo_locations l JOIN n USING(id)),
         back AS (UPDATE library.photo_locations l SET relative_directory=n.folder,filename=n.name,deleted_at=NULL,
           state=CASE WHEN EXISTS(SELECT FROM library.photo_locations o WHERE o.storage_location_key=l.storage_location_key AND o.state='retained'
            AND library.portable_key(o.relative_path) COLLATE \"C\"=library.portable_path(n.folder,n.name) COLLATE \"C\") THEN 'conflicting' ELSE 'retained' END
          FROM n WHERE l.id=n.id AND l.state IN ('missing','deleted','trashed') RETURNING l.id,l.file_id)
         INSERT INTO library.events(event_type,source_key,occurred_at,actor,file_id,location_id,detail)
         SELECT 'place_moved',gen_random_uuid()::text,clock_timestamp(),$4,back.file_id,back.id,jsonb_build_object('was',was.state,
          'from',jsonb_build_object('folder',coalesce(was.relative_directory,''),'name',was.filename),
          'to',jsonb_build_object('folder',n.folder,'name',n.name)) FROM back JOIN was USING(id) JOIN n USING(id)",
    )
    .bind(ids)
    .bind(folders)
    .bind(names)
    .bind(run.actor)
    .execute(db)
    .await
    .map_err(rule_error)?;
    expect(done.rows_affected(), places.len())
}
async fn set_absences(
    db: &mut PgConnection,
    absences: &[(i64, Option<DateTime<Utc>>)],
) -> Result<()> {
    let (ids, since): (Vec<i64>, Vec<Option<DateTime<Utc>>>) = absences.iter().copied().unzip();
    let done = sqlx::query(
        "UPDATE library.photo_locations l SET absent_at=n.since,asked_at=CASE WHEN n.since IS NULL THEN NULL ELSE asked_at END
         FROM unnest($1::bigint[],$2::timestamptz[]) n(id,since) WHERE l.id=n.id AND l.state<>'filtered'",
    )
    .bind(ids)
    .bind(since)
    .execute(db)
    .await
    .map_err(rule_error)?;
    expect(done.rows_affected(), absences.len())
}
