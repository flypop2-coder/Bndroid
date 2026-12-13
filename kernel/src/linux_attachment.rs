//! A paired SEND can carry one sealed, bounded file. The recipient owns
//! only the latest delivery and every open has an independent read position.
use crate::linux_fd::FileRef;

pub const TEXT: u64 = 1;
pub const MASK: u64 = 63;
const PNG: u64 = 2;
const JPEG: u64 = 4;
const WEBP: u64 = 8;
const PDF: u64 = 16;
const TXT: u64 = 32;

fn matches(kind: u64, head: &[u8], size: u64) -> bool {
    match kind {
        PNG => size >= 33 && head.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
        JPEG => size >= 4 && head.starts_with(b"\xff\xd8\xff"),
        WEBP => {
            size >= 20
                && head.starts_with(b"RIFF")
                && head.get(8..15) == Some(b"WEBPVP8")
                && u32::from_le_bytes(head[4..8].try_into().unwrap()) as u64 + 8 == size
        }
        PDF => head.starts_with(b"%PDF-"),
        TXT => !head.is_empty() && !head.contains(&0),
        _ => false,
    }
}

pub struct Attachment {
    pub kind: u64,
    file: FileRef,
}

impl Attachment {
    pub fn new(file: FileRef, kind: u64) -> Result<Self, i64> {
        // Only anonymous, immutable snapshot files can be shared. Never
        // retain a private file, a Binder device, or an arbitrary descriptor.
        let view = file.shared_document()?;
        let memory = view.memory().ok_or(13)?;
        let mut header = [0; 16];
        let n = memory.read(0, &mut header);
        if !matches(kind, &header[..n], memory.len()) {
            return Err(22);
        }
        Ok(Self { file, kind })
    }

    pub fn open(&self) -> Result<FileRef, i64> {
        self.file.shared_document()
    }

    pub fn size(&self) -> u64 {
        self.file.memory().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux_fd::Target;

    #[test]
    fn only_exact_single_file_formats() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        assert!(matches(PNG, png, 128));
        assert!(!matches(PNG, png, 32));
        assert!(!matches(JPEG, png, 128));
        assert!(!matches(PNG | JPEG, png, 128));
        assert!(!matches(TEXT, b"plain", 5));
        assert!(matches(TXT, b"plain", 5));
        assert!(!matches(TXT, b"abc\0", 4));
        assert!(matches(PDF, b"%PDF-1.7", 250));
        assert!(matches(JPEG, b"\xff\xd8\xff\xe0", 256));
        assert!(matches(WEBP, b"RIFF\x18\0\0\0WEBPVP8L", 32));
        assert!(!matches(WEBP, b"RIFF\x18\0\0\0WEBPVP8L", 33));
        for kind in [0, PNG, JPEG, WEBP, PDF, TXT, 64] {
            assert!(!matches(kind, b"", 0));
        }
    }

    #[test]
    fn never_grant_unsealed_empty_or_foreign_descriptors() {
        let bad = FileRef::try_new(Target::Null, 0).unwrap();
        assert!(Attachment::new(bad, PNG).is_err());
        let file = FileRef::try_memory(b"bndroid-share", 3).unwrap();
        assert!(file.shared_document().is_err());
        file.memory().unwrap().add_seals(15, false).unwrap();
        assert!(file.shared_document().is_err());
        assert!(
            FileRef::try_properties()
                .unwrap()
                .shared_document()
                .is_err()
        );
    }
}
