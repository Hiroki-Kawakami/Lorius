/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Drives apps without a screen or a hand on the mouse: [`open`] shows a component in a test,
//! and a [`Client`] drives an app that runs. See `docs/automation.md`.

mod client;
mod connection;
mod operation;
mod png;
pub(crate) mod server;
mod test_app;

pub use client::Client;
pub use operation::{Found, Operation, Reply};
pub use test_app::{Target, TestApp, open, open_window};
