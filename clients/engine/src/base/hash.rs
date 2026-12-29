//! What a photo is known by, whatever its name.
use crate::base::error::Result;
use muselens_core::photos::media::ByteIdentity;
use sha2::{Digest, Sha256, Sha512};

pub fn hash_bytes(bytes: &[u8]) -> Result<ByteIdentity> {
    let identity = ByteIdentity {
        byte_size: bytes.len() as u64,
        sha256: hex::encode(Sha256::digest(bytes)),
        sha512: hex::encode(Sha512::digest(bytes)),
        blake3: blake3::hash(bytes).to_hex().to_string(),
    };
    identity.validate()?;
    Ok(identity)
}
