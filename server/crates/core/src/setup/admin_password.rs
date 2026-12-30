//! The password of the administrator. The installation brings one in a file that the server can
//! only read. One that the owner chooses later is kept in another file and holds instead, until
//! somebody puts a new one into the file of the installation: that is the way back in for an
//! owner who forgot it. The server and the command line read both the same way.
use crate::base::security;
use serde::{Deserialize, Serialize};

const AT_LEAST: usize = 14;
/// Bytes, as far as the form for signing in takes it.
const AT_MOST: usize = 4096;

#[derive(Serialize, Deserialize)]
struct Chosen {
    /// The password of the installation at that time, so that nobody reads it here.
    instead_of: String,
    salt: String,
    password: String,
}

fn mark(salt: &str, installed: &str) -> String {
    hex::encode(security::hash_token(&format!("{salt}\0{installed}")))
}

pub fn may_be_new(password: &str) -> bool {
    password.chars().count() >= AT_LEAST
        && password.len() <= AT_MOST
        && password.trim() == password
        && !password.chars().any(char::is_control)
}
/// What the file with the chosen password holds, in one line.
pub fn chosen(installed: &str, password: &str) -> String {
    let salt = security::random_token(16);
    serde_json::json!(Chosen {
        instead_of: mark(&salt, installed),
        salt,
        password: password.to_owned(),
    })
    .to_string()
}
/// The one that holds. `kept` is what the file with the chosen password holds.
pub fn holding(installed: &str, kept: Option<&str>) -> String {
    kept.and_then(|kept| serde_json::from_str::<Chosen>(kept).ok())
        .filter(|kept| kept.instead_of == mark(&kept.salt, installed))
        .map_or_else(|| installed.to_owned(), |kept| kept.password)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_password_holds_until_the_installation_brings_another() {
        let kept = chosen("the first password", "비밀 \"번호\" 열네 글자 넘게");
        assert!(!kept.contains('\n') && !kept.contains("the first"));
        let holds = |installed| holding(installed, Some(&kept));
        assert_eq!(holds("the first password"), "비밀 \"번호\" 열네 글자 넘게");
        assert_eq!(holds("one after forgetting"), "one after forgetting");
        assert_eq!(holding("installed", None), "installed");
        assert_eq!(holding("installed", Some("half a li")), "installed");
    }

    #[test]
    fn a_new_password_is_long_and_can_be_typed() {
        for good in ["a".repeat(14), "a".repeat(4096), "가".repeat(14)] {
            assert!(may_be_new(&good));
        }
        for bad in [
            "a".repeat(13),
            "a".repeat(4097),
            " with a space before".into(),
            "with a\ttab inside".into(),
        ] {
            assert!(!may_be_new(&bad));
        }
    }
}
