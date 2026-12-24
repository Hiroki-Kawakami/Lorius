/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What an app and those who drive it talk through, open only to programs of the same user.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(super) use unix::{Connection, Listener};
#[cfg(windows)]
pub(super) use windows::{Connection, Listener};
