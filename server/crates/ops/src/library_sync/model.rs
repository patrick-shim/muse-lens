//! What the archive and the database say, and the rule that reconciles them.
//! Pure decisions only. No files, no SQL.
use super::Result;
use muselens_core::photos::media::ByteIdentity;
use muselens_media::pictures::perceptual;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    pub(crate) size: i64,
    pub(crate) mtime_ns: i64,
}
pub(crate) struct Known {
    pub(crate) id: i64,
    pub(crate) seen: Option<Seen>,
    pub(crate) sha256: String,
    pub(crate) complete: bool,
    /// False after a worker could not trust the bytes. Read them again, not the cache.
    pub(crate) verified: bool,
}
pub(crate) struct Unplaced {
    pub(crate) id: i64,
    pub(crate) path: String,
    /// The same bytes already have a registered place in the archive.
    pub(crate) registered: bool,
    pub(crate) key: Key,
}
pub(crate) type Key = (i64, String, String);
pub(crate) struct Facts {
    pub(crate) seen: Seen,
    pub(crate) identity: ByteIdentity,
    pub(crate) row: Value,
}
impl Facts {
    pub(crate) fn lacks_metadata(&self) -> bool {
        self.row["metadata_error"].is_string()
    }
    pub(crate) fn lacks_similarity(&self) -> bool {
        self.row["phash"].is_null()
    }
    pub(crate) fn key(&self) -> Key {
        let i = &self.identity;
        (i.byte_size as i64, i.sha256.clone(), i.blake3.clone())
    }
}
#[derive(Default)]
pub(crate) struct Plan {
    pub(crate) absent: Vec<i64>,
    pub(crate) changed: Vec<i64>,
    /// Same bytes as recorded, but the recorded observation is absent or old.
    pub(crate) refresh: Vec<(i64, String)>,
    pub(crate) relink: Vec<(i64, String)>,
    pub(crate) unplaced: Vec<i64>,
    pub(crate) duplicate: Vec<i64>,
    pub(crate) insert: Vec<String>,
}

/// Mounts differ in timestamp precision, so equality is by whole second.
pub(crate) fn unchanged(a: Seen, b: Seen) -> bool {
    a.size == b.size && a.mtime_ns.div_euclid(1_000_000_000) == b.mtime_ns.div_euclid(1_000_000_000)
}
fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
impl Plan {
    pub(crate) fn decide(
        files: &BTreeMap<String, Seen>,
        facts: &HashMap<String, Facts>,
        known: &HashMap<String, Known>,
        unplaced: &[Unplaced],
    ) -> Self {
        let mut plan = Plan::default();
        let mut fresh = Vec::new();
        for (path, row) in known {
            if !files.contains_key(path) {
                plan.absent.push(row.id);
            }
        }
        for path in files.keys() {
            match (known.get(path), facts.get(path)) {
                (Some(row), Some(facts)) if row.sha256 != facts.identity.sha256 => {
                    plan.changed.push(row.id);
                    fresh.push(path);
                }
                (Some(row), Some(facts))
                    if !row.seen.is_some_and(|old| unchanged(old, facts.seen)) =>
                {
                    plan.refresh.push((row.id, path.clone()));
                }
                (None, _) => fresh.push(path),
                _ => (),
            }
        }
        // Reuse the original location row, so its source links stay attached.
        let mut waiting: HashMap<&Key, Vec<&Unplaced>> = HashMap::new();
        for row in unplaced {
            waiting.entry(&row.key).or_default().push(row);
        }
        // The closest record wins over the whole archive, not the first path.
        let closest: [fn(&str, &str) -> bool; 3] = [
            |old, new| old == new,
            |old, new| name(old) == name(new),
            |_, _| true,
        ];
        for matches in closest {
            fresh.retain(|path| {
                let Some(rows) = facts.get(*path).and_then(|f| waiting.get_mut(&f.key())) else {
                    return true;
                };
                let Some(at) = rows.iter().position(|row| matches(&row.path, path)) else {
                    return true;
                };
                plan.relink.push((rows.remove(at).id, (*path).clone()));
                false
            });
        }
        plan.insert = fresh.into_iter().cloned().collect();
        // Bytes placed by this plan or registered before are not lost.
        let present = facts.values().map(Facts::key).collect::<HashSet<_>>();
        for row in waiting.into_values().flatten() {
            if row.registered || present.contains(&row.key) {
                plan.duplicate.push(row.id);
            } else {
                plan.unplaced.push(row.id);
            }
        }
        plan.duplicate.sort_unstable();
        plan.refresh.sort();
        plan.absent.sort_unstable();
        plan.changed.sort_unstable();
        plan.unplaced.sort_unstable();
        plan.relink.sort();
        plan
    }
    pub(crate) fn token(&self, archive: Uuid, facts: &HashMap<String, Facts>) -> Result<String> {
        let mut hash = Sha256::new();
        hash.update(serde_json::to_vec(&(
            archive,
            perceptual::PROFILE,
            &self.absent,
            &self.changed,
            &self.refresh,
            &self.unplaced,
            &self.duplicate,
            &self.relink,
            &self.insert,
        ))?);
        for (path, facts) in facts.iter().collect::<BTreeMap<_, _>>() {
            hash.update(serde_json::to_vec(&(path, &facts.identity.sha512))?);
        }
        Ok(hex::encode(hash.finalize()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use muselens_media::library::inventory::record;
    pub(crate) const SEEN: Seen = Seen {
        size: 4,
        mtime_ns: 1_000_000_000,
    };
    pub(crate) fn facts(byte: &str) -> Facts {
        let identity = ByteIdentity {
            byte_size: 4,
            sha256: byte.repeat(64),
            sha512: byte.repeat(128),
            blake3: byte.repeat(64),
        };
        Facts {
            seen: SEEN,
            row: record(&identity, None, None),
            identity,
        }
    }
    fn row(id: i64, byte: &str) -> Known {
        Known {
            id,
            seen: Some(SEEN),
            sha256: byte.repeat(64),
            complete: true,
            verified: true,
        }
    }
    #[test]
    fn archive_decides_every_row() {
        let files = [
            "가/same.jpg",
            "가/edited.jpg",
            "가/early.jpg",
            "가/new.jpg",
            "가/touched.jpg",
            "나/copy.jpg",
        ]
        .map(|p| (p.to_owned(), SEEN))
        .into_iter()
        .collect::<BTreeMap<_, _>>();
        let facts = [
            ("가/edited.jpg", "b"),
            ("가/early.jpg", "c"),
            ("가/new.jpg", "d"),
            ("가/touched.jpg", "f"),
            ("나/copy.jpg", "c"),
        ]
        .map(|(p, b)| (p.to_owned(), facts(b)))
        .into_iter()
        .collect::<HashMap<_, _>>();
        let known = [
            ("가/same.jpg", row(1, "a")),
            ("가/edited.jpg", row(2, "a")),
            ("가/gone.jpg", row(3, "a")),
            (
                "가/touched.jpg",
                Known {
                    seen: None,
                    ..row(4, "f")
                },
            ),
        ]
        .map(|(p, r)| (p.to_owned(), r))
        .into_iter()
        .collect::<HashMap<_, _>>();
        let early = [
            (10, "old/other.jpg", "c", false),
            (11, "old/lost.jpg", "e", false),
            (12, "old/copy.jpg", "c", false),
            (13, "old/same.jpg", "a", true),
            (14, "old/third.jpg", "c", false),
        ]
        .map(|(id, path, b, registered)| Unplaced {
            id,
            path: path.into(),
            registered,
            key: (4, b.repeat(64), b.repeat(64)),
        });
        let plan = Plan::decide(&files, &facts, &known, &early);
        assert_eq!(plan.absent, [3]);
        assert_eq!(plan.changed, [2]);
        assert_eq!(plan.unplaced, [11]);
        // The matching name takes its record although another path comes first.
        assert_eq!(
            plan.relink,
            [
                (10, "가/early.jpg".to_owned()),
                (12, "나/copy.jpg".to_owned())
            ]
        );
        assert_eq!(plan.duplicate, [13, 14]);
        assert_eq!(plan.refresh, [(4, "가/touched.jpg".to_owned())]);
        assert_eq!(plan.insert, ["가/edited.jpg", "가/new.jpg"]);
        let id = Uuid::nil();
        let first = plan.token(id, &facts).unwrap();
        assert_ne!(first, Plan::default().token(id, &facts).unwrap());
    }
}
