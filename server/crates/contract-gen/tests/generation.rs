//! The generator on invented types, and the committed output of the real types.
use std::{collections::BTreeMap, path::Path};

use muselens_contract_gen::{
    Registry, check, check_pins, committed, outdated_message, write, write_pins,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod before {
    use super::*;
    /// One invented row.
    #[derive(Serialize, Deserialize, JsonSchema)]
    pub struct Row {
        pub id: i64,
        pub name: String,
        pub note: Option<String>,
    }
}
mod after {
    use super::*;
    #[derive(Serialize, Deserialize, JsonSchema)]
    pub struct Row {
        pub id: i64,
        pub name: String,
        pub note: Option<String>,
        pub added: bool,
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Color {
    DeepRed,
    Blue,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Shape {
    Dot,
    Line { length: u32 },
}
#[derive(Serialize, Deserialize, JsonSchema)]
struct Mixed {
    colors: Vec<Color>,
    shape: Shape,
    by_name: BTreeMap<String, u32>,
    pair: (String, bool),
    anything: serde_json::Value,
    identity: Uuid,
    child: Option<Box<Mixed>>,
    #[serde(rename = "odd-name")]
    odd: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    sometimes: Option<String>,
}

fn typescript(registry: Registry) -> String {
    registry.files("test").expect("generated")["test.ts"].clone()
}

#[test]
fn a_response_always_has_its_nullable_fields_and_a_request_may_leave_them_out() {
    let mut response = Registry::new();
    response.response::<before::Row>();
    let text = typescript(response);
    assert!(
        text.contains(
            "/** One invented row. */\nexport interface Row {\n  id: number;\n  name: string;\n  note: string | null;\n}\n"
        ),
        "{text}"
    );
    let mut request = Registry::new();
    request.request::<before::Row>();
    let text = typescript(request);
    assert!(text.contains("  note?: string | null;\n"), "{text}");
}

#[test]
fn every_shape_that_serde_produces_has_a_type() {
    let mut registry = Registry::new();
    registry.response::<Mixed>();
    let text = typescript(registry);
    for wanted in [
        "export type Color = \"deep_red\" | \"blue\";",
        "  colors: Color[];",
        "  shape: Shape;",
        "  by_name: Record<string, number>;",
        "  pair: [string, boolean];",
        "  anything: unknown;",
        "  identity: string;",
        "  child: Mixed | null;",
        "  \"odd-name\": boolean;",
        "  sometimes?: string | null;",
    ] {
        assert!(text.contains(wanted), "missing {wanted} in\n{text}");
    }
    assert!(
        text.contains(
            "export type Shape = { kind: \"dot\" } | { kind: \"line\"; length: number };"
        ),
        "{text}"
    );
}

#[test]
fn two_different_types_with_one_name_are_refused() {
    let mut registry = Registry::new();
    registry.response::<before::Row>();
    registry.response::<after::Row>();
    let error = registry.files("test").expect_err("same name");
    assert!(error.contains("Row"), "{error}");
}

#[test]
fn one_type_whose_request_and_response_differ_is_refused() {
    let mut registry = Registry::new();
    registry.request::<before::Row>();
    registry.response::<before::Row>();
    let error = registry.files("test").expect_err("two shapes");
    assert!(error.contains("Row"), "{error}");
}

#[test]
fn a_changed_type_without_new_output_fails_the_check() {
    let directory = tempfile::tempdir().expect("directory");
    let mut old = Registry::new();
    old.response::<before::Row>();
    let old = old.files("test").expect("old");
    write(directory.path(), &old).expect("written");
    assert_eq!(
        check(directory.path(), &old).expect("read"),
        Vec::<String>::new()
    );

    let mut new = Registry::new();
    new.response::<after::Row>();
    let new = new.files("test").expect("new");
    assert_eq!(
        check(directory.path(), &new).expect("read"),
        ["test.schema.json", "test.ts"]
    );
}

#[test]
fn a_missing_or_left_over_file_fails_the_check() {
    let directory = tempfile::tempdir().expect("directory");
    let mut registry = Registry::new();
    registry.response::<before::Row>();
    let files = registry.files("test").expect("generated");
    assert_eq!(
        check(&directory.path().join("absent"), &files).expect("read"),
        ["test.schema.json", "test.ts"]
    );
    write(directory.path(), &files).expect("written");
    std::fs::write(directory.path().join("gone.ts"), "").expect("left over");
    assert_eq!(check(directory.path(), &files).expect("read"), ["gone.ts"]);
    write(directory.path(), &files).expect("written again");
    assert!(!directory.path().join("gone.ts").exists());
}

#[test]
fn files_that_a_mac_or_a_nas_adds_are_left_alone() {
    let directory = tempfile::tempdir().expect("directory");
    let mut registry = Registry::new();
    registry.response::<before::Row>();
    let files = registry.files("test").expect("generated");
    write(directory.path(), &files).expect("written");
    std::fs::write(directory.path().join(".DS_Store"), "x").expect("mac");
    std::fs::write(directory.path().join("._test.ts"), "x").expect("share");
    std::fs::create_dir(directory.path().join("@eaDir")).expect("nas");
    assert_eq!(
        check(directory.path(), &files).expect("read"),
        Vec::<String>::new()
    );
    write(directory.path(), &files).expect("written again");
    assert!(directory.path().join(".DS_Store").exists());
}

#[test]
fn the_committed_output_matches_the_types() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generated");
    let files = committed().expect("generated");
    let outdated = check(&directory, &files).expect("read");
    assert!(outdated.is_empty(), "{}", outdated_message(&outdated));
}

#[derive(Serialize, JsonSchema)]
struct Checked {
    at: muselens_core::contracts::Timestamp,
}

#[test]
fn a_time_is_a_text_on_the_wire() {
    let mut registry = Registry::new();
    registry.response::<Checked>();
    let files = registry.files("test").expect("generated");
    assert!(files["test.ts"].contains("  at: string;\n"));
    assert!(files["test.schema.json"].contains("\"format\": \"date-time\""));
}

#[derive(Serialize, JsonSchema)]
struct OpenEnded {
    id: u32,
    #[serde(flatten)]
    rest: BTreeMap<String, u32>,
}
#[test]
fn named_fields_beside_a_flattened_map_are_refused() {
    let mut registry = Registry::new();
    registry.response::<OpenEnded>();
    registry.files("test").expect_err("the map would vanish");
}

#[derive(Serialize, JsonSchema)]
struct Partly {
    id: u32,
    #[serde(flatten)]
    shape: Option<Shape>,
}
#[test]
fn a_shape_that_would_dissolve_into_unknown_is_refused() {
    let mut registry = Registry::new();
    registry.response::<Partly>();
    registry.files("test").expect_err("the shape would vanish");
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Shared {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<u32>,
}
#[derive(Deserialize, JsonSchema)]
struct Sent {
    #[allow(dead_code)]
    shared: Shared,
}
#[derive(Serialize, JsonSchema)]
struct Answered {
    shared: Shared,
}
#[test]
fn a_type_in_both_directions_leaves_an_empty_field_out() {
    let mut registry = Registry::new();
    registry.request::<Sent>();
    registry.response::<Answered>();
    let text = typescript(registry);
    assert!(text.contains("  note?: number | null;\n"), "{text}");
}

mod numbered {
    use super::*;
    #[derive(Serialize, JsonSchema)]
    pub struct Photo {
        pub id: u32,
    }
    #[derive(Serialize, JsonSchema)]
    pub struct Photo400 {
        pub id: u32,
    }
}
mod other {
    use super::*;
    #[derive(Serialize, JsonSchema)]
    pub struct Photo400 {
        pub url: String,
    }
}
#[derive(Serialize, JsonSchema)]
struct Both {
    first: numbered::Photo400,
    second: other::Photo400,
}
#[test]
fn a_digit_at_the_end_of_a_name_is_part_of_the_name() {
    let mut registry = Registry::new();
    registry.response::<numbered::Photo>();
    registry.response::<numbered::Photo400>();
    registry.files("test").expect("two names");
    let mut registry = Registry::new();
    registry.response::<Both>();
    registry.files("test").expect_err("one name twice");
}

/// Every core file with a wire type, wherever a web type takes its parts from.
fn wire_sources(directory: &Path) -> Vec<(std::path::PathBuf, String)> {
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(directory).expect("source directory") {
        let path = entry.expect("source entry").path();
        if path.is_dir() {
            sources.extend(wire_sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let source: String = std::fs::read_to_string(&path)
                .expect("source")
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            if source.contains("JsonSchema") {
                sources.push((path, source));
            }
        }
    }
    sources
}

#[test]
fn web_types_keep_to_what_the_generator_can_see() {
    // The schema does not follow these, so TypeScript would differ from the wire.
    let sources = wire_sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src"));
    assert!(!sources.is_empty());
    for (path, source) in sources {
        for hidden in [
            "deserialize_with =",
            "serialize_with =",
            "serde(with",
            "schemars(required",
        ] {
            assert!(!source.contains(hidden), "{} uses {hidden}", path.display());
        }
    }
}

#[test]
fn the_contracts_written_by_hand_are_pinned_as_they_are() {
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    check_pins(&server.join("contracts")).unwrap();

    let folder = tempfile::tempdir().unwrap();
    let place = |name: &str| folder.path().join(name);
    std::fs::write(place("api.json"), "{}").unwrap();
    let old = "{\n  \"files\": {\n    \"api.json\": \"00\"\n  },\n  \"version\": 1\n}\n";
    std::fs::write(place("manifest.json"), old).unwrap();
    assert!(check_pins(folder.path()).is_err());
    write_pins(folder.path()).unwrap();
    check_pins(folder.path()).unwrap();
    let sum = "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";
    let now = std::fs::read_to_string(place("manifest.json")).unwrap();
    assert_eq!(now, old.replace("00", sum));
}
