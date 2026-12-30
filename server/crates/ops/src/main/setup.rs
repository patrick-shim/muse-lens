//! `muselens-ops setup`: everything between an empty computer and a server that looks after
//! itself, in one command. Each step first looks whether it is done, so the same command goes on
//! after it was cut off. What it says to the person at the terminal is all in this file.
use super::{setting_up::put_in, *};
use muselens_core::PRODUCT_REPOSITORY;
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
        step("서버는 이미 설치되어 있습니다. 남은 단계만 합니다");
    } else {
        if !package.is_file() {
            return Err(failure(Error::invalid("There is no such server package.")));
        }
        let beginning = wishes.read(secret_from).map_err(failure)?;
        let plan = beginning.look().await.map_err(failure)?;
        let (facts, _) = encoded(&plan).map_err(failure)?;
        let what = format!(
            "{} 그다음 서버 {}을 설치하고 켜고, 업데이트와 매일의 백업이 저절로 돌게 systemd에 등록합니다. 등록할 때 이 컴퓨터의 sudo 비밀번호를 물을 수 있습니다.",
            setting_up::to_prepare(&plan),
            muselens_core::SERVER_VERSION,
        );
        consent(yes, person.as_mut(), what, facts)?;
        step("설정, 비밀번호와 DB를 만듭니다");
        beginning.run().await.map_err(failure)?;
        step("서버를 설치하고 켭니다. 몇 분 걸릴 수 있습니다");
        put_in(&home, package, |_, _| Ok(())).await?;
    }
    let settings = settings_of(&home).map_err(failure)?;
    let mut left = Vec::new();
    let units = beginning::units::of(&home).await.map_err(failure)?;
    if !units.are_known().await {
        step("업데이트와 매일의 백업을 systemd에 등록합니다");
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
            step("첫 백업을 만들고, 임시 DB에 되살려 봅니다");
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
        let mut text = format!(
            "\n서버가 돌고 있습니다.\n  주소: {}\n  관리자: {owner}\n  비밀번호: cat {password}\n",
            settings.base_url
        );
        for what in &left {
            text += &to_do(what, &home);
        }
        text + &format!(
            "\n다음: GitHub의 {PRODUCT_REPOSITORY}에 있는 가장 새 릴리스에서 Mac이나 PC의 앱을 받아 설치하고, 위의 주소를 넣으세요."
        )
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
    let answer = person.ask("이대로 할까요? [y/N]").map_err(unheard)?;
    if is_yes(&answer) {
        return Ok(());
    }
    Err(Failure::new(
        Exit::Owner,
        "confirmation_needed",
        "아무것도 바꾸지 않았습니다.",
    ))
}
fn is_yes(answer: &str) -> bool {
    ["y", "yes", "예", "네"].contains(&answer.to_lowercase().as_str())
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
    let secret = format!(
        "백업의 복구 열쇠\n\n{key}\n\n백업에는 서버의 비밀번호도 들어가므로 이 열쇠로 잠급니다.\n위의 한 줄 전체를 비밀번호 관리 앱에 저장하세요. 이 서버에만 두지 마세요.\n서버와 이 열쇠를 둘 다 잃으면 아무도 백업을 열 수 없습니다."
    );
    loop {
        person
            .ask_aside(
                &secret,
                "저장했으면 Enter를 누르세요. 이 화면은 사라집니다.",
            )
            .map_err(unheard)?;
        let end = person
            .ask("저장한 열쇠의 마지막 여섯 글자를 적으세요. 다시 보려면 Enter, 나중에 하려면 later:")
            .map_err(unheard)?;
        match end.as_str() {
            "" => {}
            "later" => return Ok(false),
            end => match keys.saved(end) {
                Ok(()) => return Ok(true),
                Err(error) if error.kind == ErrorKind::Invalid => person
                    .tell("저장한 열쇠와 다릅니다. 열쇠를 다시 보여 드립니다.")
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
        rehearse: None,
    };
    // This command has one answer, which comes at its end.
    backups::make(settings, wish, &Out::to(Box::new(std::io::sink()))).await
}

/// The commands for what is left, to be copied.
fn to_do(what: &str, home: &Path) -> String {
    let ops = format!("{}/bin/muselens-ops", home.display());
    match what {
        UNITS => format!(
            "\n남은 일: 업데이트와 매일의 백업을 등록하지 못했습니다.\n  {ops} units --home {} | sudo sh\n",
            home.display()
        ),
        RECOVERY_KEY => format!(
            "\n남은 일: 백업이 아직 잠기지 않습니다. 열쇠를 보고 저장한 뒤, 그 마지막 여섯 글자를 적으세요.\n  {ops} recovery-key --show\n  {ops} recovery-key --saved ABC123\n"
        ),
        _ => format!("\n남은 일: 첫 백업을 만들지 못했습니다.\n  {ops} backup --scheduled\n"),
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
