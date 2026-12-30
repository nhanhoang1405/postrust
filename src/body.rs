//! A response body: a preview in memory, and all of it in a temporary file when it is longer.
use std::{
    fs::File,
    io::{self, Seek, Write},
};

pub const PREVIEW: usize = 2 * 1024 * 1024;
#[derive(Debug, Default)]
pub struct Body {
    preview: Vec<u8>,
    /// Holds the body from its first byte. It has no name on disk and disappears when dropped.
    whole: Option<File>,
    size: u64,
    /// Why bytes are missing from the copy that is kept.
    missing: Option<String>,
}
impl Body {
    /// The first bytes, up to `PREVIEW`.
    pub fn preview(&self) -> &[u8] {
        &self.preview
    }
    /// How many bytes were received.
    pub fn size(&self) -> u64 {
        self.size
    }
    /// How many bytes can be saved.
    pub fn kept(&self) -> u64 {
        if self.whole.is_some() {
            self.size
        } else {
            self.preview.len() as u64
        }
    }
    pub fn longer_than_preview(&self) -> bool {
        self.size > self.preview.len() as u64
    }
    pub fn uses_disk(&self) -> bool {
        self.whole.is_some()
    }
    pub fn missing(&self) -> Option<&str> {
        self.missing.as_deref()
    }
    pub fn mark_missing(&mut self, reason: impl Into<String>) {
        self.missing.get_or_insert(reason.into());
    }
    /// Frees disk space. The preview remains.
    pub fn drop_file(&mut self, reason: &str) {
        if self.whole.take().is_some() {
            self.missing = Some(reason.into());
        }
    }
    /// Adds received bytes. Returns false when no more should be read.
    pub fn push(&mut self, chunk: &[u8], limit: u64) -> bool {
        let room = usize::try_from(limit - self.size).unwrap_or(usize::MAX);
        let part = &chunk[..chunk.len().min(room)];
        if self.size + part.len() as u64 > PREVIEW as u64
            && let Err(error) = self.store(part)
        {
            self.whole = None;
            self.missing = Some(format!("cannot store it temporarily: {error}"));
        }
        let space = PREVIEW - self.preview.len();
        self.preview
            .extend_from_slice(&part[..part.len().min(space)]);
        self.size += part.len() as u64;
        if part.len() < chunk.len() {
            self.mark_missing(format!("only {} are kept", size_label(limit)));
        }
        self.missing.is_none()
    }
    fn store(&mut self, part: &[u8]) -> io::Result<()> {
        if self.whole.is_none() {
            let mut file = tempfile::tempfile()?;
            file.write_all(&self.preview)?;
            self.whole = Some(file);
        }
        match &mut self.whole {
            Some(file) => file.write_all(part),
            None => Ok(()),
        }
    }
    /// Writes every byte that is kept.
    pub fn write_to(&self, output: &mut impl Write) -> io::Result<u64> {
        if let Some(mut file) = self.whole.as_ref() {
            file.rewind()?;
            io::copy(&mut file, output)
        } else {
            output.write_all(&self.preview)?;
            Ok(self.preview.len() as u64)
        }
    }
}
pub fn size_label(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes < MIB {
        format!("{bytes} bytes")
    } else if bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn saved(body: &Body) -> Vec<u8> {
        let mut output = vec![];
        let written = body.write_to(&mut output).unwrap();
        assert_eq!(written, output.len() as u64);
        assert_eq!(written, body.kept());
        output
    }
    #[test]
    fn long_bodies_are_kept_exactly_and_only_the_preview_stays_in_memory() {
        let data: Vec<u8> = (0..PREVIEW * 2 + 77).map(|i| (i % 251) as u8).collect();
        let mut body = Body::default();
        for chunk in data.chunks(100_003) {
            assert!(body.push(chunk, u64::MAX));
        }
        assert_eq!(body.preview(), &data[..PREVIEW]);
        assert_eq!(body.size(), data.len() as u64);
        assert!(body.uses_disk() && body.missing().is_none());
        assert_eq!(saved(&body), data);
        assert_eq!(saved(&body), data, "saving twice works");
        body.drop_file("released");
        assert_eq!(body.missing(), Some("released"));
        assert_eq!(saved(&body), &data[..PREVIEW]);
        // One byte decides whether a file is needed.
        for (length, disk) in [(PREVIEW, false), (PREVIEW + 1, true)] {
            let mut body = Body::default();
            assert!(body.push(&data[..length], u64::MAX));
            assert_eq!(body.uses_disk(), disk);
            assert_eq!(body.longer_than_preview(), disk);
            assert_eq!(saved(&body), &data[..length]);
        }
    }
    #[test]
    fn the_limit_is_exact_and_explained() {
        let limit = PREVIEW as u64 + 10;
        let mut body = Body::default();
        assert!(body.push(&vec![1; PREVIEW + 10], limit));
        assert!(body.missing().is_none());
        assert!(!body.push(&[2; 5], limit));
        assert_eq!(saved(&body), vec![1; PREVIEW + 10]);
        assert_eq!(body.missing(), Some("only 2.0 MiB are kept"));
        assert_eq!(size_label(1_048_575), "1048575 bytes");
        assert_eq!(size_label(100 * 1024 * 1024), "100 MiB");
    }
}
