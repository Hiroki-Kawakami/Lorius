/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The command `lorius`: bundles apps, and drives those that run. What it can do depends on the
//! features it is built with.

#[cfg(feature = "automation")]
mod automation;
#[cfg(feature = "bundle")]
mod bundle;

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(any(feature = "bundle", feature = "automation"))]
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(feature = "bundle")]
    if args.first().is_some_and(|command| command == "bundle") {
        return bundle::run(&args[1..]);
    }
    #[cfg(feature = "automation")]
    if let Some(command) = automation::parse(&args) {
        return automation::run(command);
    }
    let known: &[&str] = &[
        #[cfg(feature = "bundle")]
        bundle::USAGE,
        #[cfg(feature = "automation")]
        automation::USAGE,
    ];
    if known.is_empty() {
        eprintln!("lorius: it is built without the features with commands, bundle and automation");
    } else {
        eprintln!("usage: lorius COMMAND\n{}", known.join("\n"));
    }
    ExitCode::from(2)
}
