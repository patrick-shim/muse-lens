//! Writing: a file of bounded size, then a few older ones, then nothing.
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const FILE_BYTES: u64 = 10 * 1024 * 1024;
const OLDER_FILES: usize = 9;
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// One file holds no longer time, so a quiet writer forgets, too.
const FILE_TIME: Duration = Duration::from_secs(3 * 24 * 60 * 60);

/// The current file of `source`, or an older one: the larger the number, the older.
pub(crate) fn file_name(source: &str, older: usize) -> String {
    match older {
        0 => format!("{source}.jsonl"),
        number => format!("{source}.{number}.jsonl"),
    }
}

/// The log file of one writer. It is opened with the first line, so a process that says
/// nothing leaves nothing.
pub struct LogFile(State);

struct Open {
    file: File,
    size: u64,
    /// The time of its first line.
    begun: SystemTime,
}

struct State {
    folder: PathBuf,
    source: String,
    limit: u64,
    open: Option<Open>,
    lost: Option<Lost>,
}
/// Lines that could not be written since the last one that was.
struct Lost {
    lines: u64,
    since: String,
}

impl LogFile {
    pub fn new(folder: &Path, source: &str) -> Self {
        Self::with_limit(folder, source, FILE_BYTES)
    }
    fn with_limit(folder: &Path, source: &str, limit: u64) -> Self {
        Self(State {
            folder: folder.to_owned(),
            source: source.to_owned(),
            limit,
            open: None,
            lost: None,
        })
    }
}

impl State {
    /// Tries again with every line: a full disk or a missing folder passes. Then the log says
    /// first how much of it is missing.
    fn write(&mut self, line: &[u8]) -> io::Result<()> {
        let gap = self.lost.as_ref().map(|Lost { lines, since }| {
            let fields = json!({"code": "log_lines_lost", "lines": lines, "since": since});
            line_of("WARN", &fields)
        });
        let written = gap
            .map_or(Ok(()), |gap| self.add(gap.as_bytes()))
            .and_then(|()| {
                self.lost = None;
                self.add(line)
            });
        if written.is_err() {
            self.open = None;
            let lost = self.lost.get_or_insert_with(|| Lost {
                lines: 0,
                since: now(),
            });
            lost.lines += 1;
        }
        written
    }
    fn add(&mut self, line: &[u8]) -> io::Result<()> {
        let added = line.len() as u64;
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.size + added > self.limit || too_old(open.begun))
        {
            self.open = None;
        }
        if self.open.is_none() {
            self.open = Some(self.open_file(added)?);
        }
        if let Some(open) = &mut self.open {
            // One write per line keeps lines whole when two processes share a file.
            open.file.write_all(line).inspect_err(|_| {
                // A disk that is full in the middle of a line. Two processes never share it then.
                let _ = open.file.set_len(open.size);
            })?;
            open.size += added;
        }
        Ok(())
    }
    fn open_file(&self, added: u64) -> io::Result<Open> {
        create_private_folder(&self.folder)?;
        let path = self.folder.join(file_name(&self.source, 0));
        let size = fs::metadata(&path).map_or(0, |data| data.len());
        let mut begun = SystemTime::now();
        if size > 0 {
            let first = first_time(&path)?;
            if size + added > self.limit || too_old(first) {
                self.make_room()?;
            } else {
                begun = first;
            }
        }
        self.forget_old();
        let file = private_append(&path)?;
        let size = file.metadata()?.len();
        Ok(Open { file, size, begun })
    }
    fn make_room(&self) -> io::Result<()> {
        for number in (0..OLDER_FILES).rev() {
            let from = self.folder.join(file_name(&self.source, number));
            let to = self.folder.join(file_name(&self.source, number + 1));
            match fs::rename(from, to) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
    fn forget_old(&self) {
        let now = SystemTime::now();
        for number in 1..=OLDER_FILES {
            let path = self.folder.join(file_name(&self.source, number));
            let old = fs::metadata(&path)
                .and_then(|data| data.modified())
                .is_ok_and(|time| {
                    now.duration_since(time)
                        .is_ok_and(|age| age > KEEP - FILE_TIME)
                });
            if old {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn too_old(begun: SystemTime) -> bool {
    begun.elapsed().is_ok_and(|age| age > FILE_TIME)
}

/// The time of the first line. One that tells no time counts as old.
fn first_time(path: &Path) -> io::Result<SystemTime> {
    let mut line = Vec::new();
    BufReader::new(File::open(path)?.take(64 * 1024)).read_until(b'\n', &mut line)?;
    let line: Value = serde_json::from_slice(&line).unwrap_or_default();
    let time = line["timestamp"].as_str().unwrap_or_default();
    Ok(chrono::DateTime::parse_from_rfc3339(time).map_or(SystemTime::UNIX_EPOCH, Into::into))
}

fn create_private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

fn private_append(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Write for LogFile {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        let _ = self.0.write(line);
        Ok(line.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}
fn line_of(level: &str, fields: &Value) -> String {
    let line = json!({"timestamp": now(), "level": level, "fields": fields});
    format!("{line}\n")
}

/// Add one line for a writer that has no `tracing`, in the same shape.
pub fn append(folder: &Path, source: &str, level: &str, fields: Value) -> io::Result<()> {
    let line = line_of(level, &fields);
    LogFile::new(folder, source).0.write(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_stays_within_its_limit_and_only_a_few_older_ones_remain() {
        let folder = tempfile::tempdir().unwrap();
        let mut log = LogFile::with_limit(&folder.path().join("logs"), "apis", 100);
        for number in 0..60 {
            log.write_all(format!("{number:029}\n").as_bytes()).unwrap();
        }
        let folder = folder.path().join("logs");
        let mut names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 1 + OLDER_FILES);
        for name in &names {
            assert!(fs::metadata(folder.join(name)).unwrap().len() <= 100);
        }
        let newest = fs::read_to_string(folder.join("apis.jsonl")).unwrap();
        assert!(newest.ends_with("59\n"));
        let before = fs::read_to_string(folder.join("apis.1.jsonl")).unwrap();
        assert!(before.ends_with("56\n"), "{before}");
    }

    #[test]
    fn old_files_are_forgotten_and_others_are_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["apis.1.jsonl", "apis.2.jsonl", "worker.1.jsonl"] {
            fs::write(folder.path().join(name), "x\n").unwrap();
        }
        let long_ago = SystemTime::now() - KEEP - Duration::from_secs(60);
        for name in ["apis.2.jsonl", "worker.1.jsonl"] {
            File::options()
                .write(true)
                .open(folder.path().join(name))
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }
        append(folder.path(), "apis", "INFO", json!({"code":"started"})).unwrap();
        assert!(folder.path().join("apis.1.jsonl").exists());
        assert!(!folder.path().join("apis.2.jsonl").exists());
        assert!(folder.path().join("worker.1.jsonl").exists());
    }

    #[test]
    fn a_quiet_writer_begins_a_new_file_and_forgets() {
        let folder = tempfile::tempdir().unwrap();
        let path = |older| folder.path().join(file_name("cli", older));
        let line = |days| {
            let time = chrono::Utc::now() - chrono::TimeDelta::days(days);
            format!(
                "{}\n",
                json!({"timestamp": time, "level": "INFO", "fields": {}})
            )
        };
        fs::write(path(0), line(2)).unwrap();
        append(folder.path(), "cli", "INFO", json!({})).unwrap();
        assert!(!path(1).exists());
        fs::write(path(0), line(4)).unwrap();
        append(folder.path(), "cli", "INFO", json!({})).unwrap();
        assert_eq!(fs::read_to_string(path(0)).unwrap().lines().count(), 1);
        assert!(path(1).exists());
    }

    #[test]
    fn a_folder_that_cannot_be_written_never_fails_the_writer() {
        let folder = tempfile::tempdir().unwrap();
        let blocked = folder.path().join("file");
        fs::write(&blocked, "").unwrap();
        let mut log = LogFile::new(&blocked.join("logs"), "apis");
        for number in 0..3 {
            log.write_all(format!("{number}\n").as_bytes()).unwrap();
        }
        // It can be written again, and tells what is missing. Only once.
        fs::remove_file(&blocked).unwrap();
        for number in 3..5 {
            log.write_all(format!("{number}\n").as_bytes()).unwrap();
        }
        let said = fs::read_to_string(blocked.join("logs").join("apis.jsonl")).unwrap();
        let (gap, rest) = said.split_once('\n').unwrap();
        assert_eq!(rest, "3\n4\n");
        let gap: Value = serde_json::from_str(gap).unwrap();
        assert_eq!(gap["fields"]["code"], "log_lines_lost");
        assert_eq!(gap["fields"]["lines"], 3);
        assert!(gap["fields"]["since"].as_str() <= gap["timestamp"].as_str());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_files() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let logs = folder.path().join("logs");
        append(&logs, "cli", "INFO", json!({})).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&logs), 0o700);
        assert_eq!(mode(&logs.join("cli.jsonl")), 0o600);
    }
}
