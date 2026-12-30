//! Bringing a lost database or the lost settings back: what is asked before, and what is told.
use super::*;
use muselens_language::say;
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
        let computers = if self.keep_computers {
            say!("All computers in the backup stay connected.")
        } else {
            say!(
                "The connection of every computer has to be accepted again (--keep-computers leaves them connected)."
            )
        };
        agreed(
            yes,
            say!(
                "This restores the backup of {time} into the empty database {database} on {server}. Accounts to make: {accounts}. {computers} What was saved after the backup is not in it, so the database has to be matched with the NAS again.",
                server = plan.server,
                database = plan.database,
                time = plan.made_at.format("%Y-%m-%d %H:%M UTC"),
                accounts = plan.accounts_to_make.len(),
                computers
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

/// The settings of a lost computer, from a locked backup.
pub(super) fn settings(dump: &Path, key_file: &Path, yes: Consent, out: &Out) -> Done {
    use backup::kept_settings::Returning;
    let key = secret_from(key_file).map_err(failure)?;
    let returning = Returning::read(dump, &key).map_err(failure)?;
    let sign_in = say!(
        "A password of the administrator that was set on the screen is not in the backup. Sign in with the one from the installation, then set it again."
    );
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
        say!(
            " These files are written outside that folder, so do not continue if you do not know one of the places: {files}.",
            files = paths.join(", ")
        )
    };
    agreed(
        yes,
        say!(
            "This puts the settings files of the backup of {time} into {folder} and the places where they were. Files: {files}.{outside} Already there and the same, so left as they are: {there}. {sign_in}",
            time = plan.made_at.format("%Y-%m-%d %H:%M UTC"),
            files = plan.files.len(),
            folder = plan.folder.display(),
            there = plan.there,
            outside,
            sign_in
        ),
        facts,
    )?;
    let done = returning.put_back().map_err(failure)?;
    let (mut facts, line) = encoded(&done).map_err(failure)?;
    facts["result"] = "settings-restored".into();
    facts["message"] = sign_in.into();
    out.tell(&facts, || format!("settings-restored {line}\n{sign_in}"));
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
