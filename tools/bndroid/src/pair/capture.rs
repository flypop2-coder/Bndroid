//! A paired guest produces exactly one unfiltered RGB scanout per PNG.
//! Authenticate the same bytes that we decode, with a fixed decompression limit.
use anyhow::{Result, ensure};
use flate2::{Decompress, FlushDecompress, Status};
use std::{fs::File, io::Read, path::Path};

pub(super) const STRIDE: usize = 720 * 3;
const ROWS: usize = 1600;
const RAW: usize = (STRIDE + 1) * ROWS;
const HEADER: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x02\xd0\0\0\x06\x40\x08\x02\0\0\0";
const END: &[u8] = b"\0\0\0\0IEND\xae\x42\x60\x82";

pub(super) struct Frame(pub Vec<u8>);
impl Frame {
    pub fn load(path: &Path, hash: &str) -> Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take((RAW + 8193) as u64)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= RAW + 8192 && crate::digest(&bytes) == hash,
            "capture size or SHA-256 mismatch"
        );
        Self::decode(&bytes)
    }
    fn decode(bytes: &[u8]) -> Result<Self> {
        let n = bytes.len();
        ensure!(
            n > 57
                && bytes.starts_with(HEADER)
                && bytes.ends_with(END)
                && bytes[29..33] == crc32fast::hash(&bytes[12..29]).to_be_bytes()
                && bytes[33..37] == ((n - 57) as u32).to_be_bytes()
                && &bytes[37..41] == b"IDAT"
                && bytes[n - 16..n - 12] == crc32fast::hash(&bytes[37..n - 16]).to_be_bytes(),
            "unexpected scanout framing"
        );
        let mut decoder = Decompress::new(true);
        let mut rows = vec![0; RAW + 1];
        let status = decoder.decompress(&bytes[41..n - 16], &mut rows, FlushDecompress::Finish)?;
        ensure!(
            status == Status::StreamEnd
                && decoder.total_out() == RAW as u64
                && decoder.total_in() == (n - 57) as u64,
            "incomplete or overlong scanout"
        );
        for y in 0..ROWS {
            let start = y * (STRIDE + 1);
            ensure!(rows[start] == 0, "filtered scanout");
            rows.copy_within(start + 1..start + 1 + STRIDE, y * STRIDE);
        }
        rows.truncate(STRIDE * ROWS);
        ensure!(
            rows.chunks_exact(3).any(|p| p != &rows[..3]),
            "blank scanout"
        );
        Ok(Self(rows))
    }

    pub fn crop(&self, left: usize, top: usize, w: usize, h: usize) -> Vec<u8> {
        let mut region = Vec::with_capacity(w * h * 3);
        for y in top..top + h {
            let offset = y * STRIDE + left * 3;
            region.extend_from_slice(&self.0[offset..offset + w * 3]);
        }
        region
    }

    pub fn band(&self, start: usize, end: usize) -> &[u8] {
        &self.0[start * STRIDE..end * STRIDE]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    fn png(raw: &[u8], suffix: &[u8]) -> Vec<u8> {
        let mut stream = ZlibEncoder::new(Vec::new(), Compression::fast());
        stream.write_all(raw).unwrap();
        let mut data = stream.finish().unwrap();
        data.extend_from_slice(suffix);
        let mut bytes = HEADER.to_vec();
        bytes.extend_from_slice(&crc32fast::hash(&HEADER[12..]).to_be_bytes());
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
        bytes.extend_from_slice(b"IDAT");
        bytes.extend(data);
        bytes.extend_from_slice(&crc32fast::hash(&bytes[37..]).to_be_bytes());
        bytes.extend_from_slice(END);
        bytes
    }
    #[test]
    fn exactly_one_complete_unfiltered_stream() {
        let mut rows = vec![0; RAW];
        rows[1] = 1;
        rows[RAW - 1] = 2;
        let mut bytes = png(&rows, &[]);
        let frame = Frame::decode(&bytes).unwrap();
        assert_eq!(frame.crop(0, 0, 1, 1), [1, 0, 0]);
        assert_eq!(frame.crop(719, 1599, 1, 1), [0, 0, 2]);
        bytes[41] ^= 1;
        assert!(Frame::decode(&bytes).is_err());
        assert!(Frame::decode(&png(&rows, &[0])).is_err());
        assert!(Frame::decode(&png(&rows[..RAW - 1], &[])).is_err());
        rows.push(0);
        assert!(Frame::decode(&png(&rows, &[])).is_err());
        rows[STRIDE + 1] = 1;
        assert!(Frame::decode(&png(&rows[..RAW], &[])).is_err());
    }
}
