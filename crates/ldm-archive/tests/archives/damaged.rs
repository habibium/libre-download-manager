//! Every run tries other changes. `LDM_FUZZ_SECONDS=600` goes on for longer, `LDM_FUZZ_SEED` repeats a run.

use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::time::{Duration, Instant};

use ldm_archive::Limits;

use crate::builders::{Tar, ZipEntry, gzip, zip};
use crate::support::Place;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

fn samples() -> Vec<(String, Vec<u8>)> {
    let mut samples = Vec::new();
    for entry in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        samples.push((name, fs::read(entry.path()).unwrap()));
    }
    samples.sort();
    let link = ZipEntry { mode: 0o120_777, is_deflated: false, ..ZipEntry::new("l", b"a/b") };
    samples.push(("own.zip".into(), zip(&[ZipEntry::new("a/b", b"content"), link])));
    let tar = Tar::default()
        .entry(b'x', "x", "", b"11 path=ab\n16 mtime=100.5\n")
        .file("a", "1")
        .entry(b'L', "x", "", b"long/name\0")
        .file("b", "2")
        .entry(b'1', "c", "a", b"")
        .entry(b'2', "d", "a", b"")
        .finish();
    samples.push(("own.tgz".into(), gzip(&tar)));
    samples.push(("own.tar".into(), tar));
    samples
}

fn damage(content: &mut Vec<u8>, others: &[(String, Vec<u8>)], random: &mut Random) {
    const EXTREMES: [u8; 8] = [0, 1, 0x7f, 0x80, 0xff, 0xfe, b'/', b'.'];
    for _ in 0..=random.below(4) {
        let at = random.below(content.len());
        match random.below(8) {
            0 => content.truncate(at),
            1..=3 => {
                if let Some(byte) = content.get_mut(at) {
                    *byte ^= 1 << random.below(8);
                }
            }
            4 => {
                let end = (at + 1 + random.below(8)).min(content.len());
                let value = EXTREMES[random.below(EXTREMES.len())];
                content[at.min(end)..end].fill(value);
            }
            5 => {
                let end = (at + random.below(64)).min(content.len());
                let part = content[at.min(end)..end].to_vec();
                let place = random.below(content.len() + 1);
                content.splice(place..place, part);
            }
            6 => {
                let end = (at + random.below(32)).min(content.len());
                content.drain(at.min(end)..end);
            }
            _ => {
                let other = &others[random.below(others.len())].1;
                let start = random.below(other.len());
                content.truncate(at);
                content.extend(&other[start..]);
            }
        }
    }
}

/// The checks at the end of most formats stop random changes early, so some of them are made right again.
fn repair(name: &str, content: &mut [u8]) {
    if name.ends_with(".tar") {
        for block in content.as_chunks_mut::<512>().0 {
            if block[257..262] == *b"ustar" {
                block[148..156].fill(b' ');
                let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
                block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            }
        }
    } else if name.ends_with(".7z") && content.len() >= 32 {
        let number = |at: usize| u64::from_le_bytes(content[at..at + 8].try_into().unwrap());
        let start = usize::try_from(number(12)).ok().and_then(|offset| offset.checked_add(32));
        let end = start.and_then(|start| start.checked_add(usize::try_from(number(20)).ok()?));
        if let (Some(start), Some(end)) = (start, end)
            && let Some(table) = content.get(start..end)
        {
            let sum = crc32fast::hash(table);
            content[28..32].copy_from_slice(&sum.to_le_bytes());
        }
        let sum = crc32fast::hash(&content[12..32]);
        content[8..12].copy_from_slice(&sum.to_le_bytes());
    }
}

#[test]
fn nothing_but_errors_comes_of_it() {
    let variable = |name: &str| std::env::var(name).ok().and_then(|value| value.parse::<u64>().ok());
    let seed = variable("LDM_FUZZ_SEED").unwrap_or_else(|| RandomState::new().hash_one(1)) | 1;
    let time = Duration::from_secs(variable("LDM_FUZZ_SECONDS").unwrap_or(2));
    let samples = samples();
    let mut random = Random(seed);
    let start = Instant::now();
    let (mut runs, mut successes) = (0, 0);
    let limits = Limits { bytes: 200_000, entries: 100, memory: 1024 * 1024 };
    while start.elapsed() < time {
        let (name, mut content) = samples[random.below(samples.len())].clone();
        // What is inside of a compressed archive is only reached if the outside is intact.
        damage(&mut content, &samples, &mut random);
        repair(&name, &mut content);
        let (name, content) = match (name.ends_with(".tar"), random.below(3)) {
            (true, 0) => (format!("{name}.gz"), gzip(&content)),
            _ => (name, content),
        };
        let kept = std::env::temp_dir().join(format!("ldm-archive-{}", std::process::id()));
        if time > Duration::from_secs(10) {
            // For a crash that takes this process along.
            fs::write(&kept, &content).unwrap();
        }
        let mut place = Place::new();
        place.limits = limits;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| place.unpack(&name, &content)));
        match result {
            Ok(result) => {
                successes += u32::from(result.is_ok());
                let size = size_of(&place.out());
                assert!(size <= limits.bytes, "{size} bytes, seed {seed}, run {runs}, {name}");
            }
            Err(_) => {
                fs::write(&kept, &content).unwrap();
                panic!("seed {seed}, run {runs}, {name}, see {}", kept.display());
            }
        }
        let _ = fs::remove_file(kept);
        runs += 1;
    }
    println!("{runs} archives, {successes} of them still fine, seed {seed}");
}

fn size_of(folder: &Path) -> u64 {
    let sizes = fs::read_dir(folder).unwrap().map(|entry| {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() { size_of(&entry.path()) } else { entry.metadata().unwrap().len() }
    });
    sizes.sum()
}
