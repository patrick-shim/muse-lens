//! The apps and servers of before still understand this source.
use muselens_contract_gen::spoken::{Spoken, file, now};
use muselens_core::{CLIENT_CONTRACT, SERVER_CONTRACT};
use serde_json::{Value, json};

/// Every difference that an earlier app or server can live with, and why. The rest fails.
const AGREED: &[(&str, &str)] = &[
    (
        "JobCompleteRequest.list_left: new",
        "An app sends it only for a job whose answer had `left_list_contract`, which none up to \
         0.01.09 has.",
    ),
    (
        "PaceAskRequest.long_list: new",
        "An app sends it only to a server whose last answer had `keeps_long_lists`, which none up to \
         0.00.95 has.",
    ),
    (
        "SpeedChange.slowdown: new",
        "No app sends it, only `muselens server speed --lift-slowdown`. A server of before refuses \
         it and changes nothing.",
    ),
    (
        "SpeedChange.developing: new",
        "No app sends it, only the screen and the command of the server itself.",
    ),
    (
        "SpeedChange.begin_now: new",
        "An app offers it only while the server told `hours.can_begin`, which none up to 0.01.10 does. \
         A server of before refuses it and changes nothing.",
    ),
];

/// What was spoken when this number was new.
fn then(number: u32) -> Result<Spoken, String> {
    let kept = std::fs::read_to_string(file(number))
        .map_err(|error| format!("spoken/{number}.json: {error}"))?;
    serde_json::from_str(&kept).map_err(|error| error.to_string())
}

/// Every way in which one side of before and the other side of now could fail each other.
fn differences(before: &Spoken, now: &Spoken) -> Vec<String> {
    let mut found = Vec::new();
    // An app leaves out of an answer what it does not know. A server refuses it.
    for (side, strict) in [(0, true), (1, false)] {
        for (name, form) in &before[side] {
            match now[side].get(name) {
                Some(new) => compare(name, form, new, strict, &mut found),
                None => found.push(format!("{name}: gone")),
            }
        }
    }
    found
}
fn compare(place: &str, before: &Value, now: &Value, strict: bool, found: &mut Vec<String>) {
    let (Some(old), Some(new)) = (before.as_object(), now.as_object()) else {
        if before != now {
            found.push(format!("{place}: other"));
        }
        return;
    };
    let words: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).collect();
    for word in words {
        let (was, is) = (&before[word], &now[word]);
        match word.as_str() {
            "properties" => {
                let (was, is) = (was.as_object(), is.as_object());
                for (field, rule) in was.into_iter().flatten() {
                    let place = format!("{place}.{field}");
                    match is.and_then(|is| is.get(field)) {
                        Some(new) => compare(&place, rule, new, strict, found),
                        None => found.push(format!("{place}: gone")),
                    }
                }
                let refused = strict && before["additionalProperties"] == false;
                for field in is.into_iter().flatten().map(|(field, _)| field) {
                    if refused && was.is_none_or(|was| !was.contains_key(field)) {
                        found.push(format!("{place}.{field}: new"));
                    }
                }
            }
            "required" | "enum" => {
                let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
                let (was, is) = (list(was), list(is));
                for one in was.iter().filter(|one| !is.contains(one)) {
                    found.push(format!("{place}: {word} no longer {one}"));
                }
                for one in is.iter().filter(|one| !was.contains(one)) {
                    found.push(format!("{place}: {word} now {one}"));
                }
            }
            "items" => compare(&format!("{place}[]"), was, is, strict, found),
            "anyOf" | "oneOf" | "allOf" => {
                let empty = Vec::new();
                let was = was.as_array().unwrap_or(&empty);
                let is = is.as_array().unwrap_or(&empty);
                if was.len() != is.len() {
                    found.push(format!("{place}: {word} has {}", is.len()));
                }
                for (was, is) in was.iter().zip(is) {
                    compare(place, was, is, strict, found);
                }
            }
            _ if was != is => found.push(format!("{place}: {word} {was} is {is}")),
            _ => {}
        }
    }
}

#[test]
fn whoever_still_counts_can_live_with_every_change() {
    let now = now().unwrap();
    let oldest = CLIENT_CONTRACT
        .accepts_from
        .min(SERVER_CONTRACT.accepts_from);
    let mut known = Vec::new();
    for number in oldest..=SERVER_CONTRACT.number {
        for difference in differences(&then(number).unwrap(), &now) {
            assert!(
                AGREED.iter().any(|(agreed, _)| *agreed == difference),
                "An app or a server of contract {number} does not expect this: {difference}. \
                 VERSIONS.md says what to do."
            );
            known.push(difference);
        }
    }
    for (agreed, _) in AGREED {
        assert!(known.iter().any(|known| known == agreed), "Stale: {agreed}");
    }
}

#[test]
fn a_change_is_found_wherever_it_is() {
    let form = |field: Value, required: Value, names: Value| {
        json!({"type":"object","additionalProperties":false,"required":required,"properties":{
            "list":{"type":"array","items":{"type":"object","additionalProperties":false,"properties":field}},
            "kind":{"enum":names}}})
    };
    let spoken = |form: &Value| -> Spoken {
        let side = || [("Body".to_owned(), form.clone())].into();
        [side(), side()]
    };
    let before = form(
        json!({"a":{"type":"string"}}),
        json!(["kind"]),
        json!(["x"]),
    );
    let found = |now: Value| differences(&spoken(&before), &spoken(&now));
    let twice = |text: &str| vec![text.to_owned(), text.to_owned()];
    assert!(found(before.clone()).is_empty());
    let a = json!({"type":"string"});
    // Only for an answer a new field is nothing.
    assert_eq!(
        found(form(json!({"a":a,"b":a}), json!(["kind"]), json!(["x"]))),
        ["Body.list[].b: new"]
    );
    for (now, difference) in [
        (
            form(json!({}), json!(["kind"]), json!(["x"])),
            "Body.list[].a: gone",
        ),
        (
            form(
                json!({"a":{"type":"integer"}}),
                json!(["kind"]),
                json!(["x"]),
            ),
            "Body.list[].a: type \"string\" is \"integer\"",
        ),
        (
            form(json!({"a":a}), json!([]), json!(["x"])),
            "Body: required no longer \"kind\"",
        ),
        (
            form(json!({"a":a}), json!(["kind"]), json!(["x", "y"])),
            "Body.kind: enum now \"y\"",
        ),
    ] {
        assert_eq!(found(now), twice(difference));
    }
    assert_eq!(
        differences(&spoken(&before), &Spoken::default()),
        twice("Body: gone")
    );
}
