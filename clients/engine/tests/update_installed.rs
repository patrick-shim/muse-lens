//! The updater with a real installed app and a real package, on a test computer only:
//!   MUSELENS_UPDATE_APP=<installed app> MUSELENS_UPDATE_PACKAGE=<dmg or setup>
//!   cargo test --test update_installed -- --ignored --nocapture
//! No server can be reached there. So the first update has to end with the version before,
//! and for the second one this test says in place of the app that the server answered.
use muselens_client_engine::upkeep::update::{
    Folder, Install, Installed, Patience, Problem, install,
};
use muselens_core::{CLIENT_BUILD, CLIENT_VERSION, computers::app_folder};
use muselens_release::{
    MANIFEST_FILE, Manifest, Package, SIGNATURE_FILE, Signer, Target, TrustedKeys,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

const MOMENT: Duration = Duration::from_millis(500);

fn data() -> PathBuf {
    app_folder::installed().unwrap()
}
fn end_the_app() {
    // Also those that are only starting.
    thread::sleep(Duration::from_secs(5));
    let _ = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/IM", "MuseLens.exe", "/T", "/F"])
            .status()
    } else {
        Command::new("pkill").args(["-x", "MuseLens"]).status()
    };
    thread::sleep(Duration::from_secs(5));
}
/// The end of its own records, for whoever reads why this test failed.
fn what_the_app_said(data: &Path) {
    let logs = muselens_core::computers::app_folder::logs(data);
    for entry in fs::read_dir(&logs).into_iter().flatten().flatten() {
        let said = fs::read(entry.path()).unwrap_or_default();
        let said = String::from_utf8_lossy(&said);
        let lines: Vec<_> = said.lines().collect();
        println!("== {}", entry.path().display());
        for line in &lines[lines.len().saturating_sub(40)..] {
            println!("{line}");
        }
    }
}
/// Tells one installed copy from another. On macOS both have the same version.
#[cfg(unix)]
fn mark(app: &Path) -> u64 {
    std::os::unix::fs::MetadataExt::ino(&fs::metadata(app).unwrap())
}
#[cfg(windows)]
fn mark(app: &Path) -> bool {
    app.join(MARK).exists()
}
/// The setup program removes everything in this folder, and the copy of the updater has it.
#[cfg(windows)]
const MARK: &str = r"resources\update-test";
fn release(offer: &Path, package: &Path, signer: &Signer) {
    fs::create_dir_all(offer).unwrap();
    let file = offer.join(package.file_name().unwrap());
    fs::copy(package, &file).unwrap();
    let manifest = serde_json::to_vec(&Manifest {
        format: 1,
        version: CLIENT_VERSION.into(),
        build: CLIENT_BUILD,
        commit: "3".repeat(40),
        notes: vec![],
        notes_en: vec![],
        asks_below: 0,
        database: "4".repeat(64),
        contract: Default::default(),
        server: None,
        packages: vec![Package::describe(Target::of_this_app().unwrap(), &file).unwrap()],
    })
    .unwrap();
    fs::write(offer.join(MANIFEST_FILE), &manifest).unwrap();
    fs::write(offer.join(SIGNATURE_FILE), signer.sign(&manifest)).unwrap();
}

#[test]
#[ignore = "replaces the installed app of this computer"]
fn the_installed_app_is_replaced_and_comes_back() {
    assert!(env::var_os("CI").is_some(), "only for a test computer");
    let app = PathBuf::from(env::var_os("MUSELENS_UPDATE_APP").unwrap());
    let package = PathBuf::from(env::var_os("MUSELENS_UPDATE_PACKAGE").unwrap());
    let data = data();
    let folder = Folder(data.with_file_name(format!(
        "{}-updates",
        data.file_name().unwrap().to_str().unwrap()
    )));
    let signer = Signer::new();
    let keys = TrustedKeys::from_hex(&[&signer.public_hex()]).unwrap();
    let machine = Installed::new(&app, &folder.0).unwrap();
    let mut plan = Install {
        folder: folder.clone(),
        data: data.clone(),
        hidden: true,
        patience: Patience {
            start: Duration::from_secs(90),
            // Nobody will answer, so a longer wait would prove nothing more.
            server: Duration::from_secs(15),
            look: MOMENT,
        },
    };
    let update = |plan: &Install, expected: Option<Problem>| {
        release(&folder.offer(), &package, &signer);
        let target = Target::of_this_app();
        let last = install(plan, &machine, &keys, target, CLIENT_BUILD - 1, false);
        let last = last.unwrap().unwrap();
        println!("{last:?}");
        if last.problem != expected {
            what_the_app_said(&data);
        }
        assert_eq!((last.problem, last.build), (expected, CLIENT_BUILD));
    };
    fs::create_dir_all(&folder.0).unwrap();
    let copy = data.with_file_name(format!(
        "{}-before-{}",
        data.file_name().unwrap().to_str().unwrap(),
        env!("CARGO_PKG_VERSION")
    ));
    assert!(!copy.exists(), "this version was here before");
    fs::create_dir_all(&data).unwrap();
    let ours = data.join("update-test");
    fs::write(&ours, "before").unwrap();

    #[cfg(windows)]
    fs::write(app.join(MARK), "").unwrap();
    let before = mark(&app);
    update(&plan, Some(Problem::NoServer));
    assert_eq!(mark(&app), before, "the version before is not back");
    assert!(
        !copy.exists() && ours.exists(),
        "the data of before are not back"
    );
    end_the_app();

    // The time for the network of a slow computer does not matter now.
    plan.patience.server = Duration::from_secs(300);
    // Left from the first time. The wait below would take it for the second one, answer before the
    // update begins, and the updater removes such an early answer.
    let _ = fs::remove_file(folder.running());
    // Nobody waits for it, as an app that does not start never says that it runs.
    {
        let folder = folder.clone();
        thread::spawn(move || {
            while !folder.running().exists() {
                thread::sleep(MOMENT);
            }
            thread::sleep(Duration::from_secs(10));
            fs::write(folder.works(), CLIENT_BUILD.to_string()).unwrap();
        });
    }
    update(&plan, None);
    assert_ne!(mark(&app), before, "the new version is not in place");
    assert!(copy.join("update-test").exists());
    end_the_app();
    fs::remove_file(ours).unwrap();
    let beside = app.parent().unwrap();
    let left = fs::read_dir(beside)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name());
    let left: Vec<_> = left
        .filter(|name| name.to_string_lossy().contains("update"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
