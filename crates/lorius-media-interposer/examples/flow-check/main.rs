/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Writes a video flow at a fixed rate, or reads one and reports once a second the time from
//! commit to read and the grains missed. Usage is in docs/media-interposer.md.

#[cfg(target_os = "macos")]
mod check;

#[cfg(target_os = "macos")]
fn main() {
    check::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("flow-check: there are no flows on this system");
    std::process::exit(1);
}
