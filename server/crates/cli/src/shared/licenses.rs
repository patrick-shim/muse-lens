//! The licenses of what comes with MuseLens. `muselens-notices` writes the file when the
//! program is built; it lies in the app or in the server image, near this program.
use crate::outcome::{Done, Exit, Failure, Out};
use muselens_language::say;
use serde_json::json;
use std::path::{Path, PathBuf};

const FILE: &str = "THIRD-PARTY-NOTICES.txt";

/// The places of the file, seen from the folder of this program.
fn places(program: &Path) -> [PathBuf; 3] {
    let folder = program.parent().unwrap_or(Path::new("."));
    [
        // macOS: Contents/Helpers beside Contents/Resources.
        folder.join("..").join("Resources").join(FILE),
        // Windows: resources/helpers.
        folder.join("..").join(FILE),
        // Server image: /usr/local/bin.
        folder
            .join("..")
            .join("share")
            .join("doc")
            .join("muselens")
            .join(FILE),
    ]
}

/// The file of this program. On the Mac a link in the Path of the owner may lead to it.
fn itself(program: PathBuf) -> PathBuf {
    if cfg!(windows) {
        return program;
    }
    program.canonicalize().unwrap_or(program)
}

pub(crate) fn run(out: &Out) -> Done {
    let program = std::env::current_exe()
        .map_err(|error| Failure::new(Exit::Refused, "no_notices", error.to_string()))?;
    let found = places(&itself(program)).into_iter().find_map(|file| {
        let text = std::fs::read_to_string(&file).ok()?;
        Some((file, text))
    });
    let Some((file, text)) = found else {
        return Err(Failure::new(
            Exit::Refused,
            "no_notices",
            say!(
                "There are no license files beside this program. Run it from the installed app or the server."
            ),
        ));
    };
    out.tell(&json!({"file": file, "text": text}), || text.clone());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_looked_for_where_the_app_and_the_image_put_it() {
        let found = places(Path::new("/x/Contents/Helpers/muselens"));
        assert_eq!(
            found[0],
            Path::new("/x/Contents/Helpers/../Resources").join(FILE)
        );
        assert_eq!(found[1], Path::new("/x/Contents/Helpers/..").join(FILE));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_program_leads_to_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().canonicalize().unwrap().join("muselens");
        std::fs::write(&program, "").unwrap();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&program, &link).unwrap();
        assert_eq!(itself(link), program);
    }
}
