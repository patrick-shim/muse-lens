//! Inspection results between a preview and its apply.
use super::{
    Result,
    model::{Facts, Seen},
};
use muselens_core::photos::media::ByteIdentity;
use muselens_media::pictures::perceptual;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io::{BufRead, Write},
    path::{Path, PathBuf},
};

/// Preview results kept beside the reviewed plan, so apply reads nothing twice.
/// An entry counts only for the same profile, size and exact timestamp.
pub(crate) struct InspectionCache {
    path: PathBuf,
}
impl InspectionCache {
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
        }
    }
    pub(crate) fn remember(&self, facts: &HashMap<String, Facts>) -> Result<()> {
        let temporary = self.path.with_extension("tmp");
        let mut out = std::io::BufWriter::new(std::fs::File::create(&temporary)?);
        writeln!(out, "{}", json!(perceptual::PROFILE))?;
        for (name, f) in facts {
            writeln!(
                out,
                "{}",
                json!([name, f.seen.size, f.seen.mtime_ns, f.row])
            )?;
        }
        out.into_inner().map_err(|_| "cache write")?.sync_all()?;
        std::fs::rename(temporary, &self.path)?;
        Ok(())
    }
    pub(crate) fn recall(&self, files: &BTreeMap<String, Seen>) -> Result<HashMap<String, Facts>> {
        let file = match std::fs::File::open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
            Err(e) => return Err(e.into()),
        };
        let mut lines = std::io::BufReader::new(file).lines();
        let profile = lines.next().transpose()?.unwrap_or_default();
        let mut facts = HashMap::new();
        if serde_json::from_str::<String>(&profile).ok().as_deref() != Some(perceptual::PROFILE) {
            return Ok(facts);
        }
        for line in lines {
            let (name, size, mtime_ns, row): (String, i64, i64, Value) =
                serde_json::from_str(&line?)?;
            let seen = Seen { size, mtime_ns };
            if files.get(&name) != Some(&seen) {
                continue;
            }
            let text = |key: &str| row[key].as_str().map(str::to_owned).ok_or("cache row");
            let identity = ByteIdentity {
                byte_size: u64::try_from(size)?,
                sha256: text("sha256")?,
                sha512: text("sha512")?,
                blake3: text("blake3")?,
            };
            identity.validate()?;
            facts.insert(
                name,
                Facts {
                    seen,
                    identity,
                    row,
                },
            );
        }
        Ok(facts)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::model::tests::{SEEN, facts},
        *,
    };
    #[test]
    fn cache_is_bound_to_the_exact_file() {
        let root = tempfile::tempdir().unwrap();
        let cache = InspectionCache::new(&root.path().join("cache"));
        let found = [("가/a.jpg", "a"), ("가/b.jpg", "b"), ("가/c.jpg", "c")]
            .map(|(p, b)| (p.to_owned(), facts(b)))
            .into_iter()
            .collect();
        cache.remember(&found).unwrap();
        let later = Seen {
            mtime_ns: SEEN.mtime_ns + 1,
            ..SEEN
        };
        let files = [
            ("가/a.jpg".to_owned(), SEEN),
            ("가/b.jpg".to_owned(), later),
        ]
        .into();
        let kept = cache.recall(&files).unwrap();
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["가/a.jpg"]);
        assert_eq!(kept["가/a.jpg"].identity, found["가/a.jpg"].identity);
        assert_eq!(kept["가/a.jpg"].row, found["가/a.jpg"].row);
    }
}
