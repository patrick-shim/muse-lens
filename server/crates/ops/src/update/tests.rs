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
    log: Vec<String>,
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
                log: Vec::new(),
                broken: Vec::new(),
            }),
            shop: Mutex::default(),
        }
    }

    fn publish(&self, build: i64, database: &str) {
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
            version: format!("0.01.{}", build - 160),
            build,
            commit: COMMIT.into(),
            notes: vec!["새 버전".into()],
            asks_below: 0,
            database: database.into(),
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
        self.machine().log.push(format!("fetch {}", package.file));
        fs::write(path, &self.shop.lock().unwrap().files[&package.file]).unwrap();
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
    assert_eq!(world.pass().await.apps, Some(160));
    assert_eq!(world.log(), ["fetch MuseLens.dmg"]);
    assert_eq!(world.shelf().offered().unwrap().build, 160);
    assert_eq!(world.finds(), (Some(160), OLD.into(), 160));
    let status = world.pass().await;
    assert_eq!((status.state, status.next), (UpdateState::UpToDate, None));
    assert!(world.log().is_empty());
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
async fn a_server_that_was_taken_over_is_started_once_more_when_idle() {
    let world = World::new();
    let mut memory = world.memory();
    memory.unannounced = true;
    memory.save(&world.home.path().join("updates")).unwrap();
    world.machine().busy = true;
    world.updater().pass().await.unwrap();
    assert!(world.log().is_empty());
    world.machine().busy = false;
    world.pass().await;
    world.pass().await;
    assert_eq!(world.log(), ["start 160"]);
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
    });
    memory.interrupted = Some(161);
    memory.save(&world.home.path().join("updates")).unwrap();
    world.machine().running = None;
    world.machine().database = NEW.into();
    assert_eq!(world.pass().await.problem, Some(UpdateProblem::WentBack));
    assert_eq!(world.finds(), (Some(160), OLD.into(), 160));
    assert_eq!(world.shelf().agreed(), None);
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
        changes(release.path(), &id(from), &id(to)).map(|way| {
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

/// The folders as they are on a server that was installed by hand: the release holds the
/// secrets of the database and the operator's settings point into it.
fn installed_by_hand(folder: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let home = folder.join("unified");
    let present = home.join("u10");
    for part in ["bin", "settings", "database-settings"] {
        fs::create_dir_all(present.join(part)).unwrap();
    }
    fs::create_dir_all(home.join("bin")).unwrap();
    fs::create_dir_all(home.join("settings")).unwrap();
    let private = |path: PathBuf, content: String| {
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    };
    fs::write(present.join("compose.unified.yaml"), "services").unwrap();
    fs::write(present.join("bin/muselens-ops"), "program").unwrap();
    fs::write(home.join("bin/muselens-ops"), "older").unwrap();
    fs::write(home.join("bin/muselens-caption-source"), "source").unwrap();
    private(present.join("database-settings/chosen"), "database".into());
    for name in ["RUNTIME", "SCHEMA"] {
        private(present.join("settings").join(name), format!("dsn {name}"));
    }
    let secrets = present.join("settings");
    private(
        present.join(".env"),
        format!(
            "# by hand\nMUSELENS_IMAGE_TAG=abc\nMUSELENS_HTTP_PORT=8081\nMUSELENS_STANDALONE_RUNTIME_DSN_FILE={0}/RUNTIME\nMUSELENS_STAGING_HOST_PATH=/srv/staging\n",
            secrets.display()
        ),
    );
    private(
        home.join("settings/operator.env"),
        format!(
            "MUSELENS_POSTGRES_RUNTIME_DSN_FILE={0}/RUNTIME\nMUSELENS_POSTGRES_SCHEMA_DSN_FILE={0}/SCHEMA\n",
            secrets.display()
        ),
    );
    let updater = folder.join("updater");
    fs::write(&updater, "updater").unwrap();
    (home, present, updater)
}

fn by_hand() -> Installed {
    Installed {
        version: "0.00.11".into(),
        build: 160,
    }
}

#[test]
fn adopting_leaves_nothing_that_needs_the_folder_of_the_release() {
    let folder = tempfile::tempdir().unwrap();
    let (home, present, updater) = installed_by_hand(folder.path());
    adopt(&home, &present, &updater, by_hand()).unwrap();
    fs::remove_dir_all(&present).unwrap();

    let read = |name: &str| fs::read_to_string(home.join(name)).unwrap();
    assert_eq!(read("current/release.env"), "MUSELENS_IMAGE_TAG=abc\n");
    assert_eq!(read("bin/muselens-ops"), "updater");
    assert_eq!(read("bin/muselens-caption-source"), "source");
    assert!(home.join("bin").is_symlink());
    assert!(home.join("bin-before-updates/muselens-ops").exists());
    let settings = home.join("settings");
    assert_eq!(
        read("settings/server.env"),
        format!(
            "# by hand\nMUSELENS_HTTP_PORT=8081\nMUSELENS_STANDALONE_RUNTIME_DSN_FILE={0}/RUNTIME\nMUSELENS_STAGING_HOST_PATH=/srv/staging\nMUSELENS_DATABASE_SETTINGS_DIR={0}/database-settings\nMUSELENS_UPDATES_DIR={1}\n",
            settings.display(),
            home.join("updates").display()
        )
    );
    assert_eq!(
        read("settings/operator.env"),
        format!(
            "MUSELENS_POSTGRES_RUNTIME_DSN_FILE={0}/RUNTIME\nMUSELENS_POSTGRES_SCHEMA_DSN_FILE={0}/SCHEMA\n",
            settings.display()
        )
    );
    assert_eq!(read("settings/RUNTIME"), "dsn RUNTIME");
    assert_eq!(read("settings/SCHEMA"), "dsn SCHEMA");
    assert_eq!(read("settings/database-settings/chosen"), "database");
    for private in ["RUNTIME", "SCHEMA", "operator.env", "server.env"] {
        let mode = fs::metadata(settings.join(private)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600, "{private}");
    }
    assert_eq!(
        Memory::load(&home.join("updates")).unwrap(),
        Memory::adopting(by_hand())
    );
    assert!(
        adopt(&home, &present, &updater, by_hand()).is_err(),
        "Only once"
    );
}

#[test]
fn adopting_goes_on_after_it_was_cut_off() {
    let folder = tempfile::tempdir().unwrap();
    let (home, present, updater) = installed_by_hand(folder.path());
    adopt(&home, &present, &updater, by_hand()).unwrap();
    let whole = fs::read_to_string(home.join("settings/server.env")).unwrap();
    fs::remove_file(home.join("updates/memory.json")).unwrap();
    adopt(&home, &present, &updater, by_hand()).unwrap();
    assert_eq!(
        fs::read_to_string(home.join("settings/server.env")).unwrap(),
        whole
    );
}

#[test]
fn adopting_changes_nothing_when_something_cannot_be_brought_along() {
    // Another file of the same name is there already.
    let folder = tempfile::tempdir().unwrap();
    let (home, present, updater) = installed_by_hand(folder.path());
    fs::write(home.join("settings/SCHEMA"), "another").unwrap();
    assert!(adopt(&home, &present, &updater, by_hand()).is_err());
    assert!(!home.join("releases").exists());
    assert_eq!(
        fs::read_to_string(home.join("settings/SCHEMA")).unwrap(),
        "another"
    );

    // Photos on their way are in the folder of the release.
    let folder = tempfile::tempdir().unwrap();
    let (home, present, updater) = installed_by_hand(folder.path());
    let settings = present.join(".env");
    let text = fs::read_to_string(&settings).unwrap();
    fs::create_dir(present.join("staging")).unwrap();
    let inside = present.join("staging").display().to_string();
    fs::write(&settings, text.replace("/srv/staging", &inside)).unwrap();
    let refused = adopt(&home, &present, &updater, by_hand()).unwrap_err();
    assert!(refused.message.contains("MUSELENS_STAGING_HOST_PATH"));
    assert!(!home.join("releases").exists());
}
