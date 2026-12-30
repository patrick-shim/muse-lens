//! Bringing a lost database or the lost settings back: what is asked before, and what is told.
use super::*;
use muselens_postgres::base::provisioning::Administrator;

pub(super) struct Wanted<'a> {
    pub(super) settings: &'a DeploymentSettings,
    pub(super) backup: &'a Path,
    pub(super) keep_computers: bool,
}
impl Wanted<'_> {
    /// Into a PostgreSQL that somebody else runs.
    pub(super) async fn restore_as(
        &self,
        administrator: &str,
        password_file: &Path,
        yes: Consent,
        out: &Out,
    ) -> Done {
        let password = secret_from(password_file).map_err(failure)?;
        let policy = &self.settings.postgres_policy;
        let administrator = Administrator::new(policy, administrator, &password);
        self.restore(&administrator, yes, out).await
    }
    /// Into the PostgreSQL that `prepare` made, whose superuser has a password only meanwhile.
    pub(super) async fn restore_own(&self, yes: Consent, out: &Out) -> Done {
        use beginning::postgres;
        let settings = self.settings;
        let home = settings
            .postgres_container
            .as_ref()
            .and(settings.environment_file.parent())
            .and_then(Path::parent)
            .ok_or_else(|| failure(Error::invalid("This PostgreSQL needs --password-file.")))?;
        postgres::start(home, settings).await.map_err(failure)?;
        let done = match postgres::administrator(home, settings).await {
            Ok(administrator) => self.restore(&administrator, yes, out).await,
            Err(error) => Err(failure(error)),
        };
        let sealed = postgres::seal(home).await.map_err(failure);
        done.and(sealed)
    }
    async fn restore(&self, administrator: &Administrator, yes: Consent, out: &Out) -> Done {
        use backup::restoring;
        let plan = restoring::plan(self.settings, self.backup, administrator)
            .await
            .map_err(failure)?;
        let (facts, _) = encoded(&plan).map_err(failure)?;
        agreed(
            yes,
            format!(
                "{}의 빈 DB {}에 {}의 백업을 되돌립니다. 만들 계정은 {}개입니다. {} 그 뒤에 저장한 기록은 백업에 없으므로 NAS와 다시 맞추어야 합니다.",
                plan.server,
                plan.database,
                plan.made_at.format("%Y-%m-%d %H:%M UTC"),
                plan.accounts_to_make.len(),
                if self.keep_computers {
                    "백업에 있는 컴퓨터는 모두 연결된 채로 둡니다."
                } else {
                    "컴퓨터는 모두 연결을 다시 승인해야 합니다(--keep-computers로 그대로 둘 수 있습니다)."
                },
            ),
            facts,
        )?;
        let restored = restoring::restore(
            self.settings,
            self.backup,
            administrator,
            self.keep_computers,
        )
        .await
        .map_err(failure)?;
        named(out, "database-restored", &restored).map_err(failure)
    }
}

const SIGN_IN: &str = "화면에서 정한 관리자 비밀번호는 백업에 없습니다. 설치할 때의 비밀번호로 로그인한 뒤 다시 정하세요.";
/// The settings of a lost computer, from a locked backup.
pub(super) fn settings(dump: &Path, key_file: &Path, yes: Consent, out: &Out) -> Done {
    use backup::kept_settings::Returning;
    let key = secret_from(key_file).map_err(failure)?;
    let returning = Returning::read(dump, &key).map_err(failure)?;
    let plan = returning.plan().map_err(failure)?;
    let (facts, _) = encoded(&plan).map_err(failure)?;
    let outside = if plan.outside.is_empty() {
        String::new()
    } else {
        let paths: Vec<_> = plan
            .outside
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        format!(
            " 그 폴더 밖에 쓸 파일은 다음과 같으니, 모르는 자리가 있으면 하지 마세요: {}.",
            paths.join(", ")
        )
    };
    agreed(
        yes,
        format!(
            "{}의 백업에 있던 설정 파일 {}개를 {}와 그 파일들이 있던 자리에 둡니다.{outside} 이미 있는 파일 {}개는 같으므로 그대로 둡니다. {SIGN_IN}",
            plan.made_at.format("%Y-%m-%d %H:%M UTC"),
            plan.files.len(),
            plan.folder.display(),
            plan.there,
        ),
        facts,
    )?;
    let done = returning.put_back().map_err(failure)?;
    let (mut facts, line) = encoded(&done).map_err(failure)?;
    facts["result"] = "settings-restored".into();
    facts["message"] = SIGN_IN.into();
    out.tell(&facts, || format!("settings-restored {line}\n{SIGN_IN}"));
    Ok(())
}

/// From a protected file, or as one line that is typed or piped in.
pub(super) fn secret_from(file: &Path) -> Result<String> {
    if file != Path::new("-") {
        return muselens_postgres::base::connection::read_protected_text(file, 1, 4096);
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|_| Error::invalid("The password could not be read."))?;
    let password = line.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        return Err(Error::invalid("The password is empty."));
    }
    Ok(password.to_owned())
}
