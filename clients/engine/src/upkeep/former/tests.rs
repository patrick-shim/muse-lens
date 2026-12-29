use super::{mac::Mac, *};
use crate::app::bootstrap::{ControlPlane, load, token};
use crate::platform::launchd::Launchd;
use std::{
    cell::{Cell, RefCell},
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    time::Duration,
};
use tempfile::TempDir;

/// A system that keeps nothing of its own.
pub(crate) struct Quiet;
impl System for Quiet {
    fn stop_captions(&self) -> io::Result<()> {
        Ok(())
    }
    fn captions_again(&self) -> io::Result<()> {
        Ok(())
    }
    fn name_captions(&self, _: &AppFolder) -> io::Result<bool> {
        Ok(false)
    }
    fn captions_left(&self) -> bool {
        false
    }
    fn settings(&self, _: &AppFolder) -> io::Result<()> {
        Ok(())
    }
    fn forget(&self, _: &AppFolder, _: bool) -> Vec<String> {
        Vec::new()
    }
}

/// `launchctl`, `defaults` and `security` in small. The files in `state` are what they know.
const LAUNCHCTL: &str = r#"#!/bin/sh
state="$(dirname "$0")/state"
echo "launchctl $1 ${2##*/} ${3##*/}" >>"$state/calls"
case $1 in
print) cat "$state/loaded.${2##*/}" 2>/dev/null || exit 113 ;;
print-disabled) cat "$state/disabled" 2>/dev/null ;;
bootout) [ -e "$state/stubborn" ] || rm "$state/loaded.${2##*/}" ;;
bootstrap) [ -e "$state/refuses" ] && exit 5
    label=$(basename "$3" .plist)
    program=$(sed -n 's:.*<string>\(/.*captions\)</string>.*:\1:p' "$3" | sed 's/&amp;/\&/')
    [ -x "$program" ] || exit 78
    printf 'job = {\n\tpath = %s\n}\n' "$3" >"$state/loaded.$label" ;;
esac
"#;
const DEFAULTS: &str = r#"#!/bin/sh
state="$(dirname "$0")/state"
case $1 in
read) cat "$state/default.$3" 2>/dev/null ;;
delete) rm "$state/default.${3:-bootstrapPath}" 2>/dev/null; true ;;
esac
"#;
const SECURITY: &str = r#"#!/bin/sh
rm "$(dirname "$0")/state/key.$3" 2>/dev/null
"#;

struct Home {
    _temporary: TempDir,
    folder: AppFolder,
    mac: Mac,
    state: PathBuf,
}
fn put(path: &Path, text: &str) {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}
/// The server would take this computer: its connection leads to its key.
fn connected(data: &Path) {
    let connection = load(&data.join("data/client/bootstrap.toml")).unwrap();
    assert_eq!(
        connection.control_plane.token_file,
        data.join("data/client/agent.token")
    );
    token(&connection).unwrap();
}
impl Home {
    /// A Mac with 0.00.12: the login, a connection, two copies of the data and the caption program.
    fn new() -> Self {
        let temporary = TempDir::new().unwrap();
        let home = fs::canonicalize(temporary.path()).unwrap().join("A & B");
        let folder = AppFolder::on_mac(&home);
        let tools = home.join("tools");
        let state = tools.join("state");
        for (name, text) in [
            ("launchctl", LAUNCHCTL),
            ("defaults", DEFAULTS),
            ("security", SECURITY),
        ] {
            put(&tools.join(name), text);
            fs::set_permissions(tools.join(name), fs::Permissions::from_mode(0o700)).unwrap();
            // Another test that starts a program just now holds the new file open for a moment.
            while std::process::Command::new(tools.join(name))
                .arg("ready?")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_err()
            {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let former = &folder.former;
        let bootstrap = former.join("data/client/bootstrap.toml");
        // As `campaign::enroll` leaves them.
        let agent = uuid::Uuid::new_v4();
        let connection = Bootstrap {
            bootstrap_version: 1,
            control_plane: ControlPlane {
                api_url: "http://192.168.0.10:8081".into(),
                agent_id: agent,
                token_file: bootstrap.with_file_name("agent.token"),
            },
        };
        put(&bootstrap, &toml::to_string(&connection).unwrap());
        let key = format!("iga1.{agent}.{}", "k".repeat(43));
        put(&bootstrap.with_file_name("agent.token"), &key);
        let cookies = "Chromium/Partitions/instagram-proof-v1";
        put(&former.join(cookies).join("Cookies"), "the login");
        put(&former.join(cookies).join("Cookies.earlier"), "locked");
        let named = serde_json::json!({"theme": "dark", "bootstrapPath": bootstrap});
        put(&former.join("preferences.json"), &named.to_string());
        let named = serde_json::json!({"secret": null, "bootstrap": bootstrap});
        let settings = former.join("Operations/caption-settings.json");
        put(&settings, &named.to_string());
        put(&former.join("Captions/config.json"), "[]");
        let program = former.join("Captions/scrapper-captions");
        put(&program, "program");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        put(&beside(former, "-updates").join("last.json"), "{}");
        put(&beside(former, "-updates").join("scrapper-update"), "old");
        put(&beside(former, "-before-0.0.12").join("state"), "copy");
        put(&beside(former, " of somebody else").join("x"), "x");
        let mac = Mac {
            launchd: Launchd {
                library: home.join("Library"),
                tools: Some(tools),
                patience: Duration::from_millis(300),
            },
            id: None,
        };
        let agent = home.join(format!("Library/LaunchAgents/{FORMER_CAPTIONS}.plist"));
        let program = program.display().to_string().replace('&', "&amp;");
        put(
            &agent,
            &format!(
                "<plist><dict><key>Label</key><string>{FORMER_CAPTIONS}</string>\n<array>\n<string>{program}</string>\n<string>--follow</string></array></dict></plist>"
            ),
        );
        put(
            &state.join("default.bootstrapPath"),
            &bootstrap.display().to_string(),
        );
        for key in ["Scrapper Safe Storage", "scrapper-update-key"] {
            put(&state.join(format!("key.{key}")), "");
        }
        let loaded = format!("job = {{\n\tpath = {}\n}}\n", agent.display());
        put(&state.join(format!("loaded.{FORMER_CAPTIONS}")), &loaded);
        Self {
            _temporary: temporary,
            folder,
            mac,
            state,
        }
    }
    fn go(&self) -> Moved {
        go(&self.folder, &self.mac)
    }
    fn agent(&self, label: &str) -> PathBuf {
        self.mac
            .launchd
            .library
            .join(format!("LaunchAgents/{label}.plist"))
    }
    fn loaded(&self, label: &str) -> bool {
        self.state.join(format!("loaded.{label}")).exists()
    }
    /// Everything is as before the move.
    fn untouched(&self) {
        let former = &self.folder.former;
        assert_eq!(self.folder.in_use(), former);
        let preferences = fs::read_to_string(former.join("preferences.json")).unwrap();
        assert!(preferences.contains("InstagramScrapper"));
        connected(former);
        assert!(
            former
                .join("Chromium/Partitions/instagram-proof-v1/Cookies")
                .exists()
        );
        assert!(beside(former, "-updates").exists() && self.agent(FORMER_CAPTIONS).exists());
        assert!(self.loaded(FORMER_CAPTIONS) && !self.agent(CAPTIONS).exists());
    }
    /// Nothing has a former name any more, and all of it works under the own one.
    fn moved(&self) {
        let AppFolder { own, former } = &self.folder;
        assert!(!former.exists());
        let cookies = own.join("Chromium/Partitions/instagram-proof-v1/Cookies");
        assert_eq!(fs::read_to_string(cookies).unwrap(), "the login");
        for (file, key) in [
            ("preferences.json", "bootstrapPath"),
            ("Operations/caption-settings.json", "bootstrap"),
        ] {
            let text = fs::read_to_string(own.join(file)).unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            let named = Path::new(value[key].as_str().unwrap());
            assert_eq!(named, own.join("data/client/bootstrap.toml"));
            assert!(named.exists());
        }
        connected(own);
        assert!(!self.state.join("default.bootstrapPath").exists());
        assert!(beside(own, "-updates/last.json").exists());
        assert!(beside(own, "-before-0.0.12/state").exists());
        assert_eq!(leftovers(former), []);
        assert!(beside(former, " of somebody else").exists());
        let agent = fs::read_to_string(self.agent(CAPTIONS)).unwrap();
        let program = "MuseLens/Captions/muselens-captions</string>";
        assert!(agent.contains(program) && !agent.contains("Scrapper"));
        assert!(own.join("Captions/muselens-captions").exists());
        assert!(!own.join("Captions/scrapper-captions").exists());
        assert!(!self.agent(FORMER_CAPTIONS).exists());
        assert!(self.loaded(CAPTIONS) && !self.loaded(FORMER_CAPTIONS));
        assert!(!own.with_file_name(".MuseLens-move.lock").exists());
        // And the next start has nothing to do.
        let look = look(&self.folder, &self.mac);
        assert_eq!(
            (look.data, look.due, look.both),
            (own.clone(), false, false)
        );
    }
}

#[test]
fn everything_moves_once_with_the_login_and_the_caption_program() {
    let home = Home::new();
    let first = look(&home.folder, &home.mac);
    assert_eq!((&first.data, first.due), (&home.folder.former, true));
    let done = home.go();
    assert_eq!((done.problem, done.why), (None, None));
    assert_eq!(done.data, home.folder.own);
    assert_eq!(done.moved.len(), 4);
    home.moved();
    assert_eq!(home.go().moved, []);
    home.moved();
}

#[test]
fn a_computer_without_earlier_data_has_nothing_to_move() {
    let home = TempDir::new().unwrap();
    let folder = AppFolder::on_mac(home.path());
    fs::create_dir_all(folder.own.parent().unwrap()).unwrap();
    let look = look(&folder, &Quiet);
    assert_eq!((look.data, look.due), (folder.own.clone(), false));
    assert!(!folder.own.exists());
}

#[test]
fn it_waits_while_an_update_can_be_undone_or_something_still_works() {
    let home = Home::new();
    let former = &home.folder.former;
    let waits = |expected: Option<Waits>| {
        let seen = look(&home.folder, &home.mac);
        assert_eq!((seen.waits, seen.due), (expected, expected.is_none()));
        assert_eq!(&seen.data, former);
        if expected.is_some() {
            assert_eq!(home.go().moved, []);
            home.untouched();
        }
    };
    let updates = beside(former, "-updates");
    fs::write(updates.join("trial.json"), "{}").unwrap();
    waits(Some(Waits::Update));
    fs::remove_file(updates.join("trial.json")).unwrap();
    // The updater has noted the end, but has not ended itself.
    for (lock, why) in [
        (updates.join("lock"), Waits::Update),
        (former.join("data/client/campaign-run.lock"), Waits::Running),
    ] {
        put(&lock, "");
        let file = File::open(&lock).unwrap();
        file.lock().unwrap();
        waits(Some(why));
    }
    let lock = former.join("Chromium/SingletonLock");
    symlink(format!("a-mac.local-{}", std::process::id()), &lock).unwrap();
    waits(Some(Waits::Running));
    // The program of this lock is gone.
    fs::remove_file(&lock).unwrap();
    symlink("a-mac.local-999999999", &lock).unwrap();
    waits(None);
}

#[test]
fn data_of_an_undecided_update_may_be_away_for_a_moment() {
    let home = Home::new();
    let former = &home.folder.former;
    put(&beside(former, "-updates").join("trial.json"), "{}");
    fs::rename(former, beside(former, "-not-used")).unwrap();
    let look = look(&home.folder, &home.mac);
    assert_eq!((&look.data, look.waits), (former, Some(Waits::Update)));
}

#[test]
fn two_folders_with_data_are_never_mixed() {
    let home = Home::new();
    put(&home.folder.own.join("preferences.json"), "{}");
    let seen = look(&home.folder, &home.mac);
    assert!(seen.both);
    assert_eq!(seen.data, home.folder.own);
    let done = home.go();
    assert_eq!(done.data, home.folder.own);
    let former = &home.folder.former;
    connected(former);
    let own = fs::read_to_string(home.folder.own.join("preferences.json")).unwrap();
    assert_eq!(own, "{}");
}

#[test]
fn an_empty_own_folder_is_in_nobodys_way() {
    let home = Home::new();
    fs::create_dir(&home.folder.own).unwrap();
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn what_cannot_be_moved_stays_as_it_was_and_goes_on() {
    let home = Home::new();
    // The caption program does not end.
    fs::write(home.state.join("stubborn"), "").unwrap();
    let done = home.go();
    assert_eq!(done.problem, Some(Problem::Captions));
    assert_eq!(done.data, home.folder.former);
    home.untouched();
    fs::remove_file(home.state.join("stubborn")).unwrap();

    // The settings cannot be changed.
    let file = home.folder.former.join("preferences.json");
    let good = fs::read(&file).unwrap();
    fs::write(&file, "InstagramScrapper, but no JSON").unwrap();
    let done = home.go();
    assert_eq!(done.problem, Some(Problem::Settings));
    assert_eq!(done.data, home.folder.former);
    home.untouched();
    fs::write(&file, good).unwrap();

    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn a_caption_program_started_by_hand_is_not_disturbed() {
    let home = Home::new();
    let lock = home.folder.former.join("Captions/person-check.lock");
    put(&lock, "");
    let file = File::open(&lock).unwrap();
    file.lock().unwrap();
    // The one of the system also holds it, and that one can be stopped.
    assert!(look(&home.folder, &home.mac).due);
    assert_eq!(home.go().problem, Some(Problem::Captions));
    home.untouched();
    // Closing is not enough: a program that another test starts right now has the file open, too.
    file.unlock().unwrap();
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn an_old_setting_that_stays_undoes_the_move() {
    struct Refuses<'a>(&'a Mac);
    impl System for Refuses<'_> {
        fn stop_captions(&self) -> io::Result<()> {
            self.0.stop_captions()
        }
        fn captions_again(&self) -> io::Result<()> {
            self.0.captions_again()
        }
        fn name_captions(&self, _: &AppFolder) -> io::Result<bool> {
            unreachable!()
        }
        fn captions_left(&self) -> bool {
            self.0.captions_left()
        }
        fn settings(&self, _: &AppFolder) -> io::Result<()> {
            Err(io::Error::other("refused"))
        }
        fn forget(&self, _: &AppFolder, _: bool) -> Vec<String> {
            unreachable!()
        }
    }
    let home = Home::new();
    let done = go(&home.folder, &Refuses(&home.mac));
    assert_eq!(done.problem, Some(Problem::Settings));
    home.untouched();
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn names_left_by_an_undone_move_are_put_right() {
    let home = Home::new();
    let AppFolder { own, former } = &home.folder;
    settings_at(former, &home.folder).unwrap();
    let file = former.join("preferences.json");
    let own = own.to_str().unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains(own));
    let back = AppFolder {
        own: former.clone(),
        former: own.into(),
    };
    settings_at(former, &back).unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains(own));
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn a_connection_that_names_the_former_folder_is_put_right_later() {
    let home = Home::new();
    let file = home.folder.former.join("data/client/bootstrap.toml");
    let named = fs::read(&file).unwrap();
    assert_eq!(home.go().problem, None);
    fs::write(home.folder.own.join("data/client/bootstrap.toml"), named).unwrap();
    let look = look(&home.folder, &home.mac);
    assert_eq!((look.due, look.moves), (true, false));
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn two_copies_of_one_version_are_both_kept() {
    let home = Home::new();
    let own = &home.folder.own;
    put(&beside(own, "-before-0.0.12").join("state"), "another");
    assert_eq!(home.go().problem, None);
    assert_eq!(leftovers(&home.folder.former), []);
    let kept = beside(own, "-before-0.0.12-former").join("state");
    assert_eq!(fs::read_to_string(kept).unwrap(), "copy");
}

/// Ends the program before the step with this number.
struct PowerCut<'a> {
    mac: &'a Mac,
    left: Cell<usize>,
}
impl PowerCut<'_> {
    fn step(&self) {
        let left = self.left.get();
        assert!(left > 0, "the power went");
        self.left.set(left - 1);
    }
}
impl System for PowerCut<'_> {
    fn stop_captions(&self) -> io::Result<()> {
        self.step();
        self.mac.stop_captions()?;
        self.step();
        Ok(())
    }
    fn captions_again(&self) -> io::Result<()> {
        self.mac.captions_again()
    }
    fn name_captions(&self, folder: &AppFolder) -> io::Result<bool> {
        self.step();
        self.mac.name_captions(folder)
    }
    fn captions_left(&self) -> bool {
        self.mac.captions_left()
    }
    fn settings(&self, folder: &AppFolder) -> io::Result<()> {
        self.step();
        self.mac.settings(folder)
    }
    fn forget(&self, folder: &AppFolder, keys: bool) -> Vec<String> {
        self.mac.forget(folder, keys)
    }
}

#[test]
fn a_move_that_was_cut_off_goes_on_at_the_next_start() {
    for steps in 0..5 {
        let home = Home::new();
        let system = PowerCut {
            mac: &home.mac,
            left: Cell::new(steps),
        };
        let run = std::panic::AssertUnwindSafe(|| go(&home.folder, &system));
        assert!(std::panic::catch_unwind(run).is_err(), "{steps}");
        assert_eq!(home.go().problem, None, "{steps}");
        home.moved();
    }
    // Between the folder and the settings, and before the last names.
    let home = Home::new();
    fs::rename(&home.folder.former, &home.folder.own).unwrap();
    assert!(look(&home.folder, &home.mac).due);
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn the_caption_program_comes_later_when_launchd_refuses_it() {
    let home = Home::new();
    fs::write(home.state.join("refuses"), "").unwrap();
    let done = home.go();
    assert_eq!(done.problem, Some(Problem::CaptionsLeft));
    assert_eq!(done.data, home.folder.own);
    assert!(look(&home.folder, &home.mac).due);
    fs::remove_file(home.state.join("refuses")).unwrap();
    assert_eq!(home.go().problem, None);
    home.moved();
}

#[test]
fn a_caption_program_that_the_owner_turned_off_stays_off() {
    let home = Home::new();
    let disabled = format!("disabled services = {{\n\t\"{FORMER_CAPTIONS}\" => disabled\n}}");
    fs::write(home.state.join("disabled"), disabled).unwrap();
    fs::remove_file(home.state.join(format!("loaded.{FORMER_CAPTIONS}"))).unwrap();
    assert_eq!(home.go().problem, None);
    assert!(!home.loaded(CAPTIONS) && home.agent(CAPTIONS).exists());
    let calls = fs::read_to_string(home.state.join("calls")).unwrap();
    assert!(calls.contains(&format!("launchctl disable {CAPTIONS}")));
}

#[test]
fn a_program_of_the_owner_is_not_the_one_of_another_home() {
    let home = Home::new();
    let elsewhere = "job = {\n\tpath = /Users/owner/Library/LaunchAgents/x.plist\n}\n";
    let job = home.state.join(format!("loaded.{FORMER_CAPTIONS}"));
    fs::write(&job, elsewhere).unwrap();
    assert_eq!(home.go().problem, None);
    assert_eq!(fs::read_to_string(job).unwrap(), elsewhere);
}

#[test]
fn traces_go_only_when_nobody_needs_them() {
    let mut home = Home::new();
    let key = |home: &Home, name| home.state.join(format!("key.{name}")).exists();
    let library = home.mac.launchd.library.clone();
    let id = "kr.co.neostation.InstagramScrapper";
    for kept in ["Caches/", "HTTPStorages/", "WebKit/"] {
        put(&library.join(format!("{kept}{id}/x")), "x");
    }
    put(&library.join(format!("Preferences/{id}.plist")), "x");
    put(
        &library.join(format!("HTTPStorages/{id}.binarycookies")),
        "x",
    );
    let others = [
        "Preferences/kr.co.neostation.OtherApp.plist".to_owned(),
        format!("Caches/{id}Other/x"),
        "Application Support/NEOSTATION/x".to_owned(),
    ];
    for other in &others {
        put(&library.join(other), "x");
    }
    // Not before the move.
    assert_eq!(forget(&home.folder, &home.mac, true), Vec::<String>::new());
    home.go();
    // The login is not known to work yet.
    forget(&home.folder, &home.mac, false);
    let earlier = "Chromium/Partitions/instagram-proof-v1/Cookies.earlier";
    let earlier = home.folder.own.join(earlier);
    assert!(key(&home, "Scrapper Safe Storage") && earlier.exists());
    assert!(!beside(&home.folder.own, "-updates/scrapper-update").exists());
    // Then the key goes. What belongs to the ID stays while the app has it.
    home.mac.id = Some(id.into());
    forget(&home.folder, &home.mac, true);
    assert!(!key(&home, "Scrapper Safe Storage") && !earlier.exists());
    assert!(key(&home, "scrapper-update-key"));
    assert!(library.join(format!("Caches/{id}")).exists());
    // From 0.00.14 on the app has another one.
    home.mac.id = Some("kr.co.neostation.MuseLens".into());
    assert_eq!(forget(&home.folder, &home.mac, true).len(), 5);
    let left = RefCell::new(Vec::new());
    for kept in ["Caches", "HTTPStorages", "WebKit", "Preferences"] {
        for entry in fs::read_dir(library.join(kept)).unwrap() {
            left.borrow_mut().push(entry.unwrap().file_name());
        }
    }
    assert_eq!(left.borrow().len(), 2, "{left:?}");
    assert!(others.iter().all(|other| library.join(other).exists()));
    home.moved_login();
}
impl Home {
    fn moved_login(&self) {
        let cookies = "Chromium/Partitions/instagram-proof-v1/Cookies";
        let login = fs::read_to_string(self.folder.own.join(cookies)).unwrap();
        assert_eq!(login, "the login");
    }
}

#[test]
fn the_caption_program_is_set_up_once_and_stays_off_when_the_owner_wants_that() {
    let home = Home::new();
    let launchd = &home.mac.launchd;
    fs::remove_dir_all(launchd.library.join("LaunchAgents")).unwrap();
    let program = home.folder.own.join("Captions/muselens-captions");
    put(&program, "program");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let keep = || launchd.set_up(CAPTIONS, &program, &["--follow"], Duration::from_secs(300));
    keep().unwrap();
    assert!(home.loaded(CAPTIONS));
    let text = fs::read_to_string(home.agent(CAPTIONS)).unwrap();
    for part in [
        "/A &amp; B/",
        "<string>--follow</string>",
        "<integer>300</integer>",
    ] {
        assert!(text.contains(part), "{part}");
    }
    // What the owner changed in it stays.
    put(&home.agent(CAPTIONS), &text.replace("300", "600"));
    keep().unwrap();
    assert!(
        fs::read_to_string(home.agent(CAPTIONS))
            .unwrap()
            .contains("600")
    );
    fs::remove_file(home.state.join(format!("loaded.{CAPTIONS}"))).unwrap();
    put(
        &home.state.join("disabled"),
        &format!("\t\"{CAPTIONS}\" => disabled\n"),
    );
    keep().unwrap();
    assert!(!home.loaded(CAPTIONS));
}
