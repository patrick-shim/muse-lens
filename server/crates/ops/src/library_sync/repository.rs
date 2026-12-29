//! All SQL of the library synchronization, as the restricted runtime role.
use super::{
    Result,
    model::{Facts, Known, Seen, Unplaced},
};
use muselens_core::archive::archive_plan::Stamp;
use muselens_media::pictures::perceptual;
use muselens_postgres::{
    archive::inventory::{self, FileRow, Run, split},
    base::connection::SESSION,
};
use serde_json::{Value, json};
use sqlx::{
    PgConnection, PgPool, Postgres, Row, Transaction,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::collections::HashMap;
use uuid::Uuid;

const IDENTITY: &str = include_str!("../../../postgres/sql/compact/identity.sql");
const DIGEST: &str = include_str!("../../../postgres/sql/compact/identity.sha256");
const ACCESS: &str = include_str!("../../../postgres/sql/compact/runtime_access.sql");
const BATCH: usize = 2000;

pub(crate) struct LibraryRepository {
    pool: PgPool,
}
impl LibraryRepository {
    /// Uses the standard PG* variables of the runtime role.
    pub(crate) async fn connect() -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(
                PgConnectOptions::new()
                    .application_name("muselens-sync-library")
                    .options(SESSION),
            )
            .await?;
        // A trial copy is admitted only over a local socket, never on a network.
        let admitted: bool = sqlx::query_scalar(
        "SELECT CASE WHEN inet_server_addr() IS NULL
           THEN true
           ELSE right(current_database(),4)<>'_dev'
            AND EXISTS(SELECT FROM pg_stat_ssl WHERE pid=pg_backend_pid() AND ssl) END
          AND current_setting('server_version_num')::int/10000=18
          AND EXISTS(SELECT FROM library.settings WHERE id=-3 AND category='deployment' AND name='schema'
           AND active AND document->>'sha256'=$1)",
    )
    .bind(DIGEST.trim())
    .fetch_one(&pool)
    .await?;
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL search_path=pg_catalog")
            .execute(&mut *tx)
            .await?;
        let schema: String = sqlx::query_scalar(IDENTITY).fetch_one(&mut *tx).await?;
        let role: bool = sqlx::query_scalar(ACCESS).fetch_one(&mut *tx).await?;
        tx.rollback().await?;
        if !admitted || schema != DIGEST.trim() || !role {
            return Err("database, schema or role differs from this build".into());
        }
        Ok(Self { pool })
    }
    /// The one enabled archive that the server currently trusts.
    pub(crate) async fn archive(&self) -> Result<(String, Uuid)> {
        let mut rows = sqlx::query_as(
            "SELECT location_key,archive_uuid FROM library.storage_roots WHERE enabled AND verification_status='healthy'",
        )
        .fetch_all(&self.pool)
        .await?;
        if rows.len() != 1 {
            return Err("exactly one healthy archive is required".into());
        }
        Ok(rows.remove(0))
    }
    /// One fenced change. Dropping it without commit changes nothing.
    pub(crate) async fn change(&self) -> Result<Change> {
        let mut tx = self.pool.begin().await?;
        fence(&mut tx).await?;
        Ok(Change {
            tx,
            run: Run::new("muselens-sync-library", Uuid::new_v4().to_string()),
        })
    }
    /// The place at every path. Also the places whose path another photo has taken since.
    pub(crate) async fn locations(&self, root: &str) -> Result<(HashMap<String, Known>, Vec<i64>)> {
        let rows = sqlx::query(
        "SELECT l.id,l.relative_path,l.observed_byte_size,l.observed_mtime_ns,p.sha256::text AS sha256,
          p.sha512 IS NOT NULL AND (p.bits_per_channel IS NOT NULL OR p.metadata_error IS NOT NULL) 
          AND EXISTS(SELECT FROM library.photo_hashes h WHERE h.file_id=p.id AND h.hash_profile=$2) AS complete,l.verified_at IS NOT NULL AS verified
         FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
         WHERE l.storage_location_key=$1 AND l.state IN ('retained','conflicting')
         ORDER BY l.state='conflicting',l.id",
    )
    .bind(root)
    .bind(perceptual::PROFILE)
    .fetch_all(&self.pool)
    .await?;
        let mut known = HashMap::with_capacity(rows.len());
        let mut replaced = Vec::new();
        for row in rows {
            let size: Option<i64> = row.try_get("observed_byte_size")?;
            let mtime: Option<i64> = row.try_get("observed_mtime_ns")?;
            let older = known.insert(
                row.try_get("relative_path")?,
                Known {
                    id: row.try_get("id")?,
                    seen: size
                        .zip(mtime)
                        .map(|(size, mtime_ns)| Seen { size, mtime_ns }),
                    sha256: row.try_get("sha256")?,
                    complete: row.try_get("complete")?,
                    verified: row.try_get("verified")?,
                },
            );
            replaced.extend(older.map(|place| place.id));
        }
        Ok((known, replaced))
    }
    pub(crate) async fn unplaced(&self) -> Result<Vec<Unplaced>> {
        sqlx::query(
        "SELECT l.id,l.relative_path AS path,
          EXISTS(SELECT FROM library.photo_locations o JOIN library.storage_roots a ON a.location_key=o.storage_location_key
           WHERE o.file_id=l.file_id AND o.state IN ('retained','conflicting') AND a.enabled) AS registered,p.byte_size,p.sha256::text AS sha256,p.blake3::text AS blake3
         FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
         JOIN library.storage_roots r ON r.location_key=l.storage_location_key
         WHERE r.archive_uuid IS NULL AND l.state IN ('retained','conflicting') ORDER BY l.id",
    )
    .fetch_all(&self.pool)
    .await?
    .into_iter()
    .map(|row| {
        Ok(Unplaced {
            id: row.try_get("id")?,
            path: row.try_get("path")?,
            registered: row.try_get("registered")?,
            key: (row.try_get("byte_size")?, row.try_get("sha256")?, row.try_get("blake3")?),
        })
    })
    .collect()
    }
}
pub(crate) struct Change {
    tx: Transaction<'static, Postgres>,
    run: Run,
}
impl Change {
    /// Every photo this change touches, in one order and before their places, as every other
    /// change does: those of `places`, of files with these bytes and of name collisions.
    pub(crate) async fn lock_photos(
        &mut self,
        root: &str,
        places: &[i64],
        facts: &HashMap<String, Facts>,
    ) -> Result<()> {
        let (sizes, hashes): (Vec<i64>, Vec<&str>) = facts
            .values()
            .map(|f| (f.identity.byte_size as i64, f.identity.sha256.as_str()))
            .unzip();
        sqlx::query(
            "SELECT FROM library.photos WHERE id IN (
              SELECT file_id FROM library.photo_locations WHERE id=ANY($1) OR (storage_location_key=$2 AND state='conflicting')
              UNION SELECT p.id FROM unnest($3::bigint[],$4::text[]) f(size,hash) JOIN library.photos p ON p.byte_size=f.size AND p.sha256::text=f.hash)
             ORDER BY id FOR NO KEY UPDATE",
        )
        .bind(places)
        .bind(root)
        .bind(sizes)
        .bind(hashes)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
    /// The other file of a name collision is gone, so the first one left has the name now.
    pub(crate) async fn end_collisions(&mut self, root: &str) -> Result<()> {
        let first: Vec<i64> = sqlx::query_scalar(
            "SELECT min(l.id) FROM library.photo_locations l WHERE l.storage_location_key=$1 AND l.state='conflicting'
               AND NOT EXISTS(SELECT FROM library.photo_locations o WHERE o.storage_location_key=$1 AND o.state='retained'
                AND library.portable_key(o.relative_path) COLLATE \"C\"=library.portable_key(l.relative_path) COLLATE \"C\")
              GROUP BY library.portable_key(l.relative_path) COLLATE \"C\"",
        )
        .bind(root)
        .fetch_all(&mut *self.tx)
        .await?;
        sqlx::query("UPDATE library.photo_locations SET state='retained' WHERE id=ANY($1)")
            .bind(first)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }
    pub(crate) async fn mark_missing(&mut self, ids: &[i64], reason: &str) -> Result<()> {
        let done = inventory::mark_missing(&mut self.tx, ids, reason, &self.run).await?;
        expect(done, ids.len())
    }
    /// Same bytes at the same place. Only the observation is new.
    pub(crate) async fn refresh(
        &mut self,
        rows: &[(i64, String)],
        facts: &HashMap<String, Facts>,
    ) -> Result<()> {
        let seen = rows
            .iter()
            .map(|(id, path)| {
                let seen = facts.get(path).ok_or("missing facts")?.seen;
                let size = u64::try_from(seen.size)?;
                let modified_ns = seen.mtime_ns;
                Ok((*id, Stamp { size, modified_ns }))
            })
            .collect::<Result<Vec<_>>>()?;
        let done = inventory::refresh(&mut self.tx, &seen, &self.run.now).await?;
        expect(done, rows.len())
    }
    pub(crate) async fn write_photos(&mut self, facts: &HashMap<String, Facts>) -> Result<()> {
        let rows: Vec<Value> = facts.values().map(|facts| facts.row.clone()).collect();
        let (profile, now) = (perceptual::PROFILE, &self.run.now);
        inventory::write_photos(&mut self.tx, &rows, profile, now).await?;
        Ok(())
    }
    /// Files at paths that nothing is registered at.
    pub(crate) async fn add(
        &mut self,
        root: &str,
        paths: &[String],
        facts: &HashMap<String, Facts>,
    ) -> Result<()> {
        let files = paths
            .iter()
            .map(|path| {
                let facts = facts.get(path).ok_or("missing facts")?;
                Ok(FileRow {
                    path,
                    identity: &facts.identity,
                    modified_ns: facts.seen.mtime_ns,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let done = inventory::add_places(&mut self.tx, root, &files, &self.run.now).await?;
        expect(done, files.len())
    }
    /// Early records whose files were found in the archive.
    pub(crate) async fn relink(
        &mut self,
        root: &str,
        rows: &[(i64, String)],
        facts: &HashMap<String, Facts>,
    ) -> Result<()> {
        for batch in rows.chunks(BATCH) {
            let items = batch
            .iter()
            .map(|(id, path)| {
                let f = facts.get(path).ok_or("missing facts")?;
                let (folder, name) = split(path);
                Ok(json!({"id":id,"folder":folder,"name":name,"byte_size":f.identity.byte_size,
                    "sha256":f.identity.sha256,"sha512":f.identity.sha512,"blake3":f.identity.blake3,
                    "mtime":f.seen.mtime_ns}))
            })
            .collect::<Result<Vec<_>>>()?;
            let done = sqlx::query(
            "WITH r AS (SELECT *,row_number() OVER(PARTITION BY library.portable_path(folder,name) COLLATE \"C\" ORDER BY folder COLLATE \"C\",name COLLATE \"C\")>1 AS second
               FROM jsonb_to_recordset($1) AS r(id bigint,folder text,name text,byte_size bigint,sha256 text,sha512 text,blake3 text,mtime bigint)),
             old AS (SELECT l.id,l.storage_location_key,l.relative_directory,l.filename FROM library.photo_locations l JOIN r USING(id)),
             moved AS (
              UPDATE library.photo_locations l SET storage_location_key=$2,relative_directory=r.folder,filename=r.name,
               observed_byte_size=r.byte_size,observed_mtime_ns=r.mtime,verified_at=$3,last_seen_at=$3,
               state=CASE WHEN r.second OR EXISTS(SELECT FROM library.photo_locations o WHERE o.storage_location_key=$2 AND o.state='retained' AND o.id<>l.id
                AND library.portable_key(o.relative_path) COLLATE \"C\"=library.portable_path(r.folder,r.name) COLLATE \"C\") THEN 'conflicting' ELSE 'retained' END
              FROM r,library.photos p WHERE l.id=r.id AND l.state IN ('retained','conflicting') AND p.id=l.file_id
               AND (p.byte_size,p.sha256::text,p.sha512::text,p.blake3::text)=(r.byte_size,r.sha256,r.sha512,r.blake3)
              RETURNING l.id,l.file_id,l.relative_path)
             INSERT INTO library.events(event_type,occurred_at,actor,file_id,location_id,source_key,detail)
             SELECT 'library_sync',clock_timestamp(),'muselens-sync-library',m.file_id,m.id,jsonb_build_array($4::text,m.id)::text,
              jsonb_build_object('action','relinked','relative_path',m.relative_path,'previous',to_jsonb(old)-'id')
             FROM moved m JOIN old USING(id)"
        )
        .bind(Value::from(items))
        .bind(root)
        .bind(&self.run.now)
        .bind(&self.run.id)
        .execute(&mut *self.tx)
        .await?;
            expect(done.rows_affected(), batch.len())?;
        }
        Ok(())
    }
    /// A complete listing was applied: every place that is left in the root has its file.
    pub(crate) async fn clear_absences(&mut self, root: &str) -> Result<()> {
        sqlx::query(
            "UPDATE library.photo_locations SET absent_at=NULL,asked_at=NULL
             WHERE storage_location_key=$1 AND state IN ('retained','conflicting') AND (absent_at IS NOT NULL OR asked_at IS NOT NULL)",
        )
        .bind(root)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
    /// Paths and sizes the library would report once this change commits.
    pub(crate) async fn inventory(&mut self, root: &str) -> Result<Vec<(String, Option<i64>)>> {
        Ok(sqlx::query_as(
        "SELECT l.relative_path,p.byte_size FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
         JOIN library.storage_roots r ON r.location_key=l.storage_location_key
         WHERE l.state IN ('retained','conflicting') AND (l.storage_location_key=$1 OR r.archive_uuid IS NULL)",
    )
    .bind(root)
    .fetch_all(&mut *self.tx)
    .await?)
    }
    /// Exact bytes only. A photo that already has any caption is left alone.
    pub(crate) async fn add_captions(&mut self, snapshot: &str, batch: Vec<Value>) -> Result<u64> {
        Ok(sqlx::query(
            "INSERT INTO library.captions(file_id,origin,caption,details,snapshot_sha256,source_path)
             SELECT DISTINCT ON(p.id) p.id,'import',r.caption,r.details,$2,r.path
             FROM jsonb_to_recordset($1) AS r(path text,hash text,size bigint,caption text,details jsonb)
             JOIN library.photos p ON p.blake3::text=r.hash AND p.byte_size=r.size
             WHERE EXISTS(SELECT FROM library.photo_locations l JOIN library.storage_roots a ON a.location_key=l.storage_location_key
                WHERE l.file_id=p.id AND l.state IN ('retained','conflicting') AND a.enabled)
              AND NOT EXISTS(SELECT FROM library.captions c WHERE c.file_id=p.id)
             ORDER BY p.id,r.path COLLATE \"C\"
             ON CONFLICT(snapshot_sha256,source_path) DO NOTHING",
        )
        .bind(Value::from(batch))
        .bind(snapshot)
        .execute(&mut *self.tx)
        .await?
        .rows_affected())
    }
    pub(crate) async fn photos_without_caption(&mut self) -> Result<i64> {
        Ok(sqlx::query_scalar(
        "SELECT count(DISTINCT l.file_id) FROM library.photo_locations l JOIN library.storage_roots a ON a.location_key=l.storage_location_key
         WHERE l.state IN ('retained','conflicting') AND a.enabled AND NOT EXISTS(SELECT FROM library.captions c WHERE c.file_id=l.file_id)",
    )
    .fetch_one(&mut *self.tx)
    .await?)
    }
    /// Record the run and make the whole change visible at once.
    pub(crate) async fn commit(mut self, summary: &Value) -> Result<()> {
        sqlx::query(
            "INSERT INTO library.events(event_type,occurred_at,actor,source_key,detail)
             VALUES('library_sync_run',clock_timestamp(),'muselens-sync-library',$1,$2)",
        )
        .bind(&self.run.id)
        .bind(summary)
        .execute(&mut *self.tx)
        .await?;
        self.tx.commit().await?;
        Ok(())
    }
}
async fn fence(db: &mut PgConnection) -> Result<()> {
    sqlx::raw_sql("SET LOCAL lock_timeout='5s'; SET LOCAL statement_timeout='15min'")
        .execute(&mut *db)
        .await?;
    // Same order as other administrative operations.
    for key in [
        muselens_postgres::base::schema::OPERATION_LOCK,
        1_144_711_904_i64,
        1_144_711_905_i64,
    ] {
        let held: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
            .bind(key)
            .fetch_one(&mut *db)
            .await?;
        if !held {
            return Err("admission busy".into());
        }
    }
    let busy: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM library.job_runs WHERE state IN ('leased','running'))
          OR EXISTS(SELECT FROM library.processing_tasks WHERE
           (kind IN ('publish','verify') AND state IN ('queued','leased','processing','publishing','retry_wait'))
           OR (kind='move' AND state IN ('waiting','processing'))
           OR (kind IN ('archive_scan','dedupe') AND state='processing' AND lease_expires_at>transaction_timestamp())
           OR (kind='caption' AND state='leased' AND lease_expires_at>transaction_timestamp())
           OR (kind='upload' AND state IN ('declared','uploading','staged','processing','publishing')))",
    )
    .fetch_one(&mut *db)
    .await?;
    if busy {
        Err("active work".into())
    } else {
        Ok(())
    }
}
fn expect(done: u64, wanted: usize) -> Result<()> {
    if done == wanted as u64 {
        return Ok(());
    }
    Err("inventory changed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_media::base::bytes::hash_bytes;
    use muselens_media::library::inventory::record;

    fn facts(files: &[(&str, &str)]) -> HashMap<String, Facts> {
        files
            .iter()
            .map(|(path, bytes)| {
                let identity = hash_bytes(bytes.as_bytes()).unwrap();
                let seen = Seen {
                    size: bytes.len() as i64,
                    mtime_ns: 1,
                };
                let row = record(&identity, None, None);
                let facts = Facts {
                    seen,
                    identity,
                    row,
                };
                ((*path).to_owned(), facts)
            })
            .collect()
    }
    async fn known(library: &LibraryRepository, path: &str) -> i64 {
        library.locations("sync").await.unwrap().0[path].id
    }
    /// file ID, whether it has a time of arrival, how it came, and whether it is removed.
    async fn photo(library: &LibraryRepository, bytes: &str) -> (i64, bool, String, bool) {
        sqlx::query_as(
            "SELECT p.id,p.added_at IS NOT NULL,p.added_via,s.removed FROM library.photos p
             JOIN library.photo_presence s ON s.file_id=p.id WHERE p.sha256::text=$1",
        )
        .bind(hash_bytes(bytes.as_bytes()).unwrap().sha256)
        .fetch_one(&library.pool)
        .await
        .unwrap()
    }

    #[tokio::test]
    #[ignore = "Requires explicit disconnected PostgreSQL 18 compact fixture socket"]
    async fn library_sync_keeps_arrivals_absences_and_removals() {
        let library = LibraryRepository::connect().await.unwrap();
        let first = facts(&[
            ("a/1.jpg", "one"),
            ("a/2.jpg", "two"),
            ("b/copy.jpg", "two"),
        ]);
        let new = |path: &str| path.to_owned();
        let mut change = library.change().await.unwrap();
        change.write_photos(&first).await.unwrap();
        change
            .add(
                "sync",
                &[new("a/1.jpg"), new("a/2.jpg"), new("b/copy.jpg")],
                &first,
            )
            .await
            .unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        for bytes in ["one", "two"] {
            let (_, arrived, via, removed) = photo(&library, bytes).await;
            assert!(arrived && via == "owner" && !removed);
        }

        // A worker did not find 1, and the scanner missed 2 once. The listing finds 1.
        sqlx::query("UPDATE library.photo_locations SET absent_at=now(),asked_at=now()")
            .execute(&library.pool)
            .await
            .unwrap();
        let (one, two) = (
            known(&library, "a/1.jpg").await,
            known(&library, "a/2.jpg").await,
        );
        let mut change = library.change().await.unwrap();
        change.mark_missing(&[two], "absent").await.unwrap();
        change
            .refresh(&[(one, "a/1.jpg".into())], &first)
            .await
            .unwrap();
        change.clear_absences("sync").await.unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        let open: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM library.photo_locations WHERE absent_at IS NOT NULL OR asked_at IS NOT NULL",
        )
        .fetch_one(&library.pool)
        .await
        .unwrap();
        assert_eq!(open, 0);
        assert!(!photo(&library, "two").await.3, "the copy is there");

        // The last copy goes, and later the photo comes back. It arrived only once.
        let copy = known(&library, "b/copy.jpg").await;
        let mut change = library.change().await.unwrap();
        change.mark_missing(&[copy], "absent").await.unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        assert!(photo(&library, "two").await.3);
        let arrival = "SELECT added_at::text FROM library.photos WHERE id=$1";
        let id = photo(&library, "two").await.0;
        let before: String = sqlx::query_scalar(arrival)
            .bind(id)
            .fetch_one(&library.pool)
            .await
            .unwrap();
        let mut change = library.change().await.unwrap();
        change.add("sync", &[new("a/2.jpg")], &first).await.unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        let after: String = sqlx::query_scalar(arrival)
            .bind(id)
            .fetch_one(&library.pool)
            .await
            .unwrap();
        assert_eq!(before, after);
        assert!(!photo(&library, "two").await.3);

        // An early record finds its file while its old place on the NAS has ended.
        sqlx::query("UPDATE library.photo_locations SET state='missing' WHERE relative_path='a/2.jpg' AND state='retained'")
            .execute(&library.pool)
            .await
            .unwrap();
        let early: i64 = sqlx::query_scalar(
            "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,last_seen_at)
             VALUES($1,'early','a','2.jpg','retained','x','x') RETURNING id",
        )
        .bind(id)
        .fetch_one(&library.pool)
        .await
        .unwrap();
        assert!(photo(&library, "two").await.3, "a record is no file");
        assert_eq!(library.unplaced().await.unwrap().len(), 1);
        // The other bytes at A/2.jpg came first, so the found file has a name collision.
        let other = facts(&[("a/2.JPG", "three")]);
        let mut change = library.change().await.unwrap();
        change.lock_photos("sync", &[early], &other).await.unwrap();
        change.write_photos(&other).await.unwrap();
        change.add("sync", &[new("a/2.JPG")], &other).await.unwrap();
        change
            .relink("sync", &[(early, "a/2.jpg".into())], &first)
            .await
            .unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        assert!(!photo(&library, "two").await.3, "found");

        // A worker found other bytes at the path of 1 and could not end the old place.
        let newer: i64 = sqlx::query_scalar(
            "INSERT INTO library.photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,last_seen_at)
             VALUES($1,'sync','a','1.jpg','conflicting','x','x') RETURNING id",
        )
        .bind(photo(&library, "three").await.0)
        .fetch_one(&library.pool)
        .await
        .unwrap();
        let (places, replaced) = library.locations("sync").await.unwrap();
        assert_eq!((places["a/1.jpg"].id, replaced), (newer, vec![one]));
        let mut change = library.change().await.unwrap();
        change.mark_missing(&[newer], "absent").await.unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        assert!(library.locations("sync").await.unwrap().1.is_empty());

        // Two files whose names differ only in case. The second has no name of its own.
        let pair = facts(&[("a/X.jpg", "x"), ("a/x.jpg", "y"), ("a/y.jpg", "y")]);
        let state = |path: &'static str| {
            sqlx::query_scalar::<_, String>(
                "SELECT state FROM library.photo_locations WHERE relative_path=$1 AND state<>'missing'",
            )
            .bind(path)
            .fetch_one(&library.pool)
        };
        assert_eq!(state("a/2.jpg").await.unwrap(), "conflicting");
        let mut change = library.change().await.unwrap();
        change.write_photos(&pair).await.unwrap();
        change
            .add("sync", &[new("a/X.jpg"), new("a/x.jpg")], &pair)
            .await
            .unwrap();
        assert!(
            change
                .inventory("sync")
                .await
                .unwrap()
                .iter()
                .any(|row| row.0 == "a/x.jpg")
        );
        change.commit(&json!({"action":"test"})).await.unwrap();
        assert_eq!(state("a/X.jpg").await.unwrap(), "retained");
        assert_eq!(state("a/x.jpg").await.unwrap(), "conflicting");
        let first = known(&library, "a/X.jpg").await;
        let mut change = library.change().await.unwrap();
        change.mark_missing(&[first], "absent").await.unwrap();
        change.end_collisions("sync").await.unwrap();
        change.commit(&json!({"action":"test"})).await.unwrap();
        assert_eq!(state("a/x.jpg").await.unwrap(), "retained");
        assert!(photo(&library, "x").await.3);

        // An open move is active work.
        sqlx::query("SELECT library.request_move($1,'standard_name','a','new.jpg','test',false)")
            .bind(one)
            .execute(&library.pool)
            .await
            .unwrap();
        assert!(library.change().await.is_err());
    }
}
