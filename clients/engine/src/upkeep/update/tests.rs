use super::{install::*, *};
use crate::{
    base::error::Kind,
    test_http::{Peer, Reply},
    upkeep::former::{self, tests::Quiet},
};
use muselens_core::computers::app_folder::AppFolder;
use muselens_release::{
    MANIFEST_FILE, Manifest, Package, SIGNATURE_FILE, Signer, Target, TrustedKeys,
};
use serde_json::json;
use std::{cell::RefCell, time::Duration};
use tempfile::TempDir;

const TARGET: Option<Target> = Some(Target::MacArm64);

struct Release {
    manifest: String,
    signature: String,
    keys: TrustedKeys,
}
fn release(folder: &Path, build: i64) -> Release {
    release_that_asks(folder, build, 0)
}
fn release_that_asks(folder: &Path, build: i64, asks_below: i64) -> Release {
    let signer = Signer::from_hex(&"07".repeat(32)).unwrap();
    fs::create_dir_all(folder).unwrap();
    let file = folder.join("MuseLens.dmg");
    fs::write(&file, b"the new app").unwrap();
    let manifest = serde_json::to_string(&Manifest {
        format: 1,
        version: "0.00.12".into(),
        build,
        commit: "3".repeat(40),
        notes: vec!["새 기능".into()],
        asks_below,
        database: "4".repeat(64),
        contract: Default::default(),
        server: None,
        packages: vec![Package::describe(Target::MacArm64, &file).unwrap()],
    })
    .unwrap();
    let signature = signer.sign(manifest.as_bytes());
    fs::write(folder.join(MANIFEST_FILE), &manifest).unwrap();
    fs::write(folder.join(SIGNATURE_FILE), &signature).unwrap();
    Release {
        manifest,
        signature,
        keys: TrustedKeys::from_hex(&[&signer.public_hex()]).unwrap(),
    }
}
fn offers(release: &Release, build: i64) -> Reply {
    Reply::Json(
        200,
        json!({"make_way": false, "offered":
            {"build": build, "manifest": release.manifest, "signature": release.signature}}),
    )
}

#[tokio::test]
async fn a_broken_transfer_goes_on_and_only_the_published_file_is_kept() {
    let home = TempDir::new().unwrap();
    let release = release(&home.path().join("shop"), 161);
    let folder = Folder(home.path().join("updates"));
    let agent = uuid::Uuid::new_v4();
    let first = Peer::start(
        vec![
            offers(&release, 161),
            Reply::Raw(200, "application/octet-stream", b"the "),
        ],
        agent,
    )
    .await;
    let fetches = std::cell::RefCell::new(Vec::new());
    let look = |api: &crate::server::api::ApiClient, present| {
        let (api, folder, keys) = (api.clone(), folder.clone(), release.keys.clone());
        let fetches = &fetches;
        async move {
            look(&api, &folder, &keys, present, TARGET, |version| {
                fetches.borrow_mut().push(version.to_owned());
            })
            .await
        }
    };
    let error = look(&first.client, 160).await.unwrap_err();
    assert_eq!(error.kind, Kind::Transport);
    first.finish().await;

    // The rest arrives, but is not what was published.
    let second = Peer::start(
        vec![
            offers(&release, 161),
            Reply::Part("bytes 4-10/11", b"old app"),
            offers(&release, 161),
            Reply::Raw(200, "application/octet-stream", b"the new app"),
            offers(&release, 161),
            offers(&release, 161),
        ],
        agent,
    )
    .await;
    let error = look(&second.client, 160).await.unwrap_err();
    assert_eq!(error.kind, Kind::Validation);
    let offer = look(&second.client, 160).await.unwrap().unwrap();
    assert_eq!((offer.build, offer.version.as_str()), (161, "0.00.12"));
    // Everything is here, so nothing is fetched again.
    assert!(look(&second.client, 160).await.unwrap().is_some());
    assert_eq!(*fetches.borrow(), ["0.00.12"; 3]);
    // The installed one is as new.
    assert_eq!(look(&second.client, 161).await.unwrap(), None);
    assert!(!folder.offer().exists());
    let seen = second.finish().await;
    assert_eq!(seen[1].path, "/api/v1/updates/161/MuseLens.dmg");
    assert!(seen[1].authenticated);
    assert_eq!(seen[1].headers["range"], "bytes=4-");
    assert!(!seen[3].headers.contains_key("range"));
}

#[tokio::test]
async fn only_the_apps_before_a_build_ask() {
    let home = TempDir::new().unwrap();
    let release = release_that_asks(&home.path().join("shop"), 165, 164);
    let folder = Folder(home.path().join("updates"));
    fs::create_dir_all(folder.offer()).unwrap();
    fs::copy(
        home.path().join("shop/MuseLens.dmg"),
        folder.offer().join("MuseLens.dmg"),
    )
    .unwrap();
    fs::write(folder.offer().join(MANIFEST_FILE), &release.manifest).unwrap();
    let replies = vec![offers(&release, 165), offers(&release, 165)];
    let peer = Peer::start(replies, uuid::Uuid::new_v4()).await;
    for (present, asks) in [(163, true), (164, false)] {
        let offer = look(
            &peer.client,
            &folder,
            &release.keys,
            present,
            TARGET,
            |_| (),
        )
        .await;
        assert_eq!(offer.unwrap().unwrap().asks, asks);
    }
    peer.finish().await;
}

#[tokio::test]
async fn a_release_of_somebody_else_is_never_fetched() {
    let home = TempDir::new().unwrap();
    let release = release(&home.path().join("shop"), 161);
    let peer = Peer::start(vec![offers(&release, 161)], uuid::Uuid::new_v4()).await;
    let keys = TrustedKeys::from_hex(&[&Signer::new().public_hex()]).unwrap();
    let folder = Folder(home.path().join("updates"));
    let error = look(&peer.client, &folder, &keys, 160, TARGET, |_| ())
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Validation);
    assert_eq!(peer.finish().await.len(), 1);
}

/// What the new version does after it was started.
#[derive(Clone, Copy, PartialEq)]
enum New {
    Works,
    Silent,
    Ends,
    NoServer,
    Closed,
}
struct Fake {
    plan: Install,
    new: New,
    refuses: Option<Problem>,
    app: RefCell<&'static str>,
    kept: RefCell<bool>,
    guarded: RefCell<Option<bool>>,
    log: RefCell<Vec<String>>,
}
impl Machine for Fake {
    fn prepare(&self, _: &Path, _: i64) -> Step {
        self.refuses.map_or(Ok(()), Err)
    }
    fn replace(&self, package: &Path, _: i64) -> Step {
        assert_eq!(fs::read(package).unwrap(), b"the new app");
        assert_eq!(*self.guarded.borrow(), Some(true));
        *self.app.borrow_mut() = "new";
        *self.kept.borrow_mut() = true;
        Ok(())
    }
    fn guard(&self, on: bool) {
        *self.guarded.borrow_mut() = Some(on);
    }
    fn restore(&self, _: i64) -> Step {
        *self.app.borrow_mut() = "old";
        Ok(())
    }
    fn forget(&self) -> io::Result<()> {
        *self.kept.borrow_mut() = false;
        Ok(())
    }
    fn start(&self, arguments: &[&str]) -> io::Result<()> {
        let app = *self.app.borrow();
        self.log
            .borrow_mut()
            .push(format!("start {app} {}", arguments.join(" ")));
        if app == "old" {
            return Ok(());
        }
        let folder = &self.plan.folder;
        // As the app does before it opens its data.
        let copy = beside(&self.plan.data, "-before-0.0.12");
        if !copy.exists() {
            fs::create_dir(&copy).unwrap();
            fs::copy(self.plan.data.join("state"), copy.join("state")).unwrap();
        }
        // The version before needs its folder until this is decided.
        let look = former::look(&self.folders(), &Quiet);
        assert_eq!(look.waits, Some(former::Waits::Update));
        assert_eq!((look.data, look.due), (self.plan.data.clone(), false));
        fs::write(self.plan.data.join("state"), "changed").unwrap();
        if self.new != New::Silent {
            write(&folder.running(), &77).unwrap();
        }
        match self.new {
            New::Works => write(&folder.works(), &161).unwrap(),
            New::Closed => fs::write(folder.closed(), "").unwrap(),
            _ => {}
        }
        Ok(())
    }
    fn alive(&self, process: u32) -> bool {
        assert_eq!(process, 77);
        self.new != New::Ends
    }
    fn stop(&self, process: u32) {
        self.log.borrow_mut().push(format!("stop {process}"));
    }
}
impl Fake {
    /// As if these were the data of a version with the former name.
    fn folders(&self) -> AppFolder {
        AppFolder {
            own: self.plan.data.with_file_name("own"),
            former: self.plan.data.clone(),
        }
    }
}
struct Computer {
    _home: TempDir,
    keys: TrustedKeys,
    fake: Fake,
}
impl Computer {
    fn new(new: New) -> Self {
        let home = TempDir::new().unwrap();
        let folder = Folder(home.path().join("data-updates"));
        let keys = release(&folder.offer(), 161).keys;
        let data = home.path().join("data");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("state"), "before").unwrap();
        let moment = Duration::from_millis(40);
        let plan = Install {
            folder,
            data,
            hidden: true,
            patience: Patience {
                start: moment,
                server: moment,
                look: Duration::from_millis(5),
            },
        };
        Self {
            _home: home,
            keys,
            fake: Fake {
                plan,
                new,
                refuses: None,
                app: RefCell::new("old"),
                kept: RefCell::new(false),
                guarded: RefCell::default(),
                log: RefCell::default(),
            },
        }
    }
    fn install(&self, resume: bool) -> Option<Last> {
        let present = if resume { 161 } else { 160 };
        install(
            &self.fake.plan,
            &self.fake,
            &self.keys,
            TARGET,
            present,
            resume,
        )
        .unwrap()
    }
    /// What was noted when the power went.
    fn trial(&self, stage: &str) -> serde_json::Value {
        let data = &self.fake.plan.data;
        json!({"build": 161, "version": "0.00.12", "had_copy": false, "data": data,
            "copy": beside(data, "-before-0.0.12"), "stage": stage})
    }
    fn state(&self) -> String {
        fs::read_to_string(self.fake.plan.data.join("state")).unwrap()
    }
    fn log(&self) -> Vec<String> {
        self.fake.log.take()
    }
}

#[test]
fn a_file_that_another_program_holds_is_waited_for() {
    let code = std::io::Error::from_raw_os_error;
    assert!(held(&code(32)) && held(&code(33)));
    assert!(held(&std::io::ErrorKind::PermissionDenied.into()));
    assert!(!held(&std::io::ErrorKind::NotFound.into()));
}

#[test]
fn a_new_version_that_reaches_the_server_stays() {
    let computer = Computer::new(New::Works);
    let data = &computer.fake.plan.data;
    for version in ["0.0.9", "0.0.10", "0.0.11"] {
        fs::create_dir(beside(data, &format!("-before-{version}"))).unwrap();
    }
    let last = computer.install(false).unwrap();
    assert_eq!((last.build, last.problem, last.failures), (161, None, 0));
    assert_eq!(computer.log(), ["start new --updated --hidden"]);
    assert_eq!(computer.state(), "changed");
    assert!(!*computer.fake.kept.borrow());
    let folder = &computer.fake.plan.folder;
    assert!(!folder.offer().exists() && !folder.trial().exists());
    assert_eq!(read::<Last>(&folder.last()), Some(last));
    let left = |version: &str| beside(data, &format!("-before-{version}")).exists();
    assert!(!left("0.0.9") && !left("0.0.10") && left("0.0.11") && left("0.0.12"));

    // Now it is decided, and the data may get their new name with everything beside them.
    let folders = computer.fake.folders();
    let moved = former::go(&folders, &Quiet);
    assert_eq!((&moved.data, moved.problem), (&folders.own, None));
    let own = fs::read_to_string(folders.own.join("state")).unwrap();
    assert_eq!(own, "changed");
    for beside_it in ["-before-0.0.11", "-before-0.0.12", "-updates"] {
        assert!(beside(&folders.own, beside_it).exists());
    }
    assert!(!folder.0.exists() && !data.exists());
}

#[test]
fn anything_else_brings_the_version_before_back_with_its_data() {
    for (new, problem, log) in [
        (
            New::Silent,
            Problem::DidNotStart,
            vec!["start old --not-updated --hidden"],
        ),
        (
            New::Ends,
            Problem::DidNotStart,
            vec!["start old --not-updated --hidden"],
        ),
        (
            New::NoServer,
            Problem::NoServer,
            vec!["stop 77", "start old --not-updated --hidden"],
        ),
        (New::Closed, Problem::Closed, vec!["stop 77"]),
    ] {
        let computer = Computer::new(new);
        for time in 1..=2 {
            let last = computer.install(false).unwrap();
            assert_eq!(last.problem, Some(problem));
            assert_eq!(last.failures, if new == New::Closed { 0 } else { time });
            assert_eq!(computer.log()[1..], log);
            assert_eq!(*computer.fake.app.borrow(), "old");
            assert_eq!(computer.state(), "before");
            assert!(!computer.fake.folders().own.exists());
            assert!(!beside(&computer.fake.plan.data, "-before-0.0.12").exists());
            assert!(!beside(&computer.fake.plan.data, "-not-used").exists());
        }
    }
}

#[test]
fn a_copy_of_the_data_that_was_there_already_is_not_used() {
    let computer = Computer::new(New::NoServer);
    let copy = beside(&computer.fake.plan.data, "-before-0.0.12");
    fs::create_dir(&copy).unwrap();
    fs::write(copy.join("state"), "much older").unwrap();
    computer.install(false).unwrap();
    assert_eq!(computer.state(), "changed");
    assert!(copy.exists());
}

#[test]
fn a_way_back_that_was_cut_off_is_finished() {
    // Before the data were moved, between the two moves, and after both.
    for step in 0..3 {
        // Started by the system, or by the new version, which was still in place.
        for by_the_app in [false, true] {
            let computer = Computer::new(New::NoServer);
            let (plan, app) = (&computer.fake.plan, &computer.fake.app);
            *app.borrow_mut() = "new";
            let copy = beside(&plan.data, "-before-0.0.12");
            let aside = beside(&plan.data, "-not-used");
            if step < 2 {
                fs::create_dir(&copy).unwrap();
                fs::write(copy.join("state"), "before").unwrap();
                fs::write(plan.data.join("state"), "changed").unwrap();
            }
            if step == 1 {
                fs::rename(&plan.data, &aside).unwrap();
            }
            write(&plan.folder.trial(), &computer.trial("going_back")).unwrap();
            let last = if by_the_app {
                write(&plan.folder.running(), &77).unwrap();
                computer.install(true)
            } else {
                recover(&plan.folder, &computer.fake).unwrap()
            };
            assert_eq!(last.unwrap().problem, Some(Problem::NotInstalled));
            assert_eq!(
                (*app.borrow(), computer.state().as_str()),
                ("old", "before")
            );
            assert!(!copy.exists() && !aside.exists() && !plan.folder.trial().exists());
            assert_eq!(*computer.fake.guarded.borrow(), Some(false));
            assert_eq!(computer.log().len(), if by_the_app { 2 } else { 0 });
        }
    }
}

#[test]
fn the_system_repairs_only_an_app_in_pieces() {
    let computer = Computer::new(New::Works);
    let folder = &computer.fake.plan.folder;
    assert_eq!(recover(folder, &computer.fake).unwrap(), None);
    *computer.fake.app.borrow_mut() = "new";
    write(&folder.trial(), &computer.trial("trying")).unwrap();
    assert_eq!(recover(folder, &computer.fake).unwrap(), None);
    assert_eq!(*computer.fake.app.borrow(), "new");
    assert!(folder.trial().exists());
    write(&folder.trial(), &computer.trial("installing")).unwrap();
    assert!(recover(folder, &computer.fake).unwrap().is_some());
    assert_eq!(*computer.fake.app.borrow(), "old");
}

#[test]
fn the_app_starts_again_when_nothing_can_be_noted() {
    let computer = Computer::new(New::NoServer);
    // Cannot be replaced by a file.
    fs::create_dir_all(computer.fake.plan.folder.last().join("in the way")).unwrap();
    computer.install(false).unwrap();
    assert_eq!(
        computer.log().last().unwrap(),
        "start old --not-updated --hidden"
    );
}

#[test]
fn a_package_that_was_changed_or_does_not_fit_replaces_nothing() {
    let mut computer = Computer::new(New::Works);
    let package = computer.fake.plan.folder.offer().join("MuseLens.dmg");
    fs::write(&package, b"the bad app").unwrap();
    let last = computer.install(false).unwrap();
    assert_eq!(last.problem, Some(Problem::NotGenuine));
    assert_eq!(computer.log(), ["start old --not-updated --hidden"]);
    assert!(!computer.fake.plan.folder.offer().exists());

    release(&computer.fake.plan.folder.offer(), 161);
    computer.fake.refuses = Some(Problem::NoSpace);
    let last = computer.install(false).unwrap();
    assert_eq!((last.problem, last.failures), (Some(Problem::NoSpace), 1));
    assert_eq!(computer.log(), ["start old --not-updated --hidden"]);
    assert_eq!(computer.state(), "before");
    // The package is good and stays for the next time.
    assert!(computer.fake.plan.folder.offer().exists());
}

#[test]
fn a_trial_that_was_interrupted_goes_on_when_the_new_version_runs_again() {
    let computer = Computer::new(New::Works);
    assert_eq!(computer.install(true), None);
    let folder = computer.fake.plan.folder.clone();
    let trial = computer.trial("trying");
    write(&folder.trial(), &trial).unwrap();
    write(&folder.running(), &77).unwrap();
    write(&folder.works(), &161).unwrap();
    fs::write(folder.closed(), "").unwrap();
    let last = computer.install(true).unwrap();
    assert_eq!(last.problem, None);
    assert!(computer.log().is_empty());

    // Two at a time never happen.
    let lock = fs::File::create(folder.lock()).unwrap();
    lock.lock().unwrap();
    write(&folder.trial(), &trial).unwrap();
    assert_eq!(computer.install(true), None);
    assert!(folder.trial().exists());
}
