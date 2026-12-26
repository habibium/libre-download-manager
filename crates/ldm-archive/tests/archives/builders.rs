//! Makes archives that no decent program would.

use std::io::Write;

use flate2::Compression;
use flate2::write::{DeflateEncoder, GzEncoder};

pub fn gzip(content: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(content).unwrap();
    encoder.finish().unwrap()
}

#[derive(Default)]
pub struct Tar(pub Vec<u8>);

impl Tar {
    pub fn entry(mut self, kind: u8, name: &str, target: &str, content: &[u8]) -> Self {
        self.header(kind, name, target, content.len() as u64);
        self.data(content);
        self
    }

    pub fn file(self, name: &str, content: &str) -> Self {
        self.entry(b'0', name, "", content.as_bytes())
    }

    pub fn header(&mut self, kind: u8, name: &str, target: &str, size: u64) {
        let mut block = [0; 512];
        block[..name.len().min(100)].copy_from_slice(&name.as_bytes()[..name.len().min(100)]);
        block[100..108].copy_from_slice(b"0000644\0");
        block[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        block[136..148].copy_from_slice(b"14616137351\0");
        block[156] = kind;
        block[157..157 + target.len()].copy_from_slice(target.as_bytes());
        block[257..265].copy_from_slice(b"ustar\x0000");
        block[148..156].copy_from_slice(b"        ");
        let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
        block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        self.0.extend(block);
    }

    pub fn data(&mut self, content: &[u8]) {
        self.0.extend(content);
        self.0.resize(self.0.len().next_multiple_of(512), 0);
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.0.extend([0; 1024]);
        self.0
    }
}

pub struct ZipEntry {
    pub name: Vec<u8>,
    pub content: Vec<u8>,
    pub is_deflated: bool,
    pub flags: u16,
    /// As on Unix.
    pub mode: u32,
    /// Instead of the real one.
    pub size: Option<u32>,
    /// The place of the data of another entry.
    pub like: Option<usize>,
}

impl ZipEntry {
    pub fn new(name: &str, content: &[u8]) -> Self {
        Self {
            name: name.into(),
            content: content.into(),
            is_deflated: true,
            flags: 0,
            mode: 0o100_644,
            size: None,
            like: None,
        }
    }
}

pub fn zip(entries: &[ZipEntry]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut table = Vec::new();
    let mut offsets = Vec::new();
    for entry in entries {
        let packed = if entry.is_deflated {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
            encoder.write_all(&entry.content).unwrap();
            encoder.finish().unwrap()
        } else {
            entry.content.clone()
        };
        let offset = entry.like.map_or(archive.len() as u32, |index| offsets[index]);
        offsets.push(offset);
        let mut fields = Vec::new();
        fields.extend(20u16.to_le_bytes());
        fields.extend(entry.flags.to_le_bytes());
        fields.extend(if entry.is_deflated { 8u16 } else { 0 }.to_le_bytes());
        fields.extend([0; 4]);
        fields.extend(crc32fast::hash(&entry.content).to_le_bytes());
        fields.extend((packed.len() as u32).to_le_bytes());
        fields.extend(entry.size.unwrap_or(entry.content.len() as u32).to_le_bytes());
        fields.extend((entry.name.len() as u16).to_le_bytes());
        fields.extend(0u16.to_le_bytes());
        if entry.like.is_none() {
            archive.extend(b"PK\x03\x04");
            archive.extend(&fields);
            archive.extend(&entry.name);
            archive.extend(&packed);
        }
        table.extend(b"PK\x01\x02");
        table.extend([20, 3]);
        table.extend(&fields);
        table.extend([0; 6]);
        table.extend((entry.mode << 16).to_le_bytes());
        table.extend(offset.to_le_bytes());
        table.extend(&entry.name);
    }
    let start = archive.len() as u32;
    archive.extend(&table);
    archive.extend(b"PK\x05\x06\0\0\0\0");
    archive.extend((entries.len() as u16).to_le_bytes());
    archive.extend((entries.len() as u16).to_le_bytes());
    archive.extend((table.len() as u32).to_le_bytes());
    archive.extend(start.to_le_bytes());
    archive.extend([0; 2]);
    archive
}
