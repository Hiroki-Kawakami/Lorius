/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Writes what a resource compiler of Windows would: the icon of an executable, and what its
//! properties tell.

const ICON: u16 = 3;
const ICON_GROUP: u16 = 14;
const VERSION: u16 = 16;

const ENGLISH: u16 = 0x409;
const UTF_16: u16 = 1200;

pub(crate) struct About<'a> {
    pub(crate) name: &'a str,
    pub(crate) version: &'a str,
    pub(crate) numbers: [u16; 3],
}

/// A `.res` file. The icon is the first of the executable, with the number 1, which windows have
/// too. It is of pictures by their sides.
pub(crate) fn file(icon: &[(u32, Vec<u8>)], about: &About) -> Vec<u8> {
    let mut file = Vec::new();
    // Tells it from a file of 16-bit Windows.
    add(&mut file, 0, 0, 0, &[]);
    if !icon.is_empty() {
        let mut group = Vec::new();
        for word in [0, 1, icon.len() as u16] {
            group.extend(word.to_le_bytes());
        }
        for ((side, data), id) in icon.iter().zip(1u16..) {
            add(&mut file, ICON, id, ENGLISH, data);
            // 0 stands for 256.
            group.extend([*side as u8, *side as u8, 0, 0]);
            group.extend(1u16.to_le_bytes());
            group.extend(32u16.to_le_bytes());
            group.extend((data.len() as u32).to_le_bytes());
            group.extend(id.to_le_bytes());
        }
        add(&mut file, ICON_GROUP, 1, ENGLISH, &group);
    }
    add(&mut file, VERSION, 1, ENGLISH, &version(about));
    file
}

fn add(file: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(32u32.to_le_bytes());
    for number in [kind, name] {
        file.extend(0xffffu16.to_le_bytes());
        file.extend(number.to_le_bytes());
    }
    file.extend(0u32.to_le_bytes());
    // Nothing reads them, but resource compilers set them.
    let flags: u16 = if kind == 0 { 0 } else { 0x1030 };
    file.extend(flags.to_le_bytes());
    file.extend(language.to_le_bytes());
    file.extend([0; 8]);
    file.extend(data);
    align(file);
}

fn align(data: &mut Vec<u8>) {
    data.resize(data.len().next_multiple_of(4), 0);
}

fn utf_16(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

/// A block of version information, which is made of such. The length of text is in characters.
fn block(key: &str, length: usize, is_text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut data = vec![0; 2];
    data.extend((length as u16).to_le_bytes());
    data.extend(u16::from(is_text).to_le_bytes());
    data.extend(utf_16(key));
    align(&mut data);
    data.extend(value);
    for block in inside {
        align(&mut data);
        data.extend(block);
    }
    let whole = data.len() as u16;
    data[..2].copy_from_slice(&whole.to_le_bytes());
    data
}

fn version(about: &About) -> Vec<u8> {
    let [major, minor, patch] = about.numbers.map(u32::from);
    let mut fixed = Vec::new();
    let number = [major << 16 | minor, patch << 16];
    let kind = [0x3f, 0, 0x40004, 1, 0, 0, 0];
    let head = [0xfeef_04bd, 0x10000];
    for word in head.into_iter().chain(number).chain(number).chain(kind) {
        fixed.extend(u32::to_le_bytes(word));
    }
    let text = |key: &str, value: &str| {
        let value = utf_16(value);
        block(key, value.len() / 2, true, &value, &[])
    };
    let texts = [
        text("FileDescription", about.name),
        text("FileVersion", about.version),
        text("ProductName", about.name),
        text("ProductVersion", about.version),
    ];
    let table = block("040904B0", 0, true, &[], &texts);
    let translation: Vec<u8> = [ENGLISH, UTF_16]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    let translation = block("Translation", translation.len(), false, &translation, &[]);
    let inside = [
        block("StringFileInfo", 0, true, &[], &[table]),
        block("VarFileInfo", 0, true, &[], &[translation]),
    ];
    block("VS_VERSION_INFO", fixed.len(), false, &fixed, &inside)
}
