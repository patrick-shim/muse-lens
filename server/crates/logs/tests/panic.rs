//! A panic hook belongs to the whole process, so this test has its own.
use muselens_logs::start;

#[test]
fn a_panic_leaves_where_it_happened_and_not_what_it_said() {
    let folder = tempfile::tempdir().unwrap();
    start("worker", "error", Some(folder.path())).unwrap();
    let ended = std::thread::Builder::new()
        .name("mover".into())
        .spawn(|| panic!("a caption nobody else may read"))
        .unwrap()
        .join();
    assert!(ended.is_err());
    let text = std::fs::read_to_string(folder.path().join("worker.jsonl")).unwrap();
    assert!(!text.contains("nobody else"), "{text}");
    let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(line["level"], "ERROR");
    assert_eq!(line["fields"]["code"], "panic");
    assert_eq!(line["fields"]["thread"], "mover");
    let place = line["fields"]["place"].as_str().unwrap();
    assert!(place.contains("panic.rs:"), "{place}");
}
