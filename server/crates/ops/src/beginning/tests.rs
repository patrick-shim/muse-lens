use super::*;
use std::os::unix::fs::PermissionsExt;

fn wishes(root: &Path) -> Wishes {
    let photos = root.join("사진모음");
    fs::create_dir_all(&photos).unwrap();
    Wishes {
        home: root.join("home"),
        photos,
        address: Ipv4Addr::new(192, 168, 0, 10),
        port: 8081,
        owner: "admin".into(),
        password: None,
        time_zone: "Asia/Seoul".into(),
        outside: None,
        database: Database::Own { port: 5432 },
    }
}
fn root() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    (folder, root)
}

#[test]
fn what_is_written_is_what_the_programs_read() {
    let (_folder, root) = root();
    let wishes = wishes(&root);
    fs::create_dir(&wishes.home).unwrap();
    let reached = settings::Reached::own(IpAddr::V4(Ipv4Addr::new(172, 17, 0, 1)), 5432);
    let mark = mark_photos(&wishes.photos).unwrap();
    // The folder keeps its number, also for the server after this one.
    assert_eq!(mark_photos(&wishes.photos).unwrap(), mark);
    settings::write(&wishes, &reached, mark).unwrap();
    assert!(settings::write(&wishes, &reached, mark).is_err());

    let folder = wishes.home.join("settings");
    for entry in fs::read_dir(&folder).unwrap() {
        let mode = entry.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
    let password = fs::read_to_string(folder.join("admin_password")).unwrap();
    assert!(password.ends_with('\n') && password.trim().len() >= 14);
    let own = folder.join(postgres::FOR_IT);
    assert!(own.join("server.key").is_file() && !own.join("password").exists());
    if rustix::process::geteuid().is_root() {
        // The server itself never runs as root, and its settings say so.
        assert!(settings_of(&wishes.home).is_err());
        return;
    }
    let read = settings_of(&wishes.home).unwrap();
    probes::validate_secret_material(&read).unwrap();
    assert_eq!(read.archive_uuid, mark);
    assert_eq!(read.archive_path, wishes.photos);
    assert_eq!(read.postgres_container.as_deref(), Some(postgres::NAME));
}

#[test]
fn a_photo_folder_with_a_strange_mark_is_left_alone() {
    let (_folder, root) = root();
    let photos = wishes(&root).photos;
    let file = photos.join(muselens_media::storage::ARCHIVE_SENTINEL);
    fs::write(&file, "something else").unwrap();
    assert!(mark_photos(&photos).is_err());
    assert_eq!(fs::read_to_string(file).unwrap(), "something else");
}

#[test]
fn wishes_that_cannot_work_are_refused_before_anything_is_made() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let (_folder, root) = root();
    let refused = |change: fn(&mut Wishes)| {
        let mut wishes = wishes(&root);
        change(&mut wishes);
        settings::fit(&wishes).is_err()
    };
    assert!(!refused(|_| ()));
    assert!(refused(|wishes| wishes.photos = wishes.home.join("photos")));
    assert!(refused(|wishes| wishes.home = "/srv/a home $x".into()));
    assert!(refused(|wishes| wishes.address = Ipv4Addr::LOCALHOST));
    assert!(refused(|wishes| wishes.password = Some("short".into())));
    assert!(refused(|wishes| wishes.owner = "two\nlines".into()));
    assert!(refused(|wishes| wishes.time_zone = "Seoul".into()));
}

#[test]
fn the_units_of_a_release_are_filled_in_and_leave_nothing_open() {
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../operations/systemd");
    let open = units::Open {
        home: "/home/sample/muselens",
        operator: "1000".into(),
        zone: "Europe/Berlin",
        time: "04:10",
    };
    let script = units::Units::filled(&templates, &open).unwrap().script();
    for unit in fs::read_dir(&templates).unwrap() {
        let name = unit.unwrap().file_name().into_string().unwrap();
        assert!(script.contains(&format!("/{name} <<")), "{name}");
    }
    assert!(script.contains("OnCalendar=*-*-* 04:10:00 Europe/Berlin\n"));
    assert!(script.contains("User=1000\n"));
    for open in ["@HOME@", "@OPERATOR@", "@ZONE@", "@TIME@"] {
        assert!(!script.contains(open));
    }
    assert!(!units::fits(Path::new("/home/sample/two words")));
}
