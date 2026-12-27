//! The words of `scrapper_core::situations` for the screens.
use scrapper_core::{
    contracts::web::{PaceReason, WaitReason},
    situations::{Folder, Refusal, Situation, Words, pace_wait, waiting},
};
use serde_json::{Map, Value, json};

use crate::typescript::HEADER;

const TYPES: &str = r#"import type { PaceReason, WaitReason } from './web-v1';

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
    let paces = list(
        &PACES,
        |reason| json!(reason),
        |each| pace_wait(each).name().into(),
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

/** A waiting job, when the time it goes on is known (`timed`) and when not (`open`). */
export const WAITS: Record<WaitReason, Record<'timed' | 'open', {{ label: string; situation: Situation }}>> = {waits};

/** Why the shared pace makes a computer wait. */
export const PACE_WAITS: Record<PaceReason, Situation> = {paces};
",
        names.concat()
    ))
}
