//! Small copies of the photos to look at, on the disk of the server and never in the archive.
//! Each can be made again from its photo at any time, so nothing depends on one being there.
use crate::{pictures::picture, storage::room};
use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use muselens_core::{Error, Result};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};

/// The disk also takes the photos that wait for the archive. So much of it stays free.
pub const FREE: u64 = 5 * 1024 * 1024 * 1024;
/// A wide panorama is not made longer than this for its short side.
const LONGEST_SMALL: u32 = 1600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// For lists: 400 pixels on the shorter side.
    Small,
    /// To look at one photo: 1600 pixels on the longer side.
    Large,
}
impl Size {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "400" => Some(Self::Small),
            "1600" => Some(Self::Large),
            _ => None,
        }
    }
    fn folder(self) -> &'static str {
        match self {
            Self::Small => "400",
            Self::Large => "1600",
        }
    }
    /// Never larger than the photo.
    fn fit(self, width: u32, height: u32) -> (u32, u32) {
        let scale = match self {
            Self::Small => short(width, height, 400, LONGEST_SMALL),
            Self::Large => 1600.0 / f64::from(width.max(height).max(1)),
        };
        scaled(width, height, scale)
    }
}
/// The scale that makes the shorter side `side`, and the longer one no more than `longest`.
fn short(width: u32, height: u32, side: u32, longest: u32) -> f64 {
    let (short, long) = (width.min(height).max(1), width.max(height).max(1));
    (f64::from(side) / f64::from(short)).min(f64::from(longest) / f64::from(long))
}
fn scaled(width: u32, height: u32, scale: f64) -> (u32, u32) {
    let side = |side: u32| ((f64::from(side) * scale.min(1.0)).round() as u32).max(1);
    (side(width), side(height))
}

/// A JPEG of the photo in this size, upright and without anything but its pixels.
pub fn smaller(payload: &[u8], size: Size) -> Result<Vec<u8>> {
    drawn(payload, |width, height| size.fit(width, height))
}

/// Stands for a profile in a circle of up to 60 points, also on a screen with two or three pixels
/// to a point. So small that all of them together go to a computer in a moment.
pub fn face(payload: &[u8]) -> Result<Vec<u8>> {
    drawn(payload, |width, height| {
        scaled(width, height, short(width, height, 180, 540))
    })
}

fn drawn(payload: &[u8], fit: impl Fn(u32, u32) -> (u32, u32)) -> Result<Vec<u8>> {
    let picture = picture::upright(payload)?;
    let (width, height) = fit(picture.width(), picture.height());
    let picture = if (width, height) == (picture.width(), picture.height()) {
        picture
    } else {
        picture.resize_exact(width, height, FilterType::CatmullRom)
    };
    // What shows through a transparent photo is white, as on the page of a post.
    let picture = if picture.color().has_alpha() {
        let mut page = image::RgbaImage::from_pixel(width, height, image::Rgba([255; 4]));
        image::imageops::overlay(&mut page, &picture.to_rgba8(), 0, 0);
        DynamicImage::ImageRgba8(page).to_rgb8()
    } else {
        picture.to_rgb8()
    };
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 82)
        .encode_image(&picture)
        .map_err(|_| Error::internal("The small copy could not be made."))?;
    Ok(bytes)
}

/// Where the small copies lie, by the SHA-256 of their photos.
pub struct Thumbnails {
    folder: PathBuf,
    /// Of the large ones together. The oldest ones go first.
    limit: u64,
    /// Nothing is kept with less than this left on the disk.
    free: u64,
    /// What the large ones take now. Counted when the first one is written.
    taken: AtomicU64,
    tidying: Mutex<bool>,
}
impl Thumbnails {
    pub fn new(folder: PathBuf, limit: u64, free: u64) -> Self {
        Self {
            folder,
            limit,
            free,
            taken: AtomicU64::new(0),
            tidying: Mutex::new(false),
        }
    }
    fn place(&self, sha256: &str, size: Size) -> Option<PathBuf> {
        let hex = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        hex.then(|| {
            let folder = self.folder.join(size.folder()).join(&sha256[..2]);
            folder.join(format!("{sha256}.jpg"))
        })
    }
    pub fn kept(&self, sha256: &str, size: Size) -> Option<Vec<u8>> {
        // A copy that was cut off while it was written never got its name.
        fs::read(self.place(sha256, size)?)
            .ok()
            .filter(|bytes| !bytes.is_empty())
    }
    /// Whether it is there, without reading it.
    pub fn has(&self, sha256: &str, size: Size) -> bool {
        self.place(sha256, size)
            .and_then(|place| fs::metadata(place).ok())
            .is_some_and(|facts| facts.len() > 0)
    }
    /// Keeps it for the next time. A full disk or any other trouble only means that it is made
    /// again then.
    pub fn keep(&self, sha256: &str, size: Size, bytes: &[u8]) {
        if let Err(error) = self.write(sha256, size, bytes) {
            tracing::warn!(event="thumbnail_not_kept",error_type=%error.kind());
        }
    }
    fn write(&self, sha256: &str, size: Size, bytes: &[u8]) -> io::Result<()> {
        let Some(place) = self.place(sha256, size) else {
            return Ok(());
        };
        let folder = place.parent().unwrap_or(&self.folder);
        fs::create_dir_all(folder)?;
        let free = room(folder).ok().flatten().map(|(_, free)| free);
        if free.is_some_and(|free| free < self.free) {
            return Ok(());
        }
        // Two pages may ask for the same one at once.
        let partial = folder.join(format!("{}.part", uuid::Uuid::new_v4()));
        let written = fs::write(&partial, bytes).and_then(|()| fs::rename(&partial, &place));
        if written.is_err() {
            let _ = fs::remove_file(&partial);
        }
        written?;
        if size == Size::Large {
            self.taken.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            self.make_room()?;
        }
        Ok(())
    }
    /// Takes the oldest large ones away when they are more than allowed, down to nine tenths.
    fn make_room(&self) -> io::Result<()> {
        let Ok(mut counted) = self.tidying.try_lock() else {
            return Ok(());
        };
        if *counted && self.taken.load(Ordering::Relaxed) <= self.limit {
            return Ok(());
        }
        let mut found = Vec::new();
        for folder in fs::read_dir(self.folder.join(Size::Large.folder()))? {
            files(&folder?.path(), &mut found)?;
        }
        let mut taken: u64 = found.iter().map(|(_, bytes, _)| bytes).sum();
        if taken > self.limit {
            found.sort();
            for (_, bytes, path) in &found {
                if taken <= self.limit / 10 * 9 {
                    break;
                }
                fs::remove_file(path)?;
                taken -= bytes;
            }
        }
        self.taken.store(taken, Ordering::Relaxed);
        *counted = true;
        Ok(())
    }
}
fn files(folder: &Path, found: &mut Vec<(SystemTime, u64, PathBuf)>) -> io::Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for file in fs::read_dir(folder)? {
        let file = file?;
        let facts = file.metadata()?;
        found.push((facts.modified()?, facts.len(), file.path()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;

    fn photo(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(width, height, |x, y| image::Rgb([x as u8, y as u8, 90]))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }
    fn measured(bytes: &[u8]) -> (u32, u32) {
        let picture = image::load_from_memory_with_format(bytes, ImageFormat::Jpeg).unwrap();
        (picture.width(), picture.height())
    }

    #[test]
    fn a_copy_is_as_large_as_it_is_needed_and_never_larger_than_the_photo() {
        let made = |photo: &[u8], size| measured(&smaller(photo, size).unwrap());
        assert_eq!(made(&photo(1440, 1800), Size::Small), (400, 500));
        assert_eq!(made(&photo(1440, 1800), Size::Large), (1280, 1600));
        assert_eq!(made(&photo(300, 200), Size::Small), (300, 200));
        assert_eq!(made(&photo(4000, 500), Size::Small), (1600, 200));
        assert!(smaller(b"\xff\xd8broken", Size::Small).is_err());
        assert_eq!(measured(&face(&photo(1440, 1800)).unwrap()), (180, 225));
        assert_eq!(measured(&face(&photo(100, 90)).unwrap()), (100, 90));
    }

    #[test]
    fn the_oldest_large_ones_make_room_and_the_small_ones_stay() {
        let folder = tempfile::tempdir().unwrap();
        let thumbnails = Thumbnails::new(folder.path().join("thumbnails"), 250, 0);
        let name = |n: u8| format!("{n:02x}").repeat(32);
        assert_eq!(thumbnails.kept(&name(1), Size::Large), None);
        for n in 1..=3 {
            thumbnails.keep(&name(n), Size::Small, &[n; 100]);
            thumbnails.keep(&name(n), Size::Large, &[n; 100]);
            // The times of the files decide.
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(thumbnails.kept(&name(1), Size::Large), None);
        assert_eq!(thumbnails.kept(&name(3), Size::Large), Some(vec![3; 100]));
        for n in 1..=3 {
            assert_eq!(thumbnails.kept(&name(n), Size::Small), Some(vec![n; 100]));
        }
        thumbnails.keep("../../elsewhere", Size::Small, b"x");
        assert_eq!(thumbnails.kept("../../elsewhere", Size::Small), None);
    }
}
