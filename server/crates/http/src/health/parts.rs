//! What each part of the server looks like to its owner. The words are in `situations`.
use chrono::{DateTime, Duration, Utc};
use muselens_core::{
    base::situations::{Shape, Tone, problem},
    contracts::{
        Timestamp,
        web::{HealthPart, HealthTone, PartHealth, Problem, ProblemSaid},
    },
};
use muselens_postgres::archive::part_facts::PartFacts;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Backup {
    Done(Timestamp),
    /// The same without a lock: nobody kept the recovery key yet.
    Open(Timestamp),
    /// It runs and has not made one yet.
    First,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Facts {
    pub(super) stored: PartFacts,
    /// The owner lets all work stand still.
    pub(super) rests: bool,
    pub(super) backup: Backup,
    /// Gigabytes on the fullest disk of the server.
    pub(super) room: Option<u64>,
}

/// The program that saves photos looks at the archive each minute, and between two large files.
const SILENT_AFTER: Duration = Duration::minutes(15);
/// A slow computer needs minutes for a caption, and a busy one leaves pauses.
const IDLE_AFTER: Duration = Duration::hours(1);

const PARTS: [HealthPart; 5] = [
    HealthPart::Server,
    HealthPart::Database,
    HealthPart::Archive,
    HealthPart::Backup,
    HealthPart::Captions,
];

const fn tone(tone: Tone) -> HealthTone {
    match tone {
        Tone::Ok => HealthTone::Ok,
        Tone::Warn => HealthTone::Warn,
        Tone::Bad => HealthTone::Bad,
    }
}

fn shape(part: HealthPart, facts: &Facts, now: DateTime<Utc>) -> (Shape, u64, Option<Timestamp>) {
    let Facts { stored, .. } = facts;
    let plain = |shape| (shape, 0, None);
    match part {
        HealthPart::Server => facts.room.map_or(plain(Shape::ServerFine), |room| {
            (Shape::ServerRoom, room, None)
        }),
        HealthPart::Database => plain(Shape::DatabaseFine),
        HealthPart::Archive => match stored.archive {
            _ if facts.rests => plain(Shape::ArchiveRests),
            None if stored.has_archive => plain(Shape::ArchiveNew),
            None => plain(Shape::ArchiveNone),
            Some(at) if now - at > SILENT_AFTER => (Shape::ArchiveSilent, 0, Some(at.into())),
            Some(_) => plain(Shape::ArchiveFine),
        },
        HealthPart::Backup => match &facts.backup {
            Backup::Done(at) => (Shape::BackupDone, 0, Some(at.clone())),
            Backup::Open(at) => (Shape::BackupOpen, 0, Some(at.clone())),
            Backup::First => plain(Shape::BackupFirst),
            Backup::Unknown => plain(Shape::BackupUnknown),
        },
        HealthPart::Captions => {
            let last = stored.captioned;
            // The first photo after hours without one needs its time, too.
            let recent = |at: Option<DateTime<Utc>>| at.is_some_and(|at| now - at < IDLE_AFTER);
            let writes = stored.captioning || recent(last) || recent(stored.captions_since);
            let shape = match stored.captions_waiting {
                0 => Shape::CaptionsDone,
                _ if writes || facts.rests => Shape::CaptionsWork,
                _ => Shape::CaptionsIdle,
            };
            (shape, stored.captions_waiting, last.map(Into::into))
        }
    }
}

/// Every part, always in the same order. A part with problems tells the worst of them.
pub(super) fn parts(facts: &Facts, problems: &[Problem], now: DateTime<Utc>) -> Vec<PartHealth> {
    PARTS
        .map(|part| {
            let own = problems.iter().map(|found| (found, problem(found.kind)));
            let own = own.filter(|(_, words)| words.part == Some(part));
            // The first of the worst.
            if let Some((found, words)) = own.min_by_key(|(_, words)| words.tone != Tone::Bad) {
                return PartHealth {
                    part,
                    tone: tone(words.tone),
                    text: words.label.replace("{count}", &grouped(found.count)),
                    at: found.at.clone().filter(|at| at.utc() <= now),
                };
            }
            let (shape, count, at) = shape(part, facts, now);
            let line = shape.line();
            PartHealth {
                part,
                tone: tone(line.tone),
                text: line.text.replace("{count}", &grouped(count)),
                at,
            }
        })
        .into()
}

/// With their words. A new kind has to reach an app from before it in more than general ones.
pub(super) fn said(problems: Vec<Problem>) -> Vec<Problem> {
    let with_words = |found: Problem| {
        let words = problem(found.kind);
        let said = ProblemSaid {
            label: words.label.into(),
            title: words.title.into(),
            text: words.text.into(),
            told_after: words.told_after,
        };
        Problem {
            said: Some(said),
            ..found
        }
    };
    problems.into_iter().map(with_words).collect()
}

/// 12345 as 12,345, like the screens write it.
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let first = digits.len() % 3;
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && place % 3 == first {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use muselens_core::contracts::web::ProblemKind;

    fn facts(now: DateTime<Utc>) -> Facts {
        Facts {
            stored: PartFacts {
                has_archive: true,
                archive: Some(now - Duration::minutes(1)),
                captions_waiting: 0,
                captions_since: None,
                captioned: Some(now - Duration::days(2)),
                captioning: false,
            },
            rests: false,
            backup: Backup::Done((now - Duration::hours(5)).into()),
            room: Some(1234),
        }
    }
    fn found(kind: ProblemKind) -> Problem {
        Problem {
            kind,
            username: None,
            count: 3,
            at: None,
            files: Vec::new(),
            said: None,
        }
    }
    fn of(all: &[PartHealth], part: HealthPart) -> (HealthTone, &str) {
        let one = all.iter().find(|each| each.part == part).unwrap();
        (one.tone, &one.text)
    }

    #[test]
    fn a_healthy_server_tells_every_part_without_a_worry() {
        let now = Utc::now();
        let all = parts(&facts(now), &[], now);
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|part| part.tone == HealthTone::Ok));
        assert!(of(&all, HealthPart::Server).1.contains("1,234GB"));
        let mut open = facts(now);
        open.backup = Backup::Open(now.into());
        let all = parts(&open, &[], now);
        let (tone, text) = of(&all, HealthPart::Backup);
        assert!(tone == HealthTone::Ok && text.contains("recovery-key"));
        assert_eq!([grouped(0), grouped(1234567)], ["0", "1,234,567"]);
        let certificate = [found(ProblemKind::DatabaseCertificate)];
        let all = parts(&facts(now), &certificate, now);
        assert_eq!(of(&all, HealthPart::Database).1, "DB 인증서 3일 남음");
    }

    #[test]
    fn a_problem_belongs_to_its_part_and_the_worst_one_is_told() {
        let now = Utc::now();
        let problems = [
            found(ProblemKind::DamagedPhotos),
            found(ProblemKind::Archive),
            found(ProblemKind::BackupOverdue),
            found(ProblemKind::SkippedPosts),
        ];
        let all = parts(&facts(now), &problems, now);
        assert_eq!(of(&all, HealthPart::Archive).0, HealthTone::Bad);
        assert_eq!(of(&all, HealthPart::Backup).0, HealthTone::Warn);
        assert_eq!(of(&all, HealthPart::Server).0, HealthTone::Ok);
    }

    #[test]
    fn a_silent_program_and_captions_that_nobody_writes_are_seen() {
        let now = Utc::now();
        let mut facts = facts(now);
        facts.stored.archive = Some(now - Duration::minutes(16));
        facts.stored.captions_waiting = 1200;
        facts.stored.captions_since = Some(now - Duration::minutes(61));
        facts.backup = Backup::Unknown;
        let all = parts(&facts, &[], now);
        assert_eq!(of(&all, HealthPart::Archive).0, HealthTone::Bad);
        assert_eq!(of(&all, HealthPart::Backup).0, HealthTone::Warn);
        let (tone, text) = of(&all, HealthPart::Captions);
        assert!(tone == HealthTone::Warn && text.starts_with("1,200장"));
        // The last caption is from days ago, as no photo came since. This one came just now.
        let mut new = facts.clone();
        new.stored.captions_since = Some(now - Duration::minutes(1));
        let all = parts(&new, &[], now);
        assert_eq!(of(&all, HealthPart::Captions).0, HealthTone::Ok);
        // One that holds a photo writes, however long that takes.
        facts.stored.captioning = true;
        let all = parts(&facts, &[], now);
        assert_eq!(of(&all, HealthPart::Captions).0, HealthTone::Ok);
        // The owner let everything rest.
        facts.rests = true;
        let all = parts(&facts, &[], now);
        assert_eq!(of(&all, HealthPart::Archive).0, HealthTone::Ok);
    }
}
