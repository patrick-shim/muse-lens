//! How far one move is, as it is written down before each act.
use super::*;

/// The recorded step. It is always written before the change of the archive it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// No file was touched.
    Intent,
    /// `at` goes into the working folder.
    Take {
        at: FilePath,
        problem: Option<Problem>,
        /// The photo itself, once it was seen.
        photo: Option<u64>,
    },
    /// The file in the working folder gets the name `at`. `Drop` then removes the private
    /// name.
    Link(Target),
    Drop(Target),
    /// The held photo with this entry number goes for good.
    Erase(u64),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) at: FilePath,
    /// Where the file goes back to when `at` is taken.
    pub(super) home: FilePath,
    pub(super) problem: Option<Problem>,
    /// False for a file that turned out not to be the photo.
    pub(super) photo: bool,
    /// The held file. A late claim can put another one beside it.
    pub(super) inode: u64,
    /// `at` is in a new folder, see [`ArchiveFiles::set_aside`].
    pub(super) aside: bool,
}
impl Step {
    pub(super) fn write(&self) -> String {
        let path = |path: &FilePath| json!([path.folder, path.name]);
        let problem = |problem: &Option<Problem>| json!(problem.map(Problem::code));
        let target = |step: &str, t: &Target| {
            json!({"step": step, "at": path(&t.at), "home": path(&t.home),
                "problem": problem(&t.problem), "photo": t.photo, "inode": t.inode,
                "aside": t.aside})
        };
        match self {
            Self::Intent => return "intent".into(),
            Self::Take {
                at,
                problem: p,
                photo,
            } => {
                json!({"step": "take", "at": path(at), "problem": problem(p), "photo": photo})
            }
            Self::Link(t) => target("link", t),
            Self::Drop(t) => target("drop", t),
            Self::Erase(inode) => json!({"step": "erase", "inode": inode}),
        }
        .to_string()
    }
    pub(super) fn read(text: &str) -> Result<Self> {
        if text == "intent" {
            return Ok(Self::Intent);
        }
        let parse = || {
            let value: Value = serde_json::from_str(text).ok()?;
            let path = |key: &str| {
                Some(FilePath {
                    folder: value[key][0].as_str()?.to_owned(),
                    name: value[key][1].as_str()?.to_owned(),
                })
            };
            let problem = match &value["problem"] {
                Value::Null => None,
                code => Some(
                    Problem::ALL
                        .into_iter()
                        .find(|p| code.as_str() == Some(p.code()))?,
                ),
            };
            let target = || {
                Some(Target {
                    at: path("at")?,
                    home: path("home")?,
                    problem,
                    photo: value["photo"].as_bool()?,
                    inode: value["inode"].as_u64()?,
                    aside: value["aside"].as_bool()?,
                })
            };
            match value["step"].as_str()? {
                "take" => Some(Self::Take {
                    at: path("at")?,
                    problem,
                    photo: match &value["photo"] {
                        Value::Null => None,
                        inode => Some(inode.as_u64()?),
                    },
                }),
                "link" => Some(Self::Link(target()?)),
                "drop" => Some(Self::Drop(target()?)),
                "erase" => Some(Self::Erase(value["inode"].as_u64()?)),
                _ => None,
            }
        };
        parse().ok_or_else(|| Error::conflict("The recorded step of a move is invalid."))
    }
}
