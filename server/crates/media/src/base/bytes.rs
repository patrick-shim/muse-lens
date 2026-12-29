//! Original-byte hashing with explicit read bounds.
use std::io::Read;

use muselens_core::{
    Error, Result,
    photos::media::{ByteIdentity, MAX_IMAGE_BYTES},
};
use sha2::{Digest, Sha256, Sha512};

pub fn hash_bytes(payload: &[u8]) -> Result<ByteIdentity> {
    if payload.is_empty() || payload.len() as u64 > MAX_IMAGE_BYTES {
        return Err(Error::conflict(
            "Image bytes exceed the bounded identity contract.",
        ));
    }
    Ok(ByteIdentity {
        byte_size: payload.len() as u64,
        sha256: hex::encode(Sha256::digest(payload)),
        sha512: hex::encode(Sha512::digest(payload)),
        blake3: blake3::hash(payload).to_hex().to_string(),
    })
}

pub fn hash_reader(reader: &mut impl Read, expected_size: u64) -> Result<ByteIdentity> {
    if !(1..=MAX_IMAGE_BYTES).contains(&expected_size) {
        return Err(Error::conflict(
            "File identity exceeds the bounded image size.",
        ));
    }
    let mut sha256 = Sha256::new();
    let mut sha512 = Sha512::new();
    let mut blake3 = blake3::Hasher::new();
    let mut remaining = expected_size;
    let mut buffer = [0_u8; 64 * 1024];
    while remaining > 0 {
        let wanted = usize::try_from(remaining.min(buffer.len() as u64))
            .map_err(|_| Error::internal("Invalid image read bound."))?;
        let count = reader
            .read(&mut buffer[..wanted])
            .map_err(|_| Error::unavailable("Image file could not be read safely."))?;
        if count == 0 {
            return Err(Error::conflict(
                "Image file ended before its expected size.",
            ));
        }
        remaining -= count as u64;
        sha256.update(&buffer[..count]);
        sha512.update(&buffer[..count]);
        blake3.update(&buffer[..count]);
    }
    if reader
        .read(&mut buffer[..1])
        .map_err(|_| Error::unavailable("Image file could not be bounded safely."))?
        != 0
    {
        return Err(Error::conflict("Image file grew beyond its expected size."));
    }
    Ok(ByteIdentity {
        byte_size: expected_size,
        sha256: hex::encode(sha256.finalize()),
        sha512: hex::encode(sha512.finalize()),
        blake3: blake3.finalize().to_hex().to_string(),
    })
}
