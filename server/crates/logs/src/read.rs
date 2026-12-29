//! Reading: the lines of every writer in one order, and new ones as they come.
use crate::files::file_name;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl std::str::FromStr for Level {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text.to_ascii_lowercase().as_str() {
            "trace" => Self::Trace,
            "debug" => Self::Debug,
            "info" => Self::Info,
            "warn" => Self::Warn,
            "error" => Self::Error,
            _ => return Err(format!("unknown level {text}")),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub time: DateTime<Utc>,
    pub level: Level,
    /// The writer: the name of its file.
    pub source: String,
    pub fields: Value,
}

impl Entry {
    fn parse(source: &str, line: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(line).ok()?;
        Some(Self {
            time: value["timestamp"].as_str()?.parse().ok()?,
            level: value["level"].as_str()?.parse().ok()?,
            source: source.to_owned(),
            fields: fields(value)?,
        })
    }
}

/// An app keeps them apart. In a line of the server they stand beside what every line has.
fn fields(mut line: Value) -> Option<Value> {
    if let Some(fields) = line.get_mut("fields") {
        return Some(fields.take());
    }
    let all = line.as_object_mut()?;
    for known in ["timestamp", "level", "service", "environment", "version"] {
        all.remove(known);
    }
    Some(line)
}

/// Which lines to show.
#[derive(Debug, Clone)]
pub struct Query {
    pub since: Option<DateTime<Utc>>,
    pub level: Level,
    pub source: Option<String>,
    /// What belongs to this collection job.
    pub job: Option<Uuid>,
    /// Text that the fields contain.
    pub text: Option<String>,
    /// Only the last ones.
    pub last: usize,
}

impl Query {
    fn wants(&self, entry: &Entry) -> bool {
        entry.level >= self.level
            && self.since.is_none_or(|since| entry.time >= since)
            && self.job.is_none_or(|job| {
                let own = entry.fields["trace_id"].as_str();
                own.is_some_and(|own| Uuid::parse_str(own) == Ok(job))
            })
            && self
                .text
                .as_ref()
                .is_none_or(|text| entry.fields.to_string().contains(text.as_str()))
    }
    fn wants_source(&self, source: &str) -> bool {
        self.source.as_ref().is_none_or(|wanted| wanted == source)
    }
}

/// The files of each writer, the oldest first.
fn files(folder: &Path, query: &Query) -> io::Result<BTreeMap<String, Vec<PathBuf>>> {
    let mut found: BTreeMap<String, Vec<(usize, PathBuf)>> = BTreeMap::new();
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(name) = name.strip_suffix(".jsonl") else {
            continue;
        };
        let (source, number) = match name.split_once('.') {
            None => (name, 0),
            Some((source, number)) => match number.parse() {
                Ok(number) => (source, number),
                Err(_) => continue,
            },
        };
        if query.wants_source(source) {
            found
                .entry(source.to_owned())
                .or_default()
                .push((number, entry.path()));
        }
    }
    Ok(found
        .into_iter()
        .map(|(source, mut files)| {
            files.sort_by_key(|(number, _)| std::cmp::Reverse(*number));
            (source, files.into_iter().map(|(_, path)| path).collect())
        })
        .collect())
}

/// The last lines that `query` wants, of every writer, in the order of their time.
pub fn read(folder: &Path, query: &Query) -> io::Result<Vec<Entry>> {
    let mut all = Vec::new();
    for (source, paths) in files(folder, query)? {
        let mut last = VecDeque::new();
        for path in paths {
            let file = match File::open(path) {
                // It was moved on or forgotten in between.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                file => file?,
            };
            let mut reader = BufReader::new(file);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line)? > 0 {
                if let Some(entry) = Entry::parse(&source, &String::from_utf8_lossy(&line))
                    && query.wants(&entry)
                {
                    last.push_back(entry);
                    if last.len() > query.last {
                        last.pop_front();
                    }
                }
                line.clear();
            }
        }
        all.extend(last);
    }
    all.sort_by_key(|entry| entry.time);
    let skip = all.len().saturating_sub(query.last);
    Ok(all.split_off(skip))
}

/// New lines since this was made. Call `more` again and again.
pub struct Follow {
    folder: PathBuf,
    query: Query,
    read: BTreeMap<String, u64>,
}

impl Follow {
    pub fn new(folder: &Path, query: Query) -> io::Result<Self> {
        let mut read = BTreeMap::new();
        for source in files(folder, &query)?.into_keys() {
            let size = size(&folder.join(file_name(&source, 0)))?;
            read.insert(source, size);
        }
        Ok(Self {
            folder: folder.to_owned(),
            query,
            read,
        })
    }
    pub fn more(&mut self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for source in files(&self.folder, &self.query)?.into_keys() {
            let current = self.folder.join(file_name(&source, 0));
            let mut from = self.read.get(&source).copied().unwrap_or(0);
            if size(&current)? < from {
                // A new file was begun: first the rest of the one before it.
                let before = self.folder.join(file_name(&source, 1));
                self.lines(&source, &before, from, &mut entries)?;
                from = 0;
            }
            let read = self.lines(&source, &current, from, &mut entries)?;
            self.read.insert(source, from + read);
        }
        entries.sort_by_key(|entry| entry.time);
        Ok(entries)
    }
    /// Add the whole lines after `from`, and say how many bytes they take.
    fn lines(
        &self,
        source: &str,
        path: &Path,
        from: u64,
        entries: &mut Vec<Entry>,
    ) -> io::Result<u64> {
        let mut file = match File::open(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            file => file?,
        };
        file.seek(SeekFrom::Start(from))?;
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        let whole = data
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |end| end + 1);
        entries.extend(
            String::from_utf8_lossy(&data[..whole])
                .lines()
                .filter_map(|line| Entry::parse(source, line))
                .filter(|entry| self.query.wants(entry)),
        );
        Ok(whole as u64)
    }
}

fn size(path: &Path) -> io::Result<u64> {
    match fs::metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        data => Ok(data?.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::append;
    use serde_json::json;

    fn query() -> Query {
        Query {
            since: None,
            level: Level::Info,
            source: None,
            job: None,
            text: None,
            last: 100,
        }
    }
    fn line(second: u32, level: &str, code: &str) -> String {
        format!(
            "{}\n",
            json!({"timestamp":format!("2026-12-27T00:00:{second:02}Z"),"level":level,"fields":{"code":code}})
        )
    }
    fn codes(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .map(|entry| entry.fields["code"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn lines_of_all_writers_come_in_order_and_filters_apply() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: String| fs::write(folder.path().join(name), text).unwrap();
        write("apis.1.jsonl", line(1, "INFO", "a"));
        write(
            "apis.jsonl",
            line(3, "WARN", "c") + "broken\n" + &line(5, "DEBUG", "e"),
        );
        write(
            "worker.jsonl",
            line(2, "INFO", "b") + &line(4, "ERROR", "d"),
        );
        write("notes.txt", line(0, "INFO", "x"));
        let show = |query: Query| {
            codes(&read(folder.path(), &query).unwrap())
                .into_iter()
                .collect::<String>()
        };
        assert_eq!(show(query()), "abcd");
        assert_eq!(show(Query { last: 2, ..query() }), "cd");
        let level = Level::Warn;
        assert_eq!(show(Query { level, ..query() }), "cd");
        let source = Some("worker".to_owned());
        assert_eq!(show(Query { source, ..query() }), "bd");
        let text = Some("\"c\"".to_owned());
        assert_eq!(show(Query { text, ..query() }), "c");
        let job = Uuid::from_u128(7);
        let of_job = json!({"timestamp":"2026-12-27T00:00:06Z","level":"INFO","event":"f","code":"f","trace_id":job});
        write("ended.jsonl", format!("{of_job}\n"));
        let (job, none) = (Some(job), Some(Uuid::nil()));
        assert_eq!(show(Query { job, ..query() }), "f");
        assert_eq!(
            show(Query {
                job: none,
                ..query()
            }),
            ""
        );
        fs::remove_file(folder.path().join("ended.jsonl")).unwrap();
        let since = Some("2026-12-27T00:00:03Z".parse().unwrap());
        assert_eq!(show(Query { since, ..query() }), "cd");
        assert_eq!(read(&folder.path().join("none"), &query()).unwrap(), []);
    }

    #[test]
    fn following_shows_each_new_line_once_also_across_a_new_file() {
        let folder = tempfile::tempdir().unwrap();
        append(folder.path(), "apis", "INFO", json!({"code":"old"})).unwrap();
        let mut follow = Follow::new(folder.path(), query()).unwrap();
        assert_eq!(follow.more().unwrap(), []);
        append(folder.path(), "apis", "INFO", json!({"code":"new"})).unwrap();
        append(folder.path(), "worker", "INFO", json!({"code":"other"})).unwrap();
        assert_eq!(codes(&follow.more().unwrap()), ["new", "other"]);
        append(folder.path(), "apis", "INFO", json!({"code":"rest"})).unwrap();
        fs::rename(
            folder.path().join("apis.jsonl"),
            folder.path().join("apis.1.jsonl"),
        )
        .unwrap();
        append(folder.path(), "apis", "INFO", json!({"code":"fresh"})).unwrap();
        assert_eq!(codes(&follow.more().unwrap()), ["rest", "fresh"]);
        assert_eq!(follow.more().unwrap(), []);
    }

    #[test]
    fn a_line_is_shown_only_when_it_is_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("apis.jsonl");
        let mut follow = Follow::new(folder.path(), query()).unwrap();
        let text = line(1, "INFO", "a");
        fs::write(&path, &text[..20]).unwrap();
        assert_eq!(follow.more().unwrap(), []);
        fs::write(&path, &text).unwrap();
        assert_eq!(codes(&follow.more().unwrap()), ["a"]);
    }
}
