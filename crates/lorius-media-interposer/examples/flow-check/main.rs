/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Writes a video flow at a fixed rate, with sound if asked to, or reads one and reports once a
//! second the time from commit to read, the grains missed and how the sound fits. Usage is in
//! docs/media-interposer.md.

#[cfg(any(target_os = "macos", windows))]
mod check;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

#[cfg(any(target_os = "macos", windows))]
fn main() {
    check::main();
}

#[cfg(not(any(target_os = "macos", windows)))]
fn main() {
    eprintln!("flow-check: there are no flows on this system");
    std::process::exit(1);
}
