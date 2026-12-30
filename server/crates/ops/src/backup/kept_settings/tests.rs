use super::*;

struct Home {
    _temporary: tempfile::TempDir,
    root: PathBuf,
    settings: PathBuf,
    keys: Keys,
    key: String,
}
fn home() -> Home {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let settings = root.join("home/settings");
    Directory::open(&settings, true, true).unwrap();
    let mut keys = Keys::in_folder(&settings).unwrap();
    keys.make().unwrap();
    let key = keys.shown().unwrap().to_owned();
    keys.saved(&key[key.len() - 6..]).unwrap();
    let home = Home {
        _temporary: temporary,
        root,
        settings,
        keys,
        key,
    };
    home.write("home/settings/operator.env", "NAME=value\n");
    let chosen = home.root.join("chosen");
    home.write(
        "home/settings/server.env",
        &format!(
            "OTHER=x\nMUSELENS_DATABASE_SETTINGS_DIR='{}'\n",
            chosen.display()
        ),
    );
    home.write("home/settings/database-settings/own", "inside");
    home.write("chosen/admin_password", "chosen on the screen");
    home.write("elsewhere/ca.crt", "certificate");
    home
}
impl Home {
    fn write(&self, name: &str, text: &str) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    fn sealed(&self) -> Result<String> {
        let named = [self.root.join("elsewhere/ca.crt")];
        sealed(&self.settings, named.into_iter(), &self.keys)
    }
    /// Beside a dump that is not there: only the manifest is read.
    fn backup(&self, settings: Option<String>) -> PathBuf {
        let mut manifest = super::super::tests::manifest();
        manifest.settings = settings;
        let text = manifest_payload(&manifest).unwrap();
        fs::write(self.root.join("x.dump.manifest.json"), text).unwrap();
        self.root.join("x.dump")
    }
    /// Everything but the key.
    fn files(&self) -> BTreeMap<PathBuf, (u32, Vec<u8>)> {
        let mut found = BTreeMap::new();
        for name in ["home", "chosen", "elsewhere"] {
            if self.root.join(name).exists() {
                take(&self.root.join(name), &mut found).unwrap();
            }
        }
        found
    }
    fn lose(&self) {
        for name in ["home", "chosen", "elsewhere"] {
            fs::remove_dir_all(self.root.join(name)).unwrap();
        }
    }
}

#[test]
fn a_backup_and_the_kept_key_bring_the_settings_of_a_lost_computer_back() {
    let home = home();
    let backup = home.backup(Some(home.sealed().unwrap()));
    let before = home.files();
    assert_eq!(before.len(), 5);
    home.lose();
    let returning = Returning::read(&backup, &home.key.to_lowercase()).unwrap();
    assert_eq!(returning.plan().unwrap().files.len(), 5);
    assert!(home.files().is_empty(), "looking changes nothing");
    returning.put_back().unwrap();
    assert_eq!(home.files(), before);
    let keys = Keys::in_folder(&home.settings).unwrap();
    assert_eq!(
        keys.locked_to(),
        home.keys.locked_to(),
        "backups go on locked"
    );
    // A run that was cut goes on, and the whole one does nothing more.
    fs::remove_file(home.root.join("elsewhere/ca.crt")).unwrap();
    home.write("home/settings/operator.env.partial", "NA");
    let again = Returning::read(&backup, &home.key)
        .unwrap()
        .put_back()
        .unwrap();
    assert_eq!((again.files.len(), again.there), (1, 4));
}
#[test]
fn other_settings_are_never_replaced() {
    let home = home();
    let backup = home.backup(Some(home.sealed().unwrap()));
    home.write("home/settings/operator.env", "NAME=newer\n");
    fs::remove_file(home.root.join("elsewhere/ca.crt")).unwrap();
    let before = home.files();
    let returning = Returning::read(&backup, &home.key).unwrap();
    assert!(
        returning
            .plan()
            .unwrap_err()
            .message
            .contains("operator.env")
    );
    assert!(returning.put_back().is_err());
    assert_eq!(home.files(), before);
}
#[test]
fn neither_the_backup_nor_another_key_tells_the_settings() {
    let home = home();
    let sealed = home.sealed().unwrap();
    let text = home
        .keys
        .unlock(&STANDARD.decode(&sealed).unwrap())
        .unwrap();
    let text = String::from_utf8(text).unwrap();
    assert!(text.contains("operator.env") && !text.contains("recovery-keys"));
    assert!(!text.contains(&STANDARD.encode(&home.key)));
    let backup = home.backup(Some(sealed));
    let manifest = fs::read_to_string(home.root.join("x.dump.manifest.json")).unwrap();
    assert!(!manifest.contains("operator.env"));
    assert!(Returning::read(&backup, "not a key").is_err());
    let other = self::home();
    assert!(Returning::read(&backup, &other.key).is_err());
    let backup = home.backup(None);
    assert!(Returning::read(&backup, &home.key).is_err());
}
#[test]
fn settings_that_are_not_whole_are_not_kept() {
    let home = home();
    home.write("elsewhere/ca.crt", &"x".repeat(LIMIT));
    assert!(home.sealed().is_err());
    fs::remove_file(home.root.join("elsewhere/ca.crt")).unwrap();
    assert!(home.sealed().is_err());
}
