/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Platform-specific primitives behind the flow model.

#[cfg(unix)]
mod unix;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_surface;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_surface;

#[cfg(unix)]
pub(crate) use unix::*;

#[cfg(target_os = "macos")]
pub(crate) use macos::*;
#[cfg(target_os = "macos")]
pub(crate) use macos_surface::*;

#[cfg(windows)]
pub(crate) use self::windows::*;
#[cfg(windows)]
pub(crate) use windows_surface::*;
