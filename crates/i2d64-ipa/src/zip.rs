/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Minimal ZIP reader for .ipa files: central directory parsing and
//! entry extraction (stored + deflate). Enough for IPAs, which are
//! ordinary zips; no streaming writer, no zip64 (IPAs are far below
//! 4GB), no encryption.

use crate::inflate::inflate;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipError {
    NotAZip,
    Truncated,
    UnsupportedMethod(u16),
    BadCrc { expected: u32, actual: u32 },
    EntryNotFound(String),
    /// Decompressed entry would exceed the caller's cap.
    TooLarge,
    BadUtf8,
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::NotAZip => write!(f, "not a ZIP file"),
            ZipError::Truncated => write!(f, "ZIP file truncated"),
            ZipError::UnsupportedMethod(m) => {
                write!(f, "unsupported ZIP compression method {m}")
            }
            ZipError::BadCrc { expected, actual } => {
                write!(f, "ZIP CRC mismatch (expected {expected:#x}, got {actual:#x})")
            }
            ZipError::EntryNotFound(name) => write!(f, "ZIP entry not found: {name}"),
            ZipError::TooLarge => write!(f, "ZIP entry too large"),
            ZipError::BadUtf8 => write!(f, "ZIP entry name is not UTF-8"),
        }
    }
}

impl std::error::Error for ZipError {}

/// CRC-32 (IEEE) table, generated at compile time const.
const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = make_crc_table();

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc = CRC_TABLE[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntryInfo {
    pub name: String,
    pub method: u16,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub crc32: u32,
    pub local_header_offset: u64,
}

fn rd16(data: &[u8], off: usize) -> Result<u16, ZipError> {
    let b = data.get(off..off + 2).ok_or(ZipError::Truncated)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn rd32(data: &[u8], off: usize) -> Result<u32, ZipError> {
    let b = data.get(off..off + 4).ok_or(ZipError::Truncated)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// A parsed ZIP archive over an in-memory byte slice.
pub struct ZipArchive<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntryInfo>,
}

impl<'a> ZipArchive<'a> {
    pub fn new(data: &'a [u8]) -> Result<ZipArchive<'a>, ZipError> {
        // Find the End Of Central Directory record by scanning back.
        let scan_from = data.len().saturating_sub(22 + 65536);
        let mut eocd: Option<usize> = None;
        let mut i = data.len().saturating_sub(22);
        loop {
            if rd32(data, i)? == 0x0605_4b50 {
                eocd = Some(i);
                break;
            }
            if i <= scan_from {
                break;
            }
            i -= 1;
        }
        let eocd = eocd.ok_or(ZipError::NotAZip)?;
        let total = rd16(data, eocd + 10)? as usize;
        let cd_offset = rd32(data, eocd + 16)? as usize;

        let mut entries = Vec::with_capacity(total);
        let mut pos = cd_offset;
        for _ in 0..total {
            if rd32(data, pos)? != 0x0201_4b50 {
                return Err(ZipError::NotAZip);
            }
            let method = rd16(data, pos + 10)?;
            let crc = rd32(data, pos + 16)?;
            let comp_size = rd32(data, pos + 20)? as u64;
            let uncomp_size = rd32(data, pos + 24)? as u64;
            let name_len = rd16(data, pos + 28)? as usize;
            let extra_len = rd16(data, pos + 30)? as usize;
            let comment_len = rd16(data, pos + 32)? as usize;
            let local_offset = rd32(data, pos + 42)? as u64;
            let name_bytes = data
                .get(pos + 46..pos + 46 + name_len)
                .ok_or(ZipError::Truncated)?;
            let name = String::from_utf8(name_bytes.to_vec())
                .map_err(|_| ZipError::BadUtf8)?;
            entries.push(ZipEntryInfo {
                name,
                method,
                compressed_size: comp_size,
                uncompressed_size: uncomp_size,
                crc32: crc,
                local_header_offset: local_offset,
            });
            pos += 46 + name_len + extra_len + comment_len;
        }
        Ok(ZipArchive { data, entries })
    }

    pub fn entries(&self) -> &[ZipEntryInfo] {
        &self.entries
    }

    pub fn entry_names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    pub fn find(&self, name: &str) -> Option<&ZipEntryInfo> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Extract one entry, refusing output beyond `max_output`.
    pub fn read_entry(
        &self,
        name: &str,
        max_output: usize,
    ) -> Result<Vec<u8>, ZipError> {
        let entry = self
            .find(name)
            .ok_or_else(|| ZipError::EntryNotFound(name.to_string()))?;
        self.read_entry_info(entry, max_output)
    }

    pub fn read_entry_info(
        &self,
        entry: &ZipEntryInfo,
        max_output: usize,
    ) -> Result<Vec<u8>, ZipError> {
        if entry.uncompressed_size > max_output as u64 {
            return Err(ZipError::TooLarge);
        }
        let pos = entry.local_header_offset as usize;
        if rd32(self.data, pos)? != 0x0403_4b50 {
            return Err(ZipError::NotAZip);
        }
        let name_len = rd16(self.data, pos + 26)? as usize;
        let extra_len = rd16(self.data, pos + 28)? as usize;
        let data_start = pos + 30 + name_len + extra_len;
        let data_end = data_start + entry.compressed_size as usize;
        let compressed = self
            .data
            .get(data_start..data_end)
            .ok_or(ZipError::Truncated)?;
        let out = match entry.method {
            0 => compressed.to_vec(),
            8 => inflate(compressed, max_output).map_err(|e| {
                // Surface inflate failures as truncation: the entry
                // bytes are not a valid deflate stream.
                let _ = e;
                ZipError::Truncated
            })?,
            other => return Err(ZipError::UnsupportedMethod(other)),
        };
        if out.len() as u64 != entry.uncompressed_size {
            return Err(ZipError::Truncated);
        }
        let actual = crc32(&out);
        if actual != entry.crc32 {
            return Err(ZipError::BadCrc {
                expected: entry.crc32,
                actual,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../tests/fixtures/zip.rs");

    #[test]
    fn lists_and_reads_entries() {
        let archive = ZipArchive::new(ZIP_FIXTURE).unwrap();
        assert_eq!(archive.entries().len(), 2);
        let stored = archive.read_entry("Test.app/Info.plist", 1024).unwrap();
        assert_eq!(stored, b"<plist>stored</plist>");
        let deflated = archive.read_entry("Test.app/data.bin", 4096).unwrap();
        assert_eq!(deflated, b"deflated-data-".repeat(20));
    }

    #[test]
    fn crc32_known_value() {
        // "123456789" has the canonical CRC-32 check value 0xCBF43926.
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn rejects_garbage() {
        assert!(ZipArchive::new(b"not a zip at all, nope").is_err());
        let archive = ZipArchive::new(ZIP_FIXTURE).unwrap();
        assert!(archive.read_entry("missing.txt", 100).is_err());
        assert!(archive.read_entry("Test.app/data.bin", 10).is_err());
    }
}
