//! Writes the licenses and notices of everything a build ships into one file. The build
//! runs it, so the list follows the dependencies and nobody keeps it by hand.
use clap::Parser;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Parser)]
struct Arguments {
    /// `<Cargo.toml>=<package>`: the Rust libraries of this program. Repeat for more.
    #[arg(long, value_name = "MANIFEST=PACKAGE", required = true)]
    cargo: Vec<String>,
    /// The platform the programs are built for.
    #[arg(long)]
    target: String,
    /// Features the programs are built with.
    #[arg(long, value_delimiter = ',')]
    features: Vec<String>,
    /// The folder of an npm package that is inside the app.
    #[arg(long, value_name = "FOLDER")]
    npm: Vec<PathBuf>,
    /// `<name>=<file>`: a license that comes as one file, such as those of native libraries.
    #[arg(long, value_name = "NAME=FILE")]
    file: Vec<String>,
    #[arg(long)]
    output: PathBuf,
}

type Failed = Box<dyn Error>;

/// Every text once, with the parts it belongs to.
#[derive(Default)]
struct Notices {
    parts: BTreeSet<String>,
    texts: BTreeMap<String, BTreeSet<String>>,
}

impl Notices {
    /// A part and the license files that lie in its folder.
    fn add(
        &mut self,
        name: &str,
        license: &str,
        folder: &Path,
        named: Option<&str>,
        by: &str,
    ) -> Result<(), Failed> {
        let part = format!("{name} ({license})");
        let mut files: BTreeSet<PathBuf> =
            named.map(|file| folder.join(file)).into_iter().collect();
        find(folder, &mut files)?;
        if files.is_empty() {
            let text = format!("The package holds no license file. {by}")
                .trim_end()
                .to_owned();
            self.texts.entry(text).or_default().insert(part.clone());
        }
        for file in files {
            self.text(&part, &file)?;
        }
        self.parts.insert(part);
        Ok(())
    }

    fn file(&mut self, part: &str, file: &Path) -> Result<(), Failed> {
        self.text(part, file)?;
        self.parts.insert(part.to_owned());
        Ok(())
    }

    fn text(&mut self, part: &str, file: &Path) -> Result<(), Failed> {
        let text = String::from_utf8_lossy(&fs::read(file)?).replace("\r\n", "\n");
        self.texts
            .entry(text.trim().to_owned())
            .or_default()
            .insert(part.to_owned());
        Ok(())
    }

    fn page(&self) -> String {
        let mut page = String::from(
            "Third-party software in MuseLens\n\nThe parts, with the license each one declares:\n\n",
        );
        for part in &self.parts {
            page.push_str(&format!("  {part}\n"));
        }
        for (text, parts) in &self.texts {
            page.push_str(&format!("\n{}\n", "=".repeat(78)));
            for part in parts {
                page.push_str(&format!("{part}\n"));
            }
            page.push_str(&format!("{}\n\n{text}\n", "-".repeat(78)));
        }
        page
    }
}

fn is_notice(file: &str) -> bool {
    let file = file.to_ascii_uppercase();
    if [".RS", ".JS", ".TS", ".C", ".H"]
        .iter()
        .any(|end| file.ends_with(end))
    {
        return false;
    }
    [
        "LICENSE",
        "LICENCE",
        "COPYING",
        "COPYRIGHT",
        "NOTICE",
        "UNLICENSE",
        "OFL",
    ]
    .iter()
    .any(|start| file.starts_with(start))
}

/// Also below the top folder: some packages carry code of others with its license.
fn find(folder: &Path, files: &mut BTreeSet<PathBuf>) -> Result<(), Failed> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let kind = entry.file_type()?;
        if kind.is_dir() && name != "target" && name != "node_modules" {
            find(&entry.path(), files)?;
        } else if kind.is_file() && is_notice(&name) {
            files.insert(entry.path());
        }
    }
    Ok(())
}

fn cargo(arguments: &[&str]) -> Result<String, Failed> {
    let program = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let done = Command::new(program).args(arguments).output()?;
    if !done.status.success() {
        return Err(String::from_utf8_lossy(&done.stderr).into_owned().into());
    }
    Ok(String::from_utf8(done.stdout)?)
}

/// The libraries that are linked into the programs of one workspace: no tools of the build
/// and no tests. Cargo takes the features of several packages only in one request.
fn rust(
    notices: &mut Notices,
    manifest: &str,
    packages: &[&str],
    target: &str,
    features: &[String],
) -> Result<(), Failed> {
    let features = features.join(",");
    let mut tree = vec![
        "tree",
        "--locked",
        "--manifest-path",
        manifest,
        "--target",
        target,
    ];
    tree.extend([
        "-e",
        "normal,no-proc-macro",
        "--prefix",
        "none",
        "--format",
        "{p}",
    ]);
    for package in packages {
        tree.extend(["-p", package]);
    }
    if !features.is_empty() {
        tree.extend(["--features", &features]);
    }
    let linked: BTreeSet<(String, String)> = cargo(&tree)?
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((
                words.next()?.to_owned(),
                words.next()?.strip_prefix('v')?.to_owned(),
            ))
        })
        .collect();
    let mut metadata = vec!["metadata", "--locked", "--format-version", "1"];
    metadata.extend(["--manifest-path", manifest, "--filter-platform", target]);
    if !features.is_empty() {
        metadata.extend(["--features", &features]);
    }
    let all: Value = serde_json::from_str(&cargo(&metadata)?)?;
    let mut missing = linked.clone();
    for found in all["packages"]
        .as_array()
        .ok_or("cargo names no packages")?
    {
        let text = |key: &str| found[key].as_str();
        let (Some(name), Some(version)) = (text("name"), text("version")) else {
            continue;
        };
        // Our own crates have no source.
        if missing.remove(&(name.to_owned(), version.to_owned())) && text("source").is_some() {
            let folder = Path::new(text("manifest_path").ok_or("a package without a folder")?)
                .parent()
                .ok_or("a package without a folder")?;
            let license = text("license").unwrap_or("see the text below");
            let authors: Vec<&str> = found["authors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let source = text("repository").unwrap_or_default();
            let mut by = format!("Source: {source}");
            if !authors.is_empty() {
                by = format!("Authors: {}. {by}", authors.join(", "));
            }
            let part = format!("{name} {version}");
            notices.add(&part, license, folder, text("license_file"), &by)?;
        }
    }
    if !missing.is_empty() {
        return Err(format!("linked but not described by cargo: {missing:?}").into());
    }
    Ok(())
}

fn npm(notices: &mut Notices, folder: &Path) -> Result<(), Failed> {
    let package: Value = serde_json::from_slice(&fs::read(folder.join("package.json"))?)?;
    let name = package["name"].as_str().ok_or("a package without a name")?;
    let version = package["version"].as_str().unwrap_or_default();
    let license = package["license"].as_str().unwrap_or("see the text below");
    let source = package["repository"]["url"].as_str().unwrap_or_default();
    let part = format!("{name} {version}");
    notices.add(&part, license, folder, None, &format!("Source: {source}"))
}

fn main() -> Result<(), Failed> {
    let arguments = Arguments::parse();
    let mut notices = Notices::default();
    let mut workspaces: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for program in &arguments.cargo {
        let (manifest, package) = program.split_once('=').ok_or("--cargo MANIFEST=PACKAGE")?;
        workspaces.entry(manifest).or_default().push(package);
    }
    for (manifest, packages) in workspaces {
        let (target, features) = (&arguments.target, &arguments.features);
        rust(&mut notices, manifest, &packages, target, features)?;
    }
    for folder in &arguments.npm {
        npm(&mut notices, folder)?;
    }
    for file in &arguments.file {
        let (name, path) = file.split_once('=').ok_or("--file NAME=FILE")?;
        notices.file(name, Path::new(path))?;
    }
    fs::write(&arguments.output, notices.page())?;
    println!(
        "{} parts, {} texts: {}",
        notices.parts.len(),
        notices.texts.len(),
        arguments.output.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_many_parts_share_stands_once() -> Result<(), Failed> {
        let folder = tempfile::tempdir()?;
        fs::write(folder.path().join("LICENSE-MIT"), "the words\r\n")?;
        fs::write(folder.path().join("readme.md"), "not a license")?;
        fs::write(folder.path().join("license.rs"), "not a license")?;
        fs::create_dir(folder.path().join("vendored"))?;
        fs::write(folder.path().join("vendored/LICENSE"), "other words")?;
        let mut notices = Notices::default();
        notices.add("one 1.0", "MIT", folder.path(), None, "")?;
        notices.add("two 2.0", "MIT", folder.path(), Some("LICENSE-MIT"), "")?;
        let bare = tempfile::tempdir()?;
        notices.add("three 3.0", "MIT", bare.path(), None, "Authors: someone")?;
        let page = notices.page();
        assert_eq!(page.matches("the words").count(), 1);
        assert!(page.contains("one 1.0 (MIT)\ntwo 2.0 (MIT)\n"));
        assert!(!page.contains("not a license"));
        assert!(page.contains("other words"));
        assert!(
            notices
                .page()
                .contains("holds no license file. Authors: someone")
        );
        Ok(())
    }
}
