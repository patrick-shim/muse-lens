//! Verify the exact language-neutral contract snapshot without executing source files.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use muselens_core::{Error, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::base::filesystem::{Directory, read_trusted};

const COMPILED_MANIFEST: &[u8] = include_bytes!("../../../../contracts/manifest.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContractManifest {
    files: BTreeMap<String, String>,
    portable_package: String,
    portable_version: String,
    schema: String,
    version: u32,
}

fn inventory(
    root: &Path,
    directory: &Path,
    depth: usize,
    paths: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    if depth > 16 || paths.len() > 512 {
        return Err(Error::invalid(
            "The contract source inventory exceeds its bound.",
        ));
    }
    for entry in std::fs::read_dir(directory)
        .map_err(|_| Error::invalid("The contract source tree is unavailable."))?
    {
        let entry = entry.map_err(|_| Error::invalid("The contract source tree is unsafe."))?;
        let kind = entry
            .file_type()
            .map_err(|_| Error::invalid("A contract source entry cannot be inspected."))?;
        if kind.is_symlink() {
            return Err(Error::invalid(
                "Contract source cannot contain symbolic links.",
            ));
        }
        if kind.is_dir() {
            inventory(root, &entry.path(), depth + 1, paths)?;
        } else if kind.is_file() {
            let relative = entry
                .path()
                .strip_prefix(root)
                .map_err(|_| Error::internal("The contract inventory escaped its source root."))?
                .to_owned();
            paths.insert(relative);
        } else {
            return Err(Error::invalid(
                "The contract source contains an unsupported file entry.",
            ));
        }
    }
    Ok(())
}

pub fn verify(project_root: &Path) -> Result<usize> {
    let root = project_root.join("contracts");
    Directory::open(&root, false, false)?;
    let raw = read_trusted(&root.join("manifest.json"), 131_072)?;
    if Sha256::digest(&raw) != Sha256::digest(COMPILED_MANIFEST) {
        return Err(Error::conflict(
            "The delivered contract manifest does not match its compiled identity.",
        ));
    }
    let manifest: ContractManifest = serde_json::from_slice(&raw)
        .map_err(|_| Error::invalid("The contract manifest is malformed."))?;
    if manifest.schema != "muselens-contract-snapshot"
        || manifest.version != 1
        || manifest.portable_package != "instagram-contracts"
        || manifest.portable_version != "2.0.0"
    {
        return Err(Error::invalid(
            "The delivered contract snapshot identity is unsupported.",
        ));
    }
    let mut actual = BTreeSet::new();
    inventory(&root, &root, 0, &mut actual)?;
    let mut expected = BTreeSet::from([PathBuf::from("manifest.json")]);
    for (key, digest) in &manifest.files {
        let path = PathBuf::from(key);
        if path.is_absolute()
            || path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
            || path.extension().and_then(|value| value.to_str()) != Some("json")
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(Error::invalid(
                "The contract manifest contains an unsafe source entry.",
            ));
        }
        let payload = read_trusted(&root.join(&path), 2_097_152)?;
        if hex::encode(Sha256::digest(&payload)) != *digest {
            return Err(Error::conflict(
                "A delivered contract source does not match its digest.",
            ));
        }
        expected.insert(path);
    }
    if actual != expected {
        return Err(Error::conflict(
            "The delivered contract source inventory is not exact.",
        ));
    }
    Ok(manifest.files.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compiled_language_neutral_contracts_have_exact_inventory_and_digests() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        assert_eq!(verify(&root).unwrap(), 3);
    }
}
