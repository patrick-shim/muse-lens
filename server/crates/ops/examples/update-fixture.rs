//! For `tests/server-update.sh` only: a publisher with a throwaway key, a stand-in for
//! GitHub, and an update pass that trusts that key instead of the real one.
use muselens_core::PRODUCT_REPOSITORY;
use muselens_ops::{
    base::config::{DeploymentSettings, ReleasesFrom},
    update,
};
use muselens_release::{
    MANIFEST_FILE, Manifest, Package, SIGNATURE_FILE, ServerPart, Signer, Target, TrustedKeys,
};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const TOKEN: &str = "fixture-token";

fn signer() -> Signer {
    Signer::from_hex(&"07".repeat(32)).unwrap()
}

/// The app has `app`, and the server the version and the build that are told.
fn publish(shop: &Path, app: &str, version: &str, build: &str, database: &str) {
    let manifest = serde_json::to_vec(&Manifest {
        format: 1,
        version: format!("0.01.{}", &app[1..]),
        build: app.parse().unwrap(),
        commit: "3".repeat(40),
        notes: vec!["시험".to_owned()],
        notes_en: Vec::new(),
        asks_below: 0,
        database: database.to_owned(),
        contract: Default::default(),
        server: Some(ServerPart {
            version: version.to_owned(),
            build: build.parse().unwrap(),
            notes: Vec::new(),
            notes_en: Vec::new(),
            contract: Default::default(),
        }),
        packages: vec![
            Package::describe(Target::Server, &shop.join("server.tar")).unwrap(),
            Package::describe(Target::MacArm64, &shop.join("MuseLens.dmg")).unwrap(),
        ],
    })
    .unwrap();
    fs::write(shop.join(MANIFEST_FILE), &manifest).unwrap();
    fs::write(shop.join(SIGNATURE_FILE), signer().sign(&manifest)).unwrap();
}

/// The part of GitHub that the updater uses, as documented: the latest release, its files
/// behind a redirect that must not see the key, and ranges.
fn serve(shop: &Path, address: &str) {
    let listener = TcpListener::bind(address).unwrap();
    println!("listening");
    for stream in listener.incoming().flatten() {
        let _ = answer(shop, stream);
    }
}

fn answer(shop: &Path, mut stream: TcpStream) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
    let (mut allowed, mut from) = (false, 0);
    for line in lines {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        allowed |= line == format!("authorization: bearer {TOKEN}");
        if let Some(range) = line.strip_prefix("range: bytes=") {
            from = range.trim_end_matches('-').parse().unwrap_or(0);
        }
    }
    let public = shop.join("public").exists();
    // GitHub never gives a number twice.
    let number = fs::metadata(shop.join(SIGNATURE_FILE))
        .and_then(|file| file.modified())
        .map_or(0, |at| {
            at.duration_since(UNIX_EPOCH).unwrap().as_millis() * 10
        });
    let names = [MANIFEST_FILE, SIGNATURE_FILE, "server.tar", "MuseLens.dmg"];
    let mut status = "200 OK";
    let mut location = String::new();
    let mut body = Vec::new();
    if let Some(file) = path.strip_prefix("/storage/") {
        assert!(!allowed, "The key went to another place");
        body = fs::read(shop.join(file))?.split_off(from);
        if from > 0 {
            status = "206 Partial Content";
        }
        println!("{file} from {from}");
    } else if allowed == public {
        status = "401 Unauthorized";
    } else if path == format!("/repos/{PRODUCT_REPOSITORY}/releases/latest")
        && shop.join(MANIFEST_FILE).exists()
    {
        let assets: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(id, name)| serde_json::json!({"id":number as u64 + id as u64,"name":name}))
            .collect();
        body = serde_json::to_vec(
            &serde_json::json!({"draft":false,"prerelease":false,"assets":assets}),
        )?;
    } else if let Some(id) =
        path.strip_prefix(&format!("/repos/{PRODUCT_REPOSITORY}/releases/assets/"))
    {
        status = "302 Found";
        // Another name for the same machine counts as another host.
        location = format!(
            "Location: http://localhost:{}/storage/{}\r\n",
            stream.local_addr()?.port(),
            names[(id.parse::<u128>().unwrap() - number) as usize]
        );
    } else if path != format!("/repos/{PRODUCT_REPOSITORY}") {
        status = "404 Not Found";
    }
    write!(
        stream,
        "HTTP/1.1 {status}\r\n{location}Content-Length: {}\r\nConnection: close\r\n",
        body.len()
    )?;
    if status.starts_with("206") {
        let end = from + body.len();
        write!(stream, "Content-Range: bytes {from}-{}/{end}\r\n", end - 1)?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&body)
}

async fn pass(home: PathBuf, settings: &Path, address: String, token_file: PathBuf) {
    let settings = DeploymentSettings::load(&home, settings).unwrap();
    let place = match &*address {
        "settings" => settings.releases.clone(),
        _ => ReleasesFrom::GitHub(format!("{address}/repos/{PRODUCT_REPOSITORY}")),
    };
    let releases = update::from_place(&place, token_file, home.join("updates/work"));
    let host = update::DockerHost {
        home: home.clone(),
        settings: &settings,
    };
    let updater = update::Updater {
        home,
        keys: TrustedKeys::from_hex(&[&signer().public_hex()]).unwrap(),
        releases: &*releases,
        host: &host,
        patience: update::Patience {
            work: std::time::Duration::ZERO,
            ask_every: std::time::Duration::from_millis(100),
            settle: std::time::Duration::from_secs(30),
        },
    };
    if let Err(error) = updater.pass().await {
        eprintln!("{}: {}", error.code, error.message);
        std::process::exit(1);
    }
}

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["publish", shop, version, build, database] => {
            publish(Path::new(shop), build, version, build, database);
        }
        ["publish-app", shop, app, version, build, database] => {
            publish(Path::new(shop), app, version, build, database);
        }
        ["serve", shop, address] => serve(Path::new(shop), address),
        ["pass", home, settings, address, token] => {
            pass(
                home.into(),
                Path::new(settings),
                address.into(),
                token.into(),
            )
            .await;
        }
        _ => panic!("publish, serve or pass"),
    }
}
