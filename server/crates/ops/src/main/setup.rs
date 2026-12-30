//! `muselens-ops setup`: everything between an empty computer and a server that looks after
//! itself, in one command. Each step first looks whether it is done, so the same command goes on
//! after it was cut off. What it says to the person at the terminal is all in this file.
use super::{setting_up::put_in, *};
use muselens_core::PRODUCT_REPOSITORY;
use muselens_language::say;
use muselens_ops::update::settings_of;
use muselens_terminal::person::Person;

/// What the owner still has to do, by the names that the answer in JSON gives.
const UNITS: &str = "units";
const RECOVERY_KEY: &str = "recovery-key";
const BACKUP: &str = "backup";

fn unheard(_: std::io::Error) -> Failure {
    failure(Error::unavailable("The terminal went away."))
}
fn step(text: &str) {
    eprintln!("== {text}");
}

pub(super) async fn setup(
    wishes: beginning::command::Prepare,
    package: &Path,
    yes: Consent,
    out: &Out,
) -> Done {
    let mut person = if out.json() { None } else { Person::here() };
    let home = wishes.home().map_err(failure)?;
    if home.join("updates/memory.json").exists() {
        step(say!(
            "The server is already installed. Only the steps that are left are done"
        ));
    } else {
        if !package.is_file() {
            return Err(failure(Error::invalid("There is no such server package.")));
        }
        let beginning = wishes.read(secret_from).map_err(failure)?;
        let plan = beginning.look().await.map_err(failure)?;
        let (facts, _) = encoded(&plan).map_err(failure)?;
        let what = say!(
            "{before} Then server {version} is installed and started, and updates and the daily backup are registered with systemd, so that they run by themselves. For that, the sudo password of this computer may be asked.",
            before = setting_up::to_prepare(&plan),
            version = muselens_core::SERVER_VERSION
        );
        consent(yes, person.as_mut(), what, facts)?;
        step(say!("Making the settings, the passwords and the database"));
        beginning.run().await.map_err(failure)?;
        step(say!(
            "Installing the server and starting it. This can take some minutes"
        ));
        put_in(&home, package, |_, _| Ok(())).await?;
    }
    let settings = settings_of(&home).map_err(failure)?;
    let mut left = Vec::new();
    let units = beginning::units::of(&home).await.map_err(failure)?;
    if !units.are_known().await {
        step(say!(
            "Registering the updates and the daily backup with systemd"
        ));
        if !units.register(person.is_some()).await {
            left.push(UNITS);
        }
    }
    if !backup::key_command::is_locking(&settings) {
        let kept = match person.as_mut() {
            Some(person) => keep_key(&settings, person)?,
            None => false,
        };
        if kept {
            step(say!(
                "Making the first backup and restoring it into a temporary database"
            ));
            if let Err(error) = first_backup(&settings).await {
                eprintln!("{} ({})", error.message, error.code);
                left.push(BACKUP);
            }
        } else {
            left.push(RECOVERY_KEY);
        }
    }
    let of = |key: &str| settings.values.get(key).cloned().unwrap_or_default();
    let password = of("MUSELENS_ADMIN_PASSWORD_FILE");
    let owner = of("MUSELENS_ADMIN_USERNAME");
    let facts = json!({
        "result": "server-set-up",
        "address": settings.base_url,
        "administrator": owner,
        "password_file": password,
        "left": left,
    });
    out.tell(&facts, || {
        let mut text = say!("\nThe server is running.\n  Address: {address}\n  Administrator: {owner}\n  Password: cat {password}\n", address = settings.base_url, owner, password);
        for what in &left {
            text += &to_do(what, &home);
        }
        text + &say!("\nNext: get the app for Mac or PC from the newest release of {repository} on GitHub, install it, and give it the address above.", repository = PRODUCT_REPOSITORY)
    });
    Ok(())
}

/// Asked at the terminal. Without one it takes `--yes`, as everywhere else.
fn consent(
    yes: Consent,
    person: Option<&mut Person>,
    what: String,
    facts: serde_json::Value,
) -> Done {
    let Some(person) = person.filter(|_| !yes.yes) else {
        return agreed(yes, what, facts);
    };
    person.tell(&what).map_err(unheard)?;
    let answer = person.ask(say!("Continue? [y/N]")).map_err(unheard)?;
    if is_yes(&answer) {
        return Ok(());
    }
    Err(Failure::new(
        Exit::Owner,
        "confirmation_needed",
        say!("You did not say yes, so nothing was changed."),
    ))
}
fn is_yes(answer: &str) -> bool {
    let answer = answer.to_lowercase();
    ["y", "yes"].contains(&answer.as_str())
        || say!("yes, yeah").split(", ").any(|yes| yes == answer)
}

/// Shows the recovery key, takes it away again and asks for its end, which now has to come from
/// where it was kept. `--yes` does not answer this. False when the owner wants to do it later.
fn keep_key(
    settings: &DeploymentSettings,
    person: &mut Person,
) -> std::result::Result<bool, Failure> {
    leave_when_stopped();
    let mut keys = backup::Keys::of(settings).map_err(failure)?;
    keys.make().map_err(failure)?;
    let key = keys.shown().unwrap_or_default().to_owned();
    let secret = say!(
        "Recovery key of the backups\n\n{key}\n\nThe backups are locked with this key, because the passwords of the server are in them, too.\nKeep the whole line above in a password manager. Do not leave it only on this server.\nIf the server and this key are both lost, nobody can open the backups.",
        key
    );
    loop {
        person
            .ask_aside(
                &secret,
                say!("Press Enter once you have kept it. This screen goes away."),
            )
            .map_err(unheard)?;
        let end = person
            .ask(say!("Type the last six characters of the key that you kept. Enter shows it again, later does this another time:"))
            .map_err(unheard)?;
        match end.as_str() {
            "" => {}
            "later" => return Ok(false),
            end => match keys.saved(end) {
                Ok(()) => return Ok(true),
                Err(error) if error.kind == ErrorKind::Invalid => person
                    .tell(say!("That is not the key. Here it is again."))
                    .map_err(unheard)?,
                Err(error) => return Err(failure(error)),
            },
        }
    }
}
/// Ctrl+C would otherwise leave the key on the screen.
fn leave_when_stopped() {
    tokio::spawn(async {
        if tokio::signal::ctrl_c().await.is_ok() {
            if let Some(mut person) = Person::here() {
                let _ = person.leave();
            }
            std::process::exit(130);
        }
    });
}

async fn first_backup(settings: &DeploymentSettings) -> Result<()> {
    let wish = backups::Wish {
        verify: None,
        scheduled: true,
        before_change: false,
        before_update: false,
        rehearse: None,
    };
    // This command has one answer, which comes at its end.
    backups::make(settings, wish, &Out::to(Box::new(std::io::sink()))).await
}

/// The commands for what is left, to be copied.
fn to_do(what: &str, home: &Path) -> String {
    let ops = format!("{}/bin/muselens-ops", home.display());
    match what {
        UNITS => say!(
            "\nLeft to do: the updates and the daily backup could not be registered.\n  {ops} units --home {home} | sudo sh\n",
            home = home.display(),
            ops
        ),
        RECOVERY_KEY => say!(
            "\nLeft to do: the backups are not locked yet. Look at the key, keep it, then type its last six characters.\n  {ops} recovery-key --show\n  {ops} recovery-key --saved ABC123\n",
            ops
        ),
        _ => say!(
            "\nLeft to do: the first backup could not be made.\n  {ops} backup --scheduled\n",
            ops
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_can_be_copied_as_it_stands() {
        let mut read = 0;
        for what in [UNITS, RECOVERY_KEY, BACKUP] {
            let told = to_do(what, Path::new("/home/sample/muselens"));
            for line in told.lines().filter_map(|line| line.strip_prefix("  ")) {
                let words = line.split(" | ").next().unwrap().split(' ');
                assert!(Arguments::read(&words.map(Into::into).collect::<Vec<_>>()).is_ok());
                read += 1;
            }
        }
        assert_eq!(read, 4);
    }
    #[test]
    fn only_a_clear_yes_is_one() {
        assert!(["y", "Y", "yes", "예", "네"].into_iter().all(is_yes));
        assert!(!["", "n", "no", "yy", "아니요"].into_iter().any(is_yes));
    }
}
