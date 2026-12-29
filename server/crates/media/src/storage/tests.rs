mod archive;
mod replaced;
mod staging;
use super::*;

struct ZeroProgress;

impl Write for ZeroProgress {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Ok(0)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct ShortWrites(Vec<u8>);

impl Write for ShortWrites {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let count = bytes.len().min(2);
        self.0.extend_from_slice(&bytes[..count]);
        Ok(count)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn zero_progress_is_an_error_and_partial_progress_finishes_all_original_bytes() {
    assert!(write_complete(&mut ZeroProgress, b"original").is_err());
    let mut writer = ShortWrites(Vec::new());
    write_complete(&mut writer, b"original").unwrap();
    assert_eq!(writer.0, b"original");
}
