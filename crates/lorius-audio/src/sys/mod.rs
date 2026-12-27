/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The audio devices and the clock of each system.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_devices;
#[cfg(not(any(target_os = "macos", windows)))]
mod none;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_devices;

#[cfg(windows)]
pub(crate) use self::windows::*;
#[cfg(target_os = "macos")]
pub(crate) use macos::*;
#[cfg(target_os = "macos")]
pub(crate) use macos_devices::{Watch, devices, resolve};
#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) use none::*;
#[cfg(windows)]
pub(crate) use windows_devices::{Watch, devices, resolve};
