//! What the apps that are out there say and hear. `spoken/N.json` holds it for every contract
//! number that still counts, as it was when the number was new. A change that such an app could
//! not live with is found here, and not on somebody's computer. `VERSIONS.md` has the rules.
use crate::web_v1;
use muselens_core::contracts::is_answer;
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, path::PathBuf};

const API: &str = include_str!("../../../contracts/server-api-v1.json");

pub fn file(number: u32) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("spoken");
    folder.join(format!("{number}.json"))
}

/// By the name of a body its whole form, for both directions.
pub type Spoken = [BTreeMap<String, Value>; 2];

/// What this source speaks.
pub fn now() -> Result<Spoken, String> {
    let mut spoken = Spoken::default();
    let (listed, definitions) = web_v1::apps().sides()?;
    for (side, names) in listed.iter().enumerate() {
        for name in names {
            let form = whole(&definitions[name], &definitions, &mut vec![name]);
            spoken[side].insert(name.clone(), form);
        }
    }
    let api: Map<String, Value> = serde_json::from_str(API).map_err(|error| error.to_string())?;
    for (name, rule) in &api {
        let empty = Map::new();
        let parts = rule["$defs"].as_object().unwrap_or(&empty);
        let asked = name.ends_with("Request") || name.ends_with("Query") || name == "ConnectionAsk";
        if asked || is_answer(name) {
            let form = whole(rule, parts, &mut Vec::new());
            spoken[usize::from(!asked)].insert(name.clone(), form);
        }
    }
    Ok(spoken)
}
/// Keep what is spoken now for a number that is new. A file that is there never changes.
pub fn remember() -> Result<(), String> {
    let file = file(muselens_core::SERVER_CONTRACT.number);
    if file.exists() {
        return Ok(());
    }
    // One line for each body, so that git shows which one it is.
    let sides = now()?.map(|side| {
        let lines: Vec<_> = side
            .iter()
            .map(|(name, form)| format!("{}:{form}", json!(name)))
            .collect();
        format!("{{\n{}\n}}", lines.join(",\n"))
    });
    std::fs::write(file, format!("[{}]\n", sides.join(","))).map_err(|error| error.to_string())
}

/// The rule with the types that it names in their places, without what only people read.
fn whole<'a>(rule: &'a Value, parts: &'a Map<String, Value>, inside: &mut Vec<&'a str>) -> Value {
    if let Some(name) = rule["$ref"]
        .as_str()
        .and_then(|name| name.strip_prefix("#/$defs/"))
    {
        // A type that contains itself.
        if inside.contains(&name) || !parts.contains_key(name) {
            return json!({ "$ref": name });
        }
        inside.push(name);
        let found = whole(&parts[name], parts, inside);
        inside.pop();
        return found;
    }
    match rule {
        Value::Object(object) => {
            // Names of fields are no words of the schema, whatever they are.
            let fields = |value: &'a Value, inside: &mut Vec<&'a str>| {
                let fields = value.as_object().into_iter().flatten();
                fields
                    .map(|(name, rule)| (name.clone(), whole(rule, parts, inside)))
                    .collect::<Map<_, _>>()
            };
            let mut found = Map::new();
            for (word, value) in object {
                match word.as_str() {
                    "$defs" | "$schema" | "$id" | "title" | "description" | "default" => {}
                    "properties" => {
                        found.insert(word.clone(), fields(value, inside).into());
                    }
                    _ => {
                        found.insert(word.clone(), whole(value, parts, inside));
                    }
                }
            }
            in_one_way(found)
        }
        Value::Array(values) => values
            .iter()
            .map(|value| whole(value, parts, inside))
            .collect(),
        other => other.clone(),
    }
}
/// Names to choose from are written in two ways.
fn in_one_way(mut rule: Map<String, Value>) -> Value {
    let names = rule.get("oneOf").and_then(Value::as_array).and_then(|all| {
        all.iter()
            .map(|one| match (one.get("const"), one.get("enum")) {
                (Some(name), _) => Some(vec![name.clone()]),
                (None, Some(Value::Array(names))) => Some(names.clone()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
    });
    if let Some(names) = names {
        rule.remove("oneOf");
        rule.insert("type".into(), json!("string"));
        rule.insert("enum".into(), names.concat().into());
    }
    rule.into()
}
