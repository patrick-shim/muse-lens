//! Captions made elsewhere, read from a closed SQLite snapshot.
use super::Result;
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Yields the stored form of each caption, bound to exact photo bytes.
pub(crate) trait CaptionSource {
    /// Identifies the exact input in every imported caption.
    fn snapshot(&self) -> &str;
    /// The next rows in path order after the given path.
    fn page(&self, after: &str) -> Result<Page>;
}
#[derive(Default)]
pub(crate) struct Page {
    pub(crate) rows: Vec<Value>,
    pub(crate) unusable: usize,
    /// Pass to the following call. None after the final page.
    pub(crate) last: Option<String>,
}
pub(crate) struct SqliteCaptions {
    db: Connection,
    digest: String,
}
impl SqliteCaptions {
    pub(crate) fn open(path: &Path, expected: &str) -> Result<Self> {
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut side = path.as_os_str().to_owned();
            side.push(suffix);
            if Path::new(&side).exists() {
                return Err("caption snapshot is still open elsewhere".into());
            }
        }
        let mut hash = Sha256::new();
        std::io::copy(&mut std::fs::File::open(path)?, &mut hash)?;
        let digest = hex::encode(hash.finalize());
        if digest != expected {
            return Err("caption snapshot differs from the expected digest".into());
        }
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { db, digest })
    }
}
fn caption(row: &Row) -> rusqlite::Result<Option<Value>> {
    let path: String = row.get("path")?;
    let hash: String = row.get("blake3")?;
    let size: Option<i64> = row.get("size_bytes")?;
    let summary: Option<String> = row.get("summary")?;
    let description: Option<String> = row.get("description")?;
    let raw: Option<String> = row.get("caption_json")?;
    let structured = raw
        .as_deref()
        .and_then(|v| serde_json::from_str::<Value>(v).ok())
        .filter(Value::is_object);
    let text = [&description, &summary]
        .into_iter()
        .flatten()
        .find(|v| !v.trim().is_empty());
    let (Some(structured), Some(text), Some(size)) = (structured, text, size.filter(|v| *v > 0))
    else {
        return Ok(None);
    };
    let lower = |c: u8| matches!(c, b'0'..=b'9' | b'a'..=b'f');
    if path.trim().is_empty() || hash.len() != 64 || !hash.bytes().all(lower) {
        return Ok(None);
    }
    let body = json!({"path":path,"hash":hash,"size":size,"caption":text,"details":{
        "windows_path":row.get::<_, Option<String>>("windows_path")?,
        "width":row.get::<_, Option<i64>>("width")?,"height":row.get::<_, Option<i64>>("height")?,
        "phash_hex":row.get::<_, Option<String>>("phash_hex")?,
        "people_count":row.get::<_, Option<i64>>("people_count")?,
        "scene_tags":row.get::<_, Option<String>>("scene_tags")?,
        "summary":summary,"description":description,"caption_json":structured,
        "caption_json_raw":raw,"blake3":hash,"size_bytes":size}});
    // PostgreSQL cannot store NUL in text or jsonb.
    Ok((!body.to_string().contains("\\u0000")).then_some(body))
}
impl CaptionSource for SqliteCaptions {
    fn snapshot(&self) -> &str {
        &self.digest
    }
    fn page(&self, after: &str) -> Result<Page> {
        let mut query = self.db.prepare_cached(
            "SELECT path,windows_path,width,height,size_bytes,blake3,phash_hex,people_count,
             summary,description,scene_tags,caption_json FROM assets WHERE path>?1 ORDER BY path LIMIT 500",
        )?;
        let mut page = Page::default();
        let rows = query.query_map([after], |row| {
            Ok((row.get::<_, String>("path")?, caption(row)?))
        })?;
        for row in rows {
            let (path, body) = row?;
            page.last = Some(path);
            match body {
                Some(body) => page.rows.push(body),
                None => page.unusable += 1,
            }
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_form_is_exact_and_unusable_rows_are_counted() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("captions.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE assets(path TEXT PRIMARY KEY,windows_path TEXT,width INTEGER,height INTEGER,
              size_bytes INTEGER,blake3 TEXT,phash_hex TEXT,people_count INTEGER,summary TEXT,
              description TEXT,scene_tags TEXT,caption_json TEXT)",
        )
        .unwrap();
        for (name, text, json) in [
            ("사진/1.jpg", "  Blue wall.  ", r#"{"count":1}"#),
            ("사진/2.jpg", " ", r#"{"count":1}"#),
            ("사진/3.jpg", "Text", "{"),
        ] {
            db.execute(
                "INSERT INTO assets VALUES(?1,'',1,2,14,?2,'00',1,NULL,?3,'day',?4)",
                [name, &"a".repeat(64), text, json],
            )
            .unwrap();
        }
        drop(db);
        assert!(SqliteCaptions::open(&path, &"0".repeat(64)).is_err());
        let digest = hex::encode(Sha256::digest(std::fs::read(&path).unwrap()));
        let source = SqliteCaptions::open(&path, &digest).unwrap();
        let page = source.page("").unwrap();
        assert_eq!((page.rows.len(), page.unusable), (1, 2));
        assert_eq!(page.rows[0]["caption"], "  Blue wall.  ");
        assert_eq!(
            page.rows[0]["details"]["caption_json"]["count"].to_string(),
            "1"
        );
        assert_eq!(
            page.rows[0]["details"]["caption_json_raw"],
            r#"{"count":1}"#
        );
        assert!(source.page(&page.last.unwrap()).unwrap().last.is_none());
    }
}
