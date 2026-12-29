//! The words of `muselens_core::base::situations` for the screens.
use muselens_core::{
    base::situations::{
        CLAIM_WAITS, Folder, NEXT_TRIES, News, Refusal, Situation, Skip, Start, Trial, Unread,
        Unwritten, Words, next_try, pace_wait, part_name, problem, told_after, waiting,
    },
    contracts::web::{HealthPart, PaceReason, ProblemKind, WaitReason},
};
use serde_json::{Map, Value, json};

use crate::typescript::HEADER;

const TYPES: &str = r#"import type { HealthPart, NextTry, PaceReason, ProblemKind, WaitReason } from './web-v1';

export type Words = {
  tone: 'ok' | 'warn' | 'bad';
  title: string;
  /** `{when}` stands for a time such as "07:20에". */
  doing: string;
  /** Left out when there is nothing for the owner to do. */
  youCan?: string;
  /** The same for Windows, where the owner does something else there. */
  onWindows?: string;
};
"#;

const WAITS: [WaitReason; 10] = [
    WaitReason::ArchiveUnavailable,
    WaitReason::ProfileOff,
    WaitReason::RateLimited,
    WaitReason::SignedOut,
    WaitReason::Restricted,
    WaitReason::Paused,
    WaitReason::Saving,
    WaitReason::ComputerNotAnswering,
    WaitReason::Scheduled,
    WaitReason::WaitingForComputer,
];
const PACES: [PaceReason; 4] = [
    PaceReason::Limit,
    PaceReason::Rest,
    PaceReason::SlowDown,
    PaceReason::Stopped,
];

const PROBLEMS: [ProblemKind; 21] = [
    ProblemKind::FailedJob,
    ProblemKind::FailedPhotos,
    ProblemKind::Archive,
    ProblemKind::DatabaseCertificate,
    ProblemKind::DatabaseCertificateEnded,
    ProblemKind::DatabaseFull,
    ProblemKind::DatabaseReadOnly,
    ProblemKind::KeptNames,
    ProblemKind::BackupOverdue,
    ProblemKind::BackupCopyOverdue,
    ProblemKind::ServerDiskFull,
    ProblemKind::ArchiveFull,
    ProblemKind::WorkStuck,
    ProblemKind::SkippedPosts,
    ProblemKind::DamagedPhotos,
    ProblemKind::MissingFiles,
    ProblemKind::DamagedFiles,
    ProblemKind::SmallPhotos,
    ProblemKind::ArchiveSlow,
    ProblemKind::ArchiveCheckFailed,
    ProblemKind::ChosenLate,
];

const PARTS: [HealthPart; 5] = [
    HealthPart::Server,
    HealthPart::Database,
    HealthPart::Archive,
    HealthPart::Backup,
    HealthPart::Captions,
];

fn said(words: Words) -> Value {
    let mut said = json!({"tone": words.tone.name(), "title": words.title, "doing": words.doing});
    if let Some(can) = words.you_can {
        said["youCan"] = can.into();
    }
    if let Some(can) = words.on_windows {
        said["onWindows"] = can.into();
    }
    said
}

/// A list with one entry per value. A value that is missing in it fails the type check of
/// the screens, because each list is a `Record` of the type.
fn list<T: Copy>(
    all: &[T],
    name: impl Fn(T) -> Value,
    entry: impl Fn(T) -> Value,
) -> Result<String, String> {
    let mut list = Map::new();
    for each in all {
        match name(*each) {
            Value::String(name) => list.insert(name, entry(*each)),
            _ => return Err("A situation has no plain name.".into()),
        };
    }
    serde_json::to_string_pretty(&list).map_err(|error| error.to_string())
}

pub fn file() -> Result<String, String> {
    let waits = list(
        &WAITS,
        |reason| json!(reason),
        |reason| {
            let shown = |timed| {
                let shown = waiting(reason, timed);
                json!({"label": shown.label, "situation": shown.situation.name()})
            };
            json!({"timed": shown(true), "open": shown(false)})
        },
    )?;
    let names: Vec<_> = Situation::ALL
        .iter()
        .map(|situation| format!("\n  | '{}'", situation.name()))
        .collect();
    let situations = list(
        Situation::ALL,
        |each| each.name().into(),
        |each| said(each.words()),
    )?;
    let refusals = list(
        Refusal::ALL,
        |each| each.name().into(),
        |each| said(each.words()),
    )?;
    let folders = list(
        Folder::ALL,
        |each| each.name().into(),
        |each| said(each.words()),
    )?;
    let starts = list(
        Start::ALL,
        |each| each.name().into(),
        |each| said(each.words()),
    )?;
    let trials = list(
        Trial::ALL,
        |each| each.name().into(),
        |each| said(each.words()),
    )?;
    let unread = list(
        Unread::ALL,
        |each| each.name().into(),
        |each| said(each.words()),
    )?;
    let paces = list(
        &PACES,
        |reason| json!(reason),
        |each| pace_wait(each).name().into(),
    )?;
    let claims = list(
        &CLAIM_WAITS,
        |(name, _)| name.into(),
        |(_, situation)| situation.name().into(),
    )?;
    let news = list(
        News::ALL,
        |each| each.name().into(),
        |each| {
            let line = each.line();
            json!({"tone": line.tone.name(), "text": line.text})
        },
    )?;
    let skips = list(
        Skip::ALL,
        |each| each.name().into(),
        |each| each.line().text.into(),
    )?;
    let unwritten = list(
        Unwritten::ALL,
        |each| each.name().into(),
        |each| each.line().text.into(),
    )?;
    let tries = list(
        &NEXT_TRIES,
        |next| json!(next),
        |next| next_try(next).into(),
    )?;
    let problems = list(
        &PROBLEMS,
        |kind| json!(kind),
        |kind| {
            let said = problem(kind);
            json!({"title": said.title, "text": said.text, "tone": said.tone.name(), "toldAfter": said.told_after})
        },
    )?;
    let parts = list(&PARTS, |part| json!(part), |part| part_name(part).into())?;
    let told: Vec<_> = Situation::ALL
        .iter()
        .filter_map(|each| Some((each, told_after(*each)?)))
        .collect();
    let told = list(
        &told,
        |(each, _)| each.name().into(),
        |(_, minutes)| minutes.into(),
    )?;
    let folder_names = Folder::ALL
        .iter()
        .map(|each| format!("'{}'", each.name()))
        .collect::<Vec<_>>()
        .join(" | ");
    let most = muselens_core::collection::chosen::MOST;
    let sets = muselens_core::collection::chosen::SETS;
    Ok(format!(
        "{HEADER}{TYPES}
/** Why work waits or stands still. */
export type Situation ={};

export const SITUATIONS: Record<Situation, Words> = {situations};

/** Why a request was not done, by the code of the answer. `unknown` is for every other code. */
export const REFUSALS: Record<string, Words> & {{ unknown: Words }} = {refusals};

/** What became of the app's folder under the name of the earlier app. */
export const FOLDERS: Record<{folder_names}, Words> = {folders};

/** Why the app does not start at all. */
export const STARTS: Record<string, Words> = {starts};

/** Why a trial of the line for doubtful photos ended early. `failed` is for every other name. */
export const TRIALS: Record<string, Words> & {{ failed: Words }} = {trials};

/** Which file of the app could not be read as it started, and what it started from. */
export const UNREAD: Record<string, Words> = {unread};

/** A waiting job, when the time it goes on is known (`timed`) and when not (`open`). */
export const WAITS: Record<WaitReason, Record<'timed' | 'open', {{ label: string; situation: Situation }}>> = {waits};

/** Why the shared pace makes a computer wait. */
export const PACE_WAITS: Record<PaceReason, Situation> = {paces};

/** Why this app is given no work yet. */
export const CLAIM_WAITS = {claims} as const satisfies Record<string, Situation>;

/** What the engine did. `{{count}}` stands for the number that comes with it. */
export const NEWS = {news} as const;
export type News = keyof typeof NEWS;

/** So many profiles can be chosen at once, now or for one set. */
export const MOST_CHOSEN = {most};
/** So many sets of them can one computer have, each with a rhythm of its own. */
export const MOST_SETS = {sets};

/**
 * A problem of the server. `{{who}}` is the profile and `{{count}}` the number. The owner is
 * notified once it has lasted `toldAfter` minutes, or never.
 */
export const PROBLEMS: Record<
  ProblemKind,
  {{ title: string; text: string; tone: Words['tone']; toldAfter: number | null }}
> = {problems};

/** Why a post could not be collected with all of its photos. */
export const SKIPS: Record<string, string> = {skips};

/** Why no caption came of a photo. `format` is for every other name that begins so, `unknown` for the rest. */
export const UNWRITTEN: Record<string, string> & {{ format: string; unknown: string }} = {unwritten};

/** When such a post is opened again. */
export const NEXT_TRIES: Record<NextTry, string> = {tries};

/** What the parts of the server are called. */
export const PARTS: Record<HealthPart, string> = {parts};

/** The same for a situation. One that is not here is never notified of. */
export const TOLD_AFTER: Partial<Record<Situation, number>> = {told};
",
        names.concat()
    ))
}
