//! Every way a pass can go, with a made-up GitHub and a made-up machine. The machine keeps
//! what runs and which schema the database has, so each case ends with what the owner
//! would find.
use super::*;
use muselens_release::Signer;
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

const OLD: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const COMMIT: &str = "3333333333333333333333333333333333333333";

struct World {
    home: tempfile::TempDir,
    signer: Signer,
    machine: Mutex<Machine>,
    shop: Mutex<Shop>,
}

struct Machine {
    running: Option<i64>,
    database: String,
    busy: bool,
    still: bool,
    log: Vec<String>,
    /// What the apps were told of while a file came.
    coming: Option<i64>,
    /// Steps that fail, by the text they leave in the log.
    broken: Vec<String>,
}

#[derive(Default)]
struct Shop {
    published: Option<(Vec<u8>, String)>,
    files: std::collections::BTreeMap<String, Vec<u8>>,
    problem: Option<UpdateProblem>,
}

fn tar_of(files: &[(&str, &str)]) -> Vec<u8> {
    let mut archive = tar::Builder::new(Vec::new());
    for (name, content) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o600);
        archive
            .append_data(&mut header, name, content.as_bytes())
            .unwrap();
    }
    archive.into_inner().unwrap()
}

impl World {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join("updates")).unwrap();
        fs::create_dir_all(home.path().join("releases/160")).unwrap();
        point_to(&home.path().join("current"), "releases/160").unwrap();
        Memory::new(Installed {
            version: "0.00.11".into(),
            build: 160,
        })
        .save(&home.path().join("updates"))
        .unwrap();
        Self {
            home,
            signer: Signer::from_hex(&"07".repeat(32)).unwrap(),
            machine: Mutex::new(Machine {
                running: Some(160),
                database: OLD.into(),
                busy: false,
                still: false,
                log: Vec::new(),
                coming: None,
                broken: Vec::new(),
            }),
            shop: Mutex::default(),
        }
    }

    fn publish(&self, build: i64, database: &str) {
        self.publish_both(build, build, database);
    }
    fn publish_both(&self, app: i64, server: i64, database: &str) {
        let scripts = [
            ("compose.unified.yaml", "services"),
            ("database/1111111111111111-2222222222222222.sql", "there"),
            ("database/2222222222222222-1111111111111111.sql", "back"),
        ];
        let mut shop = self.shop.lock().unwrap();
        shop.files.clear();
        let mut packages = Vec::new();
        for (target, name, content) in [
            (Target::Server, "server.tar", tar_of(&scripts)),
            (Target::MacArm64, "MuseLens.dmg", b"mac".to_vec()),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join(name);
            fs::write(&path, &content).unwrap();
            packages.push(Package::describe(target, &path).unwrap());
            shop.files.insert(name.into(), content);
        }
        let manifest = serde_json::to_vec(&Manifest {
            format: 1,
            version: format!("0.01.{}", app - 160),
            build: app,
            commit: COMMIT.into(),
            notes: vec!["새 버전".into()],
            notes_en: vec!["A new version".into()],
            asks_below: 0,
            database: database.into(),
            contract: Default::default(),
            // As it was before 0.00.15 when both are one.
            server: (app != server).then(|| ServerPart {
                version: format!("0.02.{}", server - 160),
                build: server,
                notes: vec!["새 서버".into()],
                notes_en: vec!["A new server".into()],
                contract: Default::default(),
            }),
            packages,
        })
        .unwrap();
        let signature = self.signer.sign(&manifest);
        shop.published = Some((manifest, signature));
    }

    async fn pass(&self) -> UpdateStatus {
        self.updater().pass().await.unwrap();
        self.shelf().status().unwrap()
    }
    fn updater(&self) -> Updater<'_> {
        Updater {
            home: self.home.path().to_owned(),
            keys: TrustedKeys::from_hex(&[&self.signer.public_hex()]).unwrap(),
            releases: self,
            host: self,
            patience: Patience {
                work: Duration::ZERO,
                ask_every: Duration::ZERO,
                settle: Duration::ZERO,
            },
        }
    }
    fn shelf(&self) -> Shelf {
        Shelf::new(&self.home.path().join("updates"))
    }
    fn memory(&self) -> Memory {
        Memory::load(&self.home.path().join("updates")).unwrap()
    }
    fn machine(&self) -> std::sync::MutexGuard<'_, Machine> {
        self.machine.lock().unwrap()
    }
    fn breaks(&self, steps: &[&str]) {
        self.machine().broken = steps.iter().map(|step| (*step).to_owned()).collect();
    }
    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.machine().log)
    }
    /// What the owner finds: the running build, the schema and what `current` names.
    fn finds(&self) -> (Option<i64>, String, i64) {
        let machine = self.machine();
        let current = fs::read_link(self.home.path().join("current")).unwrap();
        (
            machine.running,
            machine.database.clone(),
            build_of(&current),
        )
    }
}

fn build_of(release: &Path) -> i64 {
    release
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap()
}

impl Machine {
    fn step(&mut self, name: String) -> Result<()> {
        let broken = self.broken.contains(&name);
        self.log.push(name);
        if broken {
            return Err(Error::unavailable("Made to fail."));
        }
        Ok(())
    }
}

#[async_trait]
impl Releases for World {
    async fn latest(&self) -> std::result::Result<Option<Published>, UpdateProblem> {
        let shop = self.shop.lock().unwrap();
        if let Some(problem) = shop.problem {
            return Err(problem);
        }
        Ok(shop
            .published
            .clone()
            .map(|(manifest, signature)| Published {
                manifest,
                signature,
            }))
    }
    async fn fetch(
        &self,
        package: &Package,
        path: &Path,
    ) -> std::result::Result<(), UpdateProblem> {
        let coming = self.shelf().status().and_then(|status| status.coming);
        let mut machine = self.machine();
        machine.log.push(format!("fetch {}", package.file));
        machine.coming = coming.map(|app| app.build);
        drop(machine);
        // As GitHub answers for a file that a release does not have.
        let shop = self.shop.lock().unwrap();
        let file = shop.files.get(&package.file);
        fs::write(path, file.ok_or(UpdateProblem::NotGenuine)?).unwrap();
        Ok(())
    }
}

#[async_trait]
impl Host for World {
    async fn load(&self, _: &Path, build: i64) -> Result<()> {
        self.machine().step(format!("load {build}"))
    }
    async fn database(&self) -> Result<String> {
        Ok(self.machine().database.clone())
    }
    async fn change_database(&self, script: &Path) -> Result<()> {
        assert_eq!(
            self.machine().running,
            None,
            "Changed under a running server"
        );
        let text = fs::read_to_string(script).unwrap();
        self.machine().step(text.clone())?;
        self.machine().database = if text == "there" { NEW } else { OLD }.into();
        Ok(())
    }
    async fn back_up(&self, kept: bool) -> Result<()> {
        self.machine()
            .step(if kept { "backup kept" } else { "backup" }.into())
    }
    async fn idle(&self) -> Result<bool> {
        Ok(!self.machine().busy)
    }
    async fn stands_still(&self) -> Result<bool> {
        Ok(self.machine().still)
    }
    async fn stop(&self, _: &Path) -> Result<()> {
        let mut machine = self.machine();
        machine.step("stop".into())?;
        machine.running = None;
        Ok(())
    }
    async fn start(&self, release: &Path) -> Result<()> {
        let build = build_of(release);
        let mut machine = self.machine();
        machine.running = None;
        machine.step(format!("start {build}"))?;
        machine.running = Some(build);
        Ok(())
    }
    async fn works(&self, release: &Path, _: &str) -> bool {
        let machine = self.machine();
        let build = build_of(release);
        machine.running == Some(build) && !machine.broken.contains(&format!("works {build}"))
    }
    async fn record(&self, _: &Path, installed: &Installed, database: &str) -> Result<()> {
        assert_eq!(self.machine().database, database);
        self.machine().step(format!("record {}", installed.build))
    }
    async fn unload(&self, release: &Path) {
        let _ = self.machine().step(format!("unload {}", build_of(release)));
    }
}

#[tokio::test]
async fn a_new_release_is_installed_and_then_offered_to_apps() {
    let world = World::new();
    let status = world.pass().await;
    assert_eq!((status.state, status.next), (UpdateState::UpToDate, None));
    world.publish(161, OLD);
    let status = world.pass().await;
    assert_eq!(
        world.log(),
        [
            "fetch server.tar",
            "fetch MuseLens.dmg",
            "load 161",
            "backup",
            "start 161",
            "record 161"
        ]
    );
    assert_eq!(world.finds(), (Some(161), OLD.into(), 161));
    assert_eq!((status.apps, status.problem), (Some(161), None));
    assert_eq!(world.shelf().offered().unwrap().build, 161);

    // The same release again is nothing new, and the one before the last goes away.
    world.pass().await;
    assert!(world.log().is_empty());
    world.publish(162, OLD);
    world.pass().await;
    assert!(world.log().contains(&"unload 160".to_owned()));
    let mut left: Vec<_> = fs::read_dir(world.home.path().join("releases"))
        .unwrap()
        .map(|entry| build_of(&entry.unwrap().path()))
        .collect();
    left.sort();
    assert_eq!(left, [161, 162]);
    assert!(world.shelf().package(161, "MuseLens.dmg").is_none());
    assert!(world.shelf().package(162, "MuseLens.dmg").is_some());
}

#[tokio::test]
async fn a_release_that_was_installed_by_hand_is_offered_to_apps_too() {
    let world = World::new();
    world.publish(160, OLD);
    let status = world.pass().await;
    assert_eq!((status.apps, status.coming), (Some(160), None));
    assert_eq!(world.log(), ["fetch MuseLens.dmg"]);
    // Said while it came, also when the server itself stays.
    assert_eq!(world.machine().coming, Some(160));
    assert_eq!(world.shelf().offered().unwrap().build, 160);
    assert_eq!(world.finds(), (Some(160), OLD.into(), 160));
    let status = world.pass().await;
    assert_eq!((status.state, status.next), (UpdateState::UpToDate, None));
    assert!(world.log().is_empty());
}

#[tokio::test]
async fn a_release_may_raise_only_the_server_or_only_the_app() {
    let world = World::new();
    world.publish(161, OLD);
    world.pass().await;
    world.log();

    // The apps keep what they have, and nothing of theirs is fetched again.
    world.publish_both(161, 162, OLD);
    world.machine().busy = true;
    let next = world.pass().await.next.unwrap();
    assert_eq!((next.version.as_str(), next.build), ("0.02.2", 162));
    assert_eq!(next.notes, ["새 서버"]);
    assert_eq!(next.notes_en, ["A new server"]);
    world.machine().busy = false;
    let status = world.pass().await;
    assert_eq!(
        world.log(),
        [
            "fetch server.tar",
            "load 162",
            "backup",
            // The second pass, once nothing runs.
            "load 162",
            "start 162",
            "record 162",
            "unload 160"
        ]
    );
    assert_eq!(world.memory().installed.version, "0.02.2");
    assert_eq!(world.finds(), (Some(162), OLD.into(), 162));
    assert_eq!((status.apps, status.next), (Some(161), None));
    assert!(world.shelf().package(161, "MuseLens.dmg").is_some());

    // The server goes on without being touched, and is not told as something new.
    world.publish_both(163, 162, OLD);
    let status = world.pass().await;
    assert_eq!(world.log(), ["fetch MuseLens.dmg"]);
    assert_eq!(world.finds(), (Some(162), OLD.into(), 162));
    assert_eq!((status.apps, status.next), (Some(163), None));
    assert!(world.shelf().package(163, "MuseLens.dmg").is_some());
    assert!(world.shelf().package(161, "MuseLens.dmg").is_none());
    world.pass().await;
    assert!(world.log().is_empty());

    // Both at once, with the app as the newer one: first the server, then the app.
    world.publish_both(165, 164, OLD);
    world.breaks(&["start 164"]);
    let status = world.pass().await;
    assert_eq!((status.apps, status.next.unwrap().build), (Some(163), 164));
    world.breaks(&[]);
    world.shelf().agree(164).unwrap();
    assert_eq!(world.pass().await.apps, Some(165));
    assert_eq!(world.finds(), (Some(164), OLD.into(), 164));
    let mut left: Vec<_> = fs::read_dir(world.home.path().join("releases"))
        .unwrap()
        .map(|entry| build_of(&entry.unwrap().path()))
        .collect();
    left.sort();
    assert_eq!(left, [162, 164]);
}

#[tokio::test]
async fn an_older_release_is_never_installed() {
    let world = World::new();
    world.publish(159, OLD);
    assert_eq!(world.pass().await.next, None);
    assert!(world.log().is_empty());
}

#[tokio::test]
async fn nothing_from_a_stranger_reaches_the_machine() {
    let world = World::new();
    world.publish(161, OLD);
    let stranger = Signer::from_hex(&"08".repeat(32)).unwrap();
    {
        let mut shop = world.shop.lock().unwrap();
        let (manifest, signature) = shop.published.as_mut().unwrap();
        *signature = stranger.sign(manifest);
    }
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::NotGenuine));
    assert!(world.log().is_empty());

    // A right manifest does not help a changed file.
    world.publish(161, OLD);
    world
        .shop
        .lock()
        .unwrap()
        .files
        .insert("server.tar".into(), tar_of(&[("bin/muselens-ops", "bad")]));
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::NotGenuine));
    assert_eq!(world.log(), ["fetch server.tar"]);
    assert!(!world.home.path().join("releases/161").exists());

    // It is not fetched over and over.
    world.publish(161, OLD);
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::NotGenuine));
    assert!(world.log().is_empty());
    // Published right again, it is installed without anybody's help.
    let mut memory = world.memory();
    memory.mismatch = Some((161, Utc::now() - chrono::TimeDelta::hours(2)));
    memory.save(&world.home.path().join("updates")).unwrap();
    assert_eq!(world.pass().await.problem, None);
    assert_eq!(world.finds().0, Some(161));
}

/// A release whose files are not all there, or not whole, however that came about.
#[tokio::test]
async fn half_a_release_is_taken_by_nobody() {
    for missing in ["server.tar", "MuseLens.dmg"] {
        for part in [false, true] {
            let world = World::new();
            world.publish(161, OLD);
            {
                let mut shop = world.shop.lock().unwrap();
                let whole = shop.files.remove(missing).unwrap();
                if part {
                    let cut = whole[..whole.len() - 1].to_vec();
                    shop.files.insert(missing.into(), cut);
                }
            }
            let status = world.pass().await;
            assert_eq!(status.problem, Some(UpdateProblem::NotGenuine), "{missing}");
            // Neither the server nor an app changes for it.
            assert_eq!(world.finds().0, Some(160), "{missing}");
            assert!(world.shelf().offered().is_none(), "{missing}");
        }
    }
}

#[tokio::test]
async fn a_problem_on_the_way_to_github_passes_by_itself() {
    let world = World::new();
    world.shop.lock().unwrap().problem = Some(UpdateProblem::AccessRefused);
    let status = world.pass().await;
    assert_eq!(status.problem, Some(UpdateProblem::AccessRefused));
    world.shop.lock().unwrap().problem = None;
    assert_eq!(world.pass().await.problem, None);
}

#[tokio::test]
async fn running_work_is_never_cut_off() {
    let world = World::new();
    world.publish(161, OLD);
    world.machine().busy = true;
    let status = world.pass().await;
    assert_eq!(status.state, UpdateState::WaitingForWork);
    assert!(status.holds_work(&Utc::now().into()));
    assert_eq!(world.finds().0, Some(160));
    world.log();
    world.machine().busy = false;
    world.pass().await;
    assert_eq!(
        world.log(),
        ["load 161", "start 161", "record 161"],
        "One backup is enough"
    );
    assert_eq!(world.finds().0, Some(161));
}

#[tokio::test]
async fn nothing_is_installed_while_the_owner_lets_all_work_stand_still() {
    let world = World::new();
    world.publish(161, OLD);
    world.machine().still = true;
    let status = world.pass().await;
    assert_eq!(status.state, UpdateState::UpToDate);
    assert_eq!(world.finds().0, Some(160));
    // The release is fetched ahead. There is not even a backup.
    let log = world.log();
    assert!(log.iter().all(|did| did.starts_with("fetch ")), "{log:?}");
    world.machine().still = false;
    world.pass().await;
    assert_eq!(world.finds().0, Some(161));
}

#[tokio::test]
async fn work_is_not_held_back_for_ever() {
    let world = World::new();
    world.publish(161, OLD);
    world.machine().busy = true;
    world.pass().await;
    let held_for = |minutes| {
        let mut memory = world.memory();
        memory.held = Some((161, Utc::now() - chrono::TimeDelta::minutes(minutes)));
        memory.save(&world.home.path().join("updates")).unwrap();
    };
    held_for(61);
    let status = world.pass().await;
    assert!(!status.holds_work(&Utc::now().into()));
    held_for(5 * 60);
    assert!(world.pass().await.holds_work(&Utc::now().into()));
    held_for(61);
    world.machine().busy = false;
    world.pass().await;
    assert_eq!(world.finds().0, Some(161));
}

#[tokio::test]
async fn a_database_change_waits_for_the_owner() {
    let world = World::new();
    world.publish(161, NEW);
    let status = world.pass().await;
    assert_eq!(status.state, UpdateState::WaitingForOwner);
    assert!(status.next.unwrap().changes_database);
    assert_eq!(world.finds(), (Some(160), OLD.into(), 160));
    // Another build is not this one.
    world.shelf().agree(162).unwrap();
    assert_eq!(world.pass().await.state, UpdateState::WaitingForOwner);
    world.log();
    world.shelf().agree(161).unwrap();
    world.pass().await;
    assert_eq!(
        world.log(),
        [
            "load 161",
            "stop",
            "backup kept",
            "there",
            "start 161",
            "record 161"
        ]
    );
    assert_eq!(world.finds(), (Some(161), NEW.into(), 161));
    assert_eq!(world.shelf().agreed(), None);
}

#[tokio::test]
async fn a_release_without_a_way_to_its_database_is_refused() {
    let world = World::new();
    world.publish(161, &"9".repeat(64));
    let status = world.pass().await;
    assert_eq!(status.problem, Some(UpdateProblem::NotFitting));
    assert_eq!(world.finds().0, Some(160));
}

#[tokio::test]
async fn every_failure_ends_with_the_previous_version() {
    for (database, broken, problem) in [
        (OLD, "load 161", UpdateProblem::NotFitting),
        (OLD, "backup", UpdateProblem::BackupFailed),
        (OLD, "start 161", UpdateProblem::WentBack),
        (OLD, "works 161", UpdateProblem::WentBack),
        (NEW, "stop", UpdateProblem::WentBack),
        (NEW, "backup kept", UpdateProblem::BackupFailed),
        (NEW, "there", UpdateProblem::WentBack),
        (NEW, "start 161", UpdateProblem::WentBack),
        (NEW, "works 161", UpdateProblem::WentBack),
    ] {
        let world = World::new();
        world.publish(161, database);
        world.shelf().prepare().unwrap();
        world.shelf().agree(161).unwrap();
        world.breaks(&[broken]);
        let status = world.pass().await;
        assert_eq!(status.problem, Some(problem), "{database} {broken}");
        assert_eq!(status.apps, None, "{broken}");
        assert_eq!(world.finds(), (Some(160), OLD.into(), 160), "{broken}");
        assert!(world.memory().step.is_none(), "{broken}");
    }
}

#[tokio::test]
async fn a_release_that_failed_is_tried_again_only_when_asked() {
    let world = World::new();
    world.publish(161, OLD);
    world.breaks(&["works 161"]);
    world.pass().await;
    world.breaks(&[]);
    world.log();
    let status = world.pass().await;
    assert_eq!(status.problem, Some(UpdateProblem::WentBack));
    assert!(world.log().is_empty());
    world.shelf().agree(161).unwrap();
    assert_eq!(world.pass().await.problem, None);
    assert_eq!(world.finds().0, Some(161));

    // A newer one needs no answer.
    let world = World::new();
    world.publish(161, OLD);
    world.breaks(&["works 161"]);
    world.pass().await;
    world.publish(162, OLD);
    world.pass().await;
    assert_eq!(world.finds().0, Some(162));
}

#[tokio::test]
async fn a_failed_backup_is_not_repeated_in_every_pass() {
    let world = World::new();
    world.publish(161, OLD);
    world.breaks(&["backup"]);
    world.pass().await;
    world.log();
    assert_eq!(
        world.pass().await.problem,
        Some(UpdateProblem::BackupFailed)
    );
    assert_eq!(world.log(), ["load 161"]);
}

#[tokio::test]
async fn a_trouble_before_the_replacement_is_over_once_that_step_worked() {
    for (database, broken, problem) in [
        (OLD, "backup", UpdateProblem::BackupFailed),
        (OLD, "load 161", UpdateProblem::NotFitting),
        (NEW, "load 161", UpdateProblem::NotFitting),
    ] {
        let world = World::new();
        world.publish(161, database);
        world.shelf().prepare().unwrap();
        world.shelf().agree(161).unwrap();
        world.breaks(&[broken]);
        assert_eq!(world.pass().await.problem, Some(problem), "{broken}");
        let mut memory = world.memory();
        if let Some(prepared) = &mut memory.prepared {
            prepared.at -= chrono::Duration::hours(BACKUP_AGAIN_HOURS);
        }
        memory.save(&world.home.path().join("updates")).unwrap();
        world.breaks(&[]);
        world.machine().busy = true;
        let status = world.pass().await;
        assert_eq!(status.state, UpdateState::WaitingForWork, "{broken}");
        assert_eq!(status.problem, None, "{database} {broken}");
    }
}

/// The machine lost power at any point of the replacement.
#[tokio::test]
async fn a_cut_off_replacement_is_put_right() {
    for (running, database) in [(Some(160), OLD), (None, OLD), (None, NEW), (Some(161), NEW)] {
        let world = World::new();
        world.publish(161, NEW);
        world.pass().await;
        world.shelf().agree(161).unwrap();
        point_to(&world.home.path().join("current"), "releases/161").unwrap();
        let mut memory = world.memory();
        let step = Step {
            from: memory.installed.clone(),
            to: Installed {
                version: "0.01.1".into(),
                build: 161,
            },
            database_before: OLD.into(),
            database_after: NEW.into(),
            release: None,
        };
        memory.step = Some(step.clone());
        memory.save(&world.home.path().join("updates")).unwrap();
        world.machine().running = running;
        world.machine().database = database.into();
        let status = world.pass().await;
        if running == Some(161) {
            assert_eq!(world.finds(), (Some(161), NEW.into(), 161));
            assert_eq!(status.apps, Some(161));
            continue;
        }
        // Nobody is to blame the first time, so it goes on without another question.
        assert_eq!(world.finds(), (Some(161), NEW.into(), 161));
        assert_eq!(status.problem, None);
        continue;
    }
}
#[tokio::test]
async fn a_replacement_that_was_cut_off_twice_goes_back() {
    let world = World::new();
    world.publish(161, NEW);
    world.pass().await;
    world.shelf().agree(161).unwrap();
    let mut memory = world.memory();
    memory.step = Some(Step {
        from: memory.installed.clone(),
        to: Installed {
            version: "0.01.1".into(),
            build: 161,
        },
        database_before: OLD.into(),
        database_after: NEW.into(),
        release: None,
    });
    memory.interrupted = Some(161);
    memory.save(&world.home.path().join("updates")).unwrap();
    world.machine().running = None;
    world.machine().database = NEW.into();
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::WentBack));
    assert_eq!(world.finds(), (Some(160), OLD.into(), 160));
    assert_eq!(world.shelf().agreed(), None);
}

/// `scripts/try-server.sh` runs a server that is not published on a database that it changed.
#[tokio::test]
async fn a_release_that_fails_beside_a_trial_goes_back_to_the_published_database() {
    for broken in ["start 161", "works 161"] {
        let world = World::new();
        let release = world.home.path().join("releases/160");
        fs::create_dir_all(release.join("bin")).unwrap();
        fs::write(release.join("database.identity"), format!("{OLD}\n")).unwrap();
        fs::write(release.join("bin/muselens-ops"), "trial").unwrap();
        fs::write(release.join("bin/muselens-ops.published"), "published").unwrap();
        world.machine().database = NEW.into();
        world.machine().running = Some(1);
        world.publish(161, NEW);
        world.breaks(&[broken]);
        let status = world.pass().await;
        assert_eq!(status.problem, Some(UpdateProblem::WentBack), "{broken}");
        assert_eq!(world.finds(), (Some(160), OLD.into(), 160), "{broken}");
        let program = fs::read_to_string(release.join("bin/muselens-ops")).unwrap();
        assert_eq!(program, "published");
        assert!(!release.join("bin/muselens-ops.published").exists());
    }
}

#[tokio::test]
async fn help_is_asked_for_only_while_nothing_runs() {
    let world = World::new();
    world.publish(161, OLD);
    world.breaks(&["start 161", "start 160"]);
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::NeedsHelp));
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::NeedsHelp));
    // Each pass tries again, so the server returns once the cause is gone.
    world.breaks(&[]);
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::WentBack));
    assert_eq!(world.finds(), (Some(160), OLD.into(), 160));
}

#[tokio::test]
async fn only_one_pass_runs_at_a_time() {
    let world = World::new();
    let other = fs::File::create(world.home.path().join("updates/pass.lock")).unwrap();
    other.lock().unwrap();
    assert!(world.updater().pass().await.is_err());
}

#[test]
fn unpacking_stays_in_its_folder() {
    let folder = tempfile::tempdir().unwrap();
    let package = folder.path().join("server.tar");
    let mut archive = tar::Builder::new(fs::File::create(&package).unwrap());
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    archive.append_link(&mut header, "bin", "/etc").unwrap();
    archive.finish().unwrap();
    assert!(unpack(&package, &folder.path().join("161")).is_err());
    assert!(!folder.path().join("161").exists());
}

#[test]
fn a_way_may_lead_over_several_schemas() {
    let release = tempfile::tempdir().unwrap();
    let folder = release.path().join("database");
    fs::create_dir(&folder).unwrap();
    let id = |letter: &str| letter.repeat(64);
    let name = |a: &str, b: &str| format!("{}-{}.sql", a.repeat(16), b.repeat(16));
    for (a, b) in [("a", "b"), ("b", "a"), ("b", "c"), ("c", "d")] {
        fs::write(folder.join(name(a, b)), "").unwrap();
    }
    let way = |from: &str, to: &str| {
        changes_between(release.path(), &id(from), &id(to)).map(|way| {
            way.iter()
                .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(way("a", "a").unwrap(), Vec::<String>::new());
    assert_eq!(
        way("a", "d").unwrap(),
        [name("a", "b"), name("b", "c"), name("c", "d")]
    );
    assert_eq!(way("d", "a"), None);
}

fn the_first() -> Installed {
    Installed {
        version: "0.00.11".into(),
        build: 160,
    }
}

#[tokio::test]
async fn the_first_server_is_installed_and_goes_on_after_every_cut() {
    let world = World::new();
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path().join("unified");
    let archive = folder.path().join("nas");
    fs::create_dir_all(home.join("settings")).unwrap();
    fs::create_dir(&archive).unwrap();
    fs::write(archive.join("photo"), "photo").unwrap();
    let at = |name: &str| folder.path().join(name).display().to_string();
    for (name, text) in [
        (
            "server.env",
            format!(
                "MUSELENS_UPDATES_DIR={}\nMUSELENS_ARCHIVE_HOST_PATH={}\nMUSELENS_STAGING_HOST_PATH={}\nMUSELENS_DATABASE_SETTINGS_DIR={}\n",
                home.join("updates").display(),
                archive.display(),
                at("staging"),
                at("unified/settings/database-settings"),
            ),
        ),
        (
            "operator.env",
            format!(
                "MUSELENS_BACKUP_DIR={}\nMUSELENS_IMAGE_EVIDENCE_DIR={}\n",
                at("backups"),
                at("evidence")
            ),
        ),
    ] {
        let path = home.join("settings").join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let package = folder.path().join("server.tar");
    fs::write(&package, tar_of(&[("compose.unified.yaml", "services")])).unwrap();
    let installation = Installation {
        home: &home,
        package: &package,
        installed: the_first(),
        database: OLD,
        host: &world,
    };
    world.machine().running = None;
    world.machine().database = NEW.into();
    assert!(installation.run().await.is_err(), "Another schema");
    assert!(!home.join("updates").exists());
    world.machine().database = OLD.into();
    for step in ["load 160", "start 160", "works 160", "record 160"] {
        world.breaks(&[step]);
        assert!(installation.run().await.is_err(), "{step}");
        assert!(Memory::load(&home.join("updates")).is_err(), "{step}");
    }
    world.breaks(&[]);
    installation.run().await.unwrap();
    assert_eq!(world.machine().running, Some(160));
    assert_eq!(
        fs::read_to_string(home.join("current/compose.unified.yaml")).unwrap(),
        "services"
    );
    let memory = Memory::load(&home.join("updates")).unwrap();
    assert_eq!(memory, Memory::new(the_first()));
    assert!(installation.run().await.is_err(), "Only once");
}
