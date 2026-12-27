//! The words of `muselens_core::situations` for the screens.
use muselens_core::{
    contracts::web::{PaceReason, ProblemKind, WaitReason},
    situations::{
        CLAIM_WAITS, Folder, News, Refusal, Situation, Trial, Words, pace_wait, problem, waiting,
    },
};
use serde_json::{Map, Value, json};

use crate::typescript::HEADER;

const TYPES: &str = r#"import type { PaceReason, ProblemKind, WaitReason } from './web-v1';

export type Words = {
  tone: 'ok' | 'warn' | 'bad';
  title: string;
  /** `{when}` stands for a time such as "07:20에". */
  doing: string;
  /** Left out when there is nothing for the owner to do. */
  youCan?: string;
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

const PROBLEMS: [ProblemKind; 4] = [
    ProblemKind::FailedJob,
    ProblemKind::FailedPhotos,
    ProblemKind::Archive,
    ProblemKind::DatabaseCertificate,
];

fn said(words: Words) -> Value {
    let mut said = json!({"tone": words.tone.name(), "title": words.title, "doing": words.doing});
    if let Some(can) = words.you_can {
        said["youCan"] = can.into();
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
    let trials = list(
        Trial::ALL,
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
    let problems = list(
        &PROBLEMS,
        |kind| json!(kind),
        |kind| {
            let said = problem(kind);
            json!({"title": said.title, "text": said.text})
        },
    )?;
    let folder_names = Folder::ALL
        .iter()
        .map(|each| format!("'{}'", each.name()))
        .collect::<Vec<_>>()
        .join(" | ");
    Ok(format!(
        "{HEADER}{TYPES}
/** Why work waits or stands still. */
export type Situation ={};

export const SITUATIONS: Record<Situation, Words> = {situations};

/** Why a request was not done, by the code of the answer. `unknown` is for every other code. */
export const REFUSALS: Record<string, Words> & {{ unknown: Words }} = {refusals};

/** What became of the app's folder under the name of the earlier app. */
export const FOLDERS: Record<{folder_names}, Words> = {folders};

/** Why a trial of the line for doubtful photos ended early. `failed` is for every other name. */
export const TRIALS: Record<string, Words> & {{ failed: Words }} = {trials};

/** A waiting job, when the time it goes on is known (`timed`) and when not (`open`). */
export const WAITS: Record<WaitReason, Record<'timed' | 'open', {{ label: string; situation: Situation }}>> = {waits};

/** Why the shared pace makes a computer wait. */
export const PACE_WAITS: Record<PaceReason, Situation> = {paces};

/** Why this app is given no work yet. */
export const CLAIM_WAITS = {claims} as const satisfies Record<string, Situation>;

/** What the engine did. `{{count}}` stands for the number that comes with it. */
export const NEWS = {news} as const;
export type News = keyof typeof NEWS;

/** A problem of the server. `{{who}}` is the profile and `{{count}}` the number. */
export const PROBLEMS: Record<ProblemKind, {{ title: string; text: string }}> = {problems};
",
        names.concat()
    ))
}
