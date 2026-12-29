//! What a seed decides: the same number gives the same story and the same photos.

/// Always the same numbers for the same seed, so a failure can be repeated.
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }
    pub fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        (!from.is_empty()).then(|| from[self.below(from.len())].clone())
    }
}

/// A photo with a size of its own. Files of one size and second count as the same file.
pub fn noise(seed: u64, photo: u32) -> Vec<u8> {
    let mut random = Random(seed * 100 + u64::from(photo) + 1);
    let picture = image::RgbImage::from_fn(32 + photo * 16, 2, |_, _| {
        image::Rgb(std::array::from_fn(|_| {
            u8::try_from(random.below(256)).unwrap()
        }))
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}
