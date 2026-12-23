//! For the build scripts of the programs: what the Task Manager and the properties of a file
//! show. Writes the compiled form itself, because a compiler for it is hard to come by outside
//! of Windows.

use std::path::Path;
use std::{env, fs};

const ICON: u16 = 3;
const ICON_GROUP: u16 = 14;
const VERSION: u16 = 16;

const ENGLISH: u16 = 0x409;
const UNICODE: u16 = 1200;

pub fn embed(description: &str) {
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows/icon.ico");
    println!("cargo::rerun-if-changed=../ldm-windows/resources.rs");
    println!("cargo::rerun-if-changed={}", icon.display());
    let is = |variable, value| env::var(variable).is_ok_and(|actual| actual == value);
    if !is("CARGO_CFG_TARGET_OS", "windows") || !is("CARGO_CFG_TARGET_ENV", "msvc") {
        return;
    }
    // An empty resource marks the file as one of 32-bit Windows.
    let mut file = resource(0, 0, &[]);
    file.extend(icons(&fs::read(icon).expect("the icon is missing")));
    file.extend(resource(VERSION, 1, &version(description)));
    let path = Path::new(&env::var_os("OUT_DIR").expect("set by Cargo")).join("program.res");
    fs::write(&path, file).expect("cannot write the resources");
    println!("cargo::rustc-link-arg-bins={}", path.display());
}

fn resource(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
    let mut entry = Vec::new();
    let header_size = 32_u32;
    entry.extend((data.len() as u32).to_le_bytes());
    entry.extend(header_size.to_le_bytes());
    // The marker says that a number follows instead of a text.
    let language = if kind == 0 { 0 } else { ENGLISH };
    for number in [0xffff, kind, 0xffff, name, 0, 0, 0, language, 0, 0, 0, 0] {
        entry.extend(number.to_le_bytes());
    }
    entry.extend(data);
    align(&mut entry);
    entry
}

/// An icon file lists its images with their positions, a program with their numbers.
fn icons(file: &[u8]) -> Vec<u8> {
    const HEADER: usize = 6;
    const ENTRY: usize = 16;
    let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().expect("four bytes")) as usize;
    let count = u16::from_le_bytes([file[4], file[5]]);
    let (mut resources, mut group) = (Vec::new(), file[..HEADER].to_vec());
    for id in 1..=count {
        let entry = HEADER + usize::from(id - 1) * ENTRY;
        let (size, position) = (number(entry + 8), number(entry + 12));
        group.extend(&file[entry..entry + 12]);
        group.extend(id.to_le_bytes());
        resources.extend(resource(ICON, id, &file[position..position + size]));
    }
    resources.extend(resource(ICON_GROUP, 1, &group));
    resources
}

fn version(description: &str) -> Vec<u8> {
    let part = |name: &str| env::var(name).ok().and_then(|part| part.parse().ok()).unwrap_or(0_u16);
    let [major, minor, patch] =
        ["CARGO_PKG_VERSION_MAJOR", "CARGO_PKG_VERSION_MINOR", "CARGO_PKG_VERSION_PATCH"].map(part);
    let numbers = [u32::from(major) << 16 | u32::from(minor), u32::from(patch) << 16];
    let fixed: Vec<u8> = [
        0xfeef_04bd, // signature
        0x0001_0000, // version of this structure
        numbers[0],
        numbers[1], // file
        numbers[0],
        numbers[1], // product
        0x3f,
        0,           // flags
        0x0004_0004, // Windows NT
        1,           // a program
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();

    let version = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let texts = [
        ("FileDescription", description),
        ("FileVersion", &version),
        ("ProductName", "Libre Download Manager"),
        ("ProductVersion", &version),
        ("LegalCopyright", "GPL-3.0-or-later"),
    ]
    .map(|(name, value)| {
        let value = utf16(value);
        node(name, true, value.len() / 2, &value, &[])
    });
    let table = node(&format!("{ENGLISH:04x}{UNICODE:04x}"), true, 0, &[], &texts);
    let translation: Vec<u8> = [ENGLISH, UNICODE].into_iter().flat_map(u16::to_le_bytes).collect();
    let translation = node("Translation", false, translation.len(), &translation, &[]);
    let children =
        [node("StringFileInfo", true, 0, &[], &[table]), node("VarFileInfo", true, 0, &[], &[translation])];
    node("VS_VERSION_INFO", false, fixed.len(), &fixed, &children)
}

/// Every part of the version information looks like this and contains others.
fn node(key: &str, is_text: bool, value_length: usize, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut node = vec![0, 0];
    node.extend((value_length as u16).to_le_bytes());
    node.extend(u16::from(is_text).to_le_bytes());
    node.extend(utf16(key));
    align(&mut node);
    node.extend(value);
    for child in children {
        align(&mut node);
        node.extend(child);
    }
    let length = (node.len() as u16).to_le_bytes();
    node[..2].copy_from_slice(&length);
    node
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn align(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}
