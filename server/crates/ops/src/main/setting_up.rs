//! The first server on a computer: what is asked before, and what is told.
use super::*;
use muselens_core::PRODUCT_REPOSITORY;
use muselens_language::say;

pub(super) async fn prepare(wishes: beginning::command::Prepare, yes: Consent, out: &Out) -> Done {
    let beginning = wishes.read(secret_from).map_err(failure)?;
    let plan = beginning.look().await.map_err(failure)?;
    let (facts, _) = encoded(&plan).map_err(failure)?;
    agreed(yes, to_prepare(&plan), facts)?;
    let prepared = beginning.run().await.map_err(failure)?;
    let (mut facts, _) = encoded(&prepared).map_err(failure)?;
    facts["result"] = "server-prepared".into();
    out.tell(&facts, || {
        format!(
            "server-prepared\naddress: {}\nadministrator: {}\npassword: in {}\nnext: {} install --home {} --package server.tar --yes",
            prepared.address,
            prepared.owner,
            prepared.password_file.display(),
            this_program(),
            prepared.home.display(),
        )
    });
    Ok(())
}
/// What a person agrees to before anything is made.
pub(super) fn to_prepare(plan: &beginning::Plan) -> String {
    let what = if plan.goes_on {
        say!(
            "This continues with the settings that are already in {home}. Other values written now are not used.",
            home = plan.home.display()
        )
    } else {
        let (home, photos) = (plan.home.display(), plan.photos.display());
        let made = if plan.own_database {
            say!(
                "This makes the settings and passwords of a new server in {home} and a new PostgreSQL on this computer, and marks {photos} as the photo folder of this server.",
                home,
                photos
            )
        } else {
            say!(
                "This makes the settings and passwords of a new server in {home} and a new database in the PostgreSQL you named, and marks {photos} as the photo folder of this server.",
                home,
                photos
            )
        };
        say!(
            "{made} Address: {address}. Administrator: {owner}. Time zone: {time_zone}.",
            made,
            address = plan.address,
            owner = plan.owner,
            time_zone = plan.time_zone
        )
    };
    if plan.photos_known && !plan.goes_on {
        say!(
            "{what} Another server used this photo folder. Do not continue if that server still runs: both would change the same photos.",
            what
        )
    } else {
        what
    }
}

/// Installs and starts the server of the package, once `agree` has heard what that does.
pub(super) async fn put_in(
    home: &Path,
    package: &Path,
    agree: impl FnOnce(String, serde_json::Value) -> Done,
) -> std::result::Result<DeploymentSettings, Failure> {
    use muselens_ops::update;
    let absent = |_| failure(Error::invalid("The folder or the package is not there."));
    let home = home.canonicalize().map_err(absent)?;
    let package = package.canonicalize().map_err(absent)?;
    let settings = update::settings_of(&home).map_err(failure)?;
    probes::validate_secret_material(&settings).map_err(failure)?;
    let host = update::DockerHost {
        home: home.clone(),
        settings: &settings,
    };
    let build = muselens_core::SERVER_BUILD;
    let installation = update::Installation {
        home: &home,
        package: &package,
        installed: update::Installed {
            version: muselens_core::SERVER_VERSION.into(),
            build,
        },
        database: probes::compact_digest(),
        host: &host,
    };
    let missing = installation.look().await.map_err(failure)?;
    agree(
        say!(
            "This installs server {version} (build {build}) in {home} and starts it. New folders to make: {folders}. No other server with the same database and NAS may be running. First make sure that the old computer is really off.",
            home = home.display(),
            version = muselens_core::SERVER_VERSION,
            folders = missing.len(),
            build
        ),
        json!({"home": home, "build": build, "folders_to_make": missing}),
    )?;
    installation.run().await.map_err(failure)?;
    Ok(settings)
}

pub(super) async fn install(home: &Path, package: &Path, yes: Consent, out: &Out) -> Done {
    let settings = put_in(home, package, |what, facts| agreed(yes, what, facts)).await?;
    let build = muselens_core::SERVER_BUILD;
    let home = home
        .canonicalize()
        .map_err(|_| failure(Error::unavailable("The folder of the server went away.")))?;
    let locks = backup::key_command::is_locking(&settings);
    out.tell(
        &json!({
            "result": "server-installed",
            "build": build,
            "address": settings.base_url,
            "backups_locked": locks,
        }),
        || {
            format!(
                "server-installed build {build}\naddress: {}\nnext, for updates and daily backups: {1}/bin/muselens-ops units --home {1} | sudo sh{2}\nnext, on a Mac or PC: get the app from the newest release of {PRODUCT_REPOSITORY} on GitHub and give it the address, then accept its six digits there in the browser.",
                settings.base_url,
                home.display(),
                to_lock(&home, locks),
            )
        },
    );
    Ok(())
}
/// As it was called, so that what is told next can be copied.
fn this_program() -> String {
    std::env::args()
        .next()
        .unwrap_or_else(|| "muselens-ops".into())
}

/// What is left to do after an installation, while nobody kept the recovery key.
fn to_lock(home: &Path, locks: bool) -> String {
    if locks {
        return String::new();
    }
    format!(
        "\nnext, to lock the backups: {}/bin/muselens-ops recovery-key --show",
        home.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installation_tells_how_to_lock_the_backups_until_they_are() {
        let home = Path::new("/home/sample/muselens");
        assert_eq!(to_lock(home, true), "");
        let told = to_lock(home, false);
        let line = told.split_once(": ").unwrap().1;
        assert!(Arguments::read(&line.split(' ').map(Into::into).collect::<Vec<_>>()).is_ok());
    }
    /// Every command of the guide for owners, as it stands there.
    #[test]
    fn the_guide_names_commands_that_there_are() {
        let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../guide");
        let mut read = 0;
        for page in ["server.md", "care.md"] {
            let text = std::fs::read_to_string(guide.join(page)).unwrap();
            for line in text.lines().map(str::trim) {
                // The script hands on what it is given, with a home and a package.
                let one = line
                    .split_once("install-server.sh | bash -s -- ")
                    .map(|(_, words)| format!("setup --home here --package server.tar {words}"));
                let line = one.as_ref().map_or_else(
                    || line.into(),
                    |words| format!("package/bin/muselens-ops {words}"),
                );
                let Some(words) = line
                    .strip_prefix("package/bin/muselens-ops ")
                    .or_else(|| line.strip_prefix("~/muselens/bin/muselens-ops "))
                else {
                    continue;
                };
                let words = words.split(" | ").next().unwrap().split(' ');
                let words = std::iter::once("muselens-ops").chain(words);
                assert!(
                    Arguments::read(&words.map(Into::into).collect::<Vec<_>>()).is_ok(),
                    "{page}: {line}"
                );
                read += 1;
            }
        }
        assert!(read > 13, "only {read} commands were found");
    }
}
