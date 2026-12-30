//! Which fields a line may have beside the seven that every line has. A field that is not here
//! is left out, so a name or a folder that somebody logs by mistake never leaves the program.
//! The name of an account, the code of a post, a file and a folder have no field: their numbers do.
use muselens_core::base::security::for_report;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
enum Kind {
    Number,
    Switch,
    /// So many letters at most.
    Text(usize),
}
use Kind::{Number, Switch, Text};

const FIELDS: &[(&str, Kind)] = &[
    // Where it belongs.
    ("campaign_id", Text(36)),
    ("computer_id", Text(36)),
    ("line_id", Text(36)),
    ("run_id", Text(36)),
    ("received_at", Text(24)),
    ("request_id", Text(36)),
    ("trace_id", Text(36)),
    ("task_id", Text(36)),
    ("phone_id", Text(36)),
    // `photos.id`, as the caption program names it too.
    ("photo", Number),
    ("place_id", Number),
    ("post_id", Number),
    ("profile_id", Number),
    // How it ended.
    ("duration_ms", Number),
    ("status_code", Number),
    ("error_type", Text(64)),
    ("stack_trace", Text(4000)),
    ("detail", Text(600)),
    ("outcome", Text(64)),
    ("state", Text(64)),
    ("timed_out", Switch),
    // What it was.
    ("became", Text(16)),
    ("blamed", Text(64)),
    ("category", Text(64)),
    ("disposition", Text(64)),
    ("kind", Text(64)),
    ("method", Text(16)),
    // Which field of which message breaks the contract, never its value.
    ("misfit", Text(120)),
    ("notice", Text(64)),
    ("place", Text(200)),
    ("problem", Text(64)),
    ("promise", Text(64)),
    ("route", Text(200)),
    ("since", Text(64)),
    ("source", Text(200)),
    ("sqlstate", Text(16)),
    ("stage", Text(64)),
    ("steps", Text(600)),
    ("thread", Text(64)),
    ("agrees", Switch),
    ("another", Switch),
    ("copied", Switch),
    ("locked", Switch),
    ("asks", Switch),
    ("on", Switch),
    ("yes", Switch),
    // How many.
    ("added", Number),
    ("build", Number),
    ("bytes", Number),
    ("bytes_before", Number),
    ("consecutive_failures", Number),
    ("count", Number),
    ("created", Number),
    ("damaged", Number),
    ("edited", Number),
    ("every_hours", Number),
    ("expired", Number),
    ("files", Number),
    ("finalized", Number),
    ("folders", Number),
    ("full_at", Number),
    ("later", Number),
    ("lines", Number),
    ("missing", Number),
    ("moved", Number),
    ("names", Number),
    ("narrower_than", Number),
    ("photos", Number),
    ("posts", Number),
    ("problems", Number),
    ("records", Number),
    ("refused", Number),
    ("retry_delay_seconds", Number),
    ("running", Number),
    ("slide", Number),
    ("tasks", Number),
    ("unseen", Number),
    ("waited_seconds", Number),
];

/// What the engine tells of a page and of a photo, as `trace-contract.json` of the apps names it.
const ENGINE_SWITCHES: &[&str] = &[
    "acknowledged",
    "actual_signature_valid",
    "association_present",
    "bottom",
    "complete",
    "contents_destroyed",
    "coverage_closed",
    "direction_reversed",
    "disabled",
    "document_changed",
    "expected_signature_valid",
    "final_slide",
    "first_slide",
    "frame_destroyed",
    "frame_detached",
    "had_error",
    "has_article",
    "has_main",
    "integrity_verified",
    "loading",
    "native_loading",
    "next",
    "pending_load",
    "prepared",
    "profile_proven",
    "profile_reloaded",
    "quarantined",
    "raw_signature_equal",
    "reached_end",
    "reconciled",
    "replacement_requested",
    "route_matches",
    "scope_valid",
    "signature_equal",
    "stale_context",
    "truncated",
    "unknown_ack",
];
const ENGINE_NUMBERS: &[&str] = &[
    "actual_blob_count",
    "actual_fallback_count",
    "actual_strong_count",
    "anchor_height",
    "anchor_width",
    "attempt",
    "budget_ms",
    "byte_size",
    "candidate_slot",
    "cell_bottom_delta",
    "cell_left_delta",
    "cell_right_delta",
    "cell_top_delta",
    "detail_capped",
    "discovered",
    "document",
    "dropped_count",
    "end_grid_height",
    "end_scroll_y",
    "error_count",
    "expected_assets",
    "expected_blob_count",
    "expected_fallback_count",
    "expected_strong_count",
    "failed",
    "failing_slot",
    "fallback_match_count",
    "filtered",
    "generation",
    "geometry_mask",
    "hash_count",
    "held_bottom_delta",
    "held_index",
    "held_left_delta",
    "held_right_delta",
    "held_top_delta",
    "history_terminal",
    "identity_match_count",
    "image_bottom_delta",
    "image_count",
    "image_left_delta",
    "image_right_delta",
    "image_top_delta",
    "invocation",
    "loaded_links",
    "max_scroll",
    "media_count",
    "native_error",
    "next_count",
    "observed_count",
    "observed_slides",
    "page_request",
    "pass",
    "pending",
    "profile_total",
    "ready_count",
    "rejected_count",
    "rendered_image_count",
    "resolver_popup_code",
    "saved",
    "scope_total",
    "scroll_y",
    "search_scrolls",
    "sibling_actions",
    "sibling_bottom_delta",
    "sibling_children",
    "sibling_index",
    "sibling_left_delta",
    "sibling_links",
    "sibling_post_links",
    "sibling_right_delta",
    "sibling_semantics",
    "sibling_top_delta",
    "start_grid_height",
    "start_scroll_y",
    "strong_match_count",
    "unresolved_count",
    "video_count",
    "viewport_height",
    "viewport_width",
    "weak_count",
    "wrapper_children",
    "wrapper_depth",
];
const ENGINE_WORDS: &[&str] = &[
    "actual_source_class",
    "anchor_result",
    "decision",
    "expected_source_class",
    "hash_algorithms",
    "mode",
    "operation",
    "phase",
    "reason",
    "resolver_stage",
    "search_direction",
    "search_stop",
    "sibling_kind",
];

/// What the app and the caption program tell, as `kept-line.ts` of the app names it.
const APP_SWITCHES: &[&str] = &["known_to_server", "opens_again"];
const APP_NUMBERS: &[&str] = &[
    "captioned",
    "computer",
    "exit_code",
    "failures",
    "judged",
    "keep_mb",
    "kept",
    "minutes",
    "no_person",
    "posts_done",
    "posts_total",
    "seconds",
    "skipped",
    "slot",
];
const APP_WORDS: &[&str] = &[
    "cause",
    "choice",
    "connection_problem",
    "language",
    "level",
    "model",
    "order",
    "request",
    "result",
    "situation",
    "speed",
    "theme",
    "type",
    "until",
    "why",
    "windows",
];

fn kind(name: &str) -> Option<Kind> {
    let of_the_apps = [
        (ENGINE_SWITCHES, Switch),
        (ENGINE_NUMBERS, Number),
        (ENGINE_WORDS, Text(64)),
        (APP_SWITCHES, Switch),
        (APP_NUMBERS, Number),
        (APP_WORDS, Text(120)),
    ];
    let of_all = FIELDS.iter().find(|(known, _)| *known == name);
    of_all.map(|(_, kind)| *kind).or_else(|| {
        let found = of_the_apps.iter().find(|(names, _)| names.contains(&name));
        found.map(|(_, kind)| *kind)
    })
}

/// The value as the line may hold it, or nothing.
pub(crate) fn allowed(name: &str, value: &Value) -> Option<Value> {
    match kind(name)? {
        Number => value.is_number().then(|| value.clone()),
        Switch => value.is_boolean().then(|| value.clone()),
        Text(letters) => value.as_str().map(|text| cleaned(text, letters)),
    }
}

/// Without passwords, keys, cookies, signed addresses and pictures, and not too long.
pub(crate) fn cleaned(text: &str, letters: usize) -> Value {
    let text: String = text.chars().take(letters).collect();
    for_report(&json!(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_that_nobody_allowed_is_left_out() {
        for (name, value) in [
            ("username", json!("sample.account")),
            ("path", json!("사진모음/sample.account/a.jpg")),
            ("shortcode", json!("DaQG1G-Cas3")),
            ("photos", json!("sample.account")),
            ("timed_out", json!("sample.account")),
            ("detail", json!(["sample.account"])),
        ] {
            assert_eq!(allowed(name, &value), None, "{name}");
        }
        assert_eq!(allowed("photos", &json!(3)), Some(json!(3)));
    }

    #[test]
    fn a_text_is_short_and_keeps_no_secret() {
        let text = allowed("detail", &json!("password=hidden1 ".repeat(100))).unwrap();
        assert!(!text.as_str().unwrap().contains("hidden1"), "{text}");
        let text = allowed("stage", &json!("가".repeat(100))).unwrap();
        assert_eq!(text.as_str().unwrap().chars().count(), 64);
    }

    #[test]
    fn every_field_is_there_once() {
        let of_all = FIELDS.iter().map(|(name, _)| *name);
        let mut names: Vec<&str> = of_all
            .chain([ENGINE_SWITCHES, ENGINE_NUMBERS, ENGINE_WORDS].concat())
            .chain([APP_SWITCHES, APP_NUMBERS, APP_WORDS].concat())
            .collect();
        let every = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), every);
    }

    /// The apps say in one file which names their engine uses.
    #[test]
    fn every_name_of_the_engine_is_known() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let file: std::path::PathBuf = [
            "..",
            "..",
            "..",
            "clients",
            "shared",
            "Resources",
            "trace-contract.json",
        ]
        .iter()
        .collect();
        let file = folder.join(file);
        // The image of the server is built without the apps.
        let Ok(text) = std::fs::read_to_string(file) else {
            return;
        };
        let contract: Value = serde_json::from_str(&text).unwrap();
        let (context, facts) = (&contract["context"], &contract["facts"]);
        let names = |of: &Value| of.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        for name in facts["booleans"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            assert!(allowed(name, &json!(true)).is_some(), "{name}");
        }
        for name in [names(&context["integers"]), names(&facts["integers"])].concat() {
            // These two have another name in a line.
            if !["request_id", "http_status"].contains(&name.as_str()) {
                assert!(allowed(&name, &json!(1)).is_some(), "{name}");
            }
        }
        for name in names(&facts["enums"]) {
            assert!(allowed(&name, &json!("ok")).is_some(), "{name}");
        }
    }

    /// What stands between the brackets that open at the beginning of `text`, and its parts.
    fn parts(text: &str) -> Vec<String> {
        let (mut depth, mut quoted, mut escaped) = (0, false, false);
        let mut parts = vec![String::new()];
        for letter in text.chars() {
            if quoted {
                quoted = escaped || letter != '"';
                escaped = letter == '\\' && !escaped;
            } else {
                match letter {
                    '"' => quoted = true,
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ',' if depth == 1 => {
                        parts.push(String::new());
                        continue;
                    }
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
            }
            parts.last_mut().unwrap().push(letter);
        }
        parts[0].remove(0);
        parts.iter().map(|part| part.trim().to_owned()).collect()
    }

    fn sources(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|ending| ending == "rs") {
                found.push(path);
            }
        }
    }

    /// Otherwise the first to miss it is the one who looks for it in a log.
    #[test]
    fn every_event_of_the_server_has_a_name_and_known_fields() {
        let mut files = Vec::new();
        for of in ["http", "logs", "media", "ops", "postgres"] {
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(of);
            sources(&folder.join("src"), &mut files);
        }
        let mut events = 0;
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for level in ["error", "warn", "info", "debug", "trace"] {
                for (at, _) in text.match_indices(&format!("tracing::{level}!(")) {
                    let call = &text[at + text[at..].find('(').unwrap()..];
                    let names: Vec<String> = parts(call)
                        .into_iter()
                        .filter(|part| !part.is_empty() && !part.starts_with('"'))
                        .map(|part| {
                            let name = part.split('=').next().unwrap().trim();
                            name.trim_start_matches(['%', '?']).to_owned()
                        })
                        .collect();
                    events += 1;
                    assert_eq!(names[0], "event", "{} {names:?}", file.display());
                    for name in &names[1..] {
                        assert!(
                            FIELDS.iter().any(|(known, _)| known == name),
                            "{}: {name}",
                            file.display()
                        );
                    }
                }
            }
        }
        assert!(events > 80, "only {events} events were found");
    }
}
