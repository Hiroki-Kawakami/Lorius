/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::{Path, PathBuf};
use std::process::Command;

use super::app::xcode;
use super::{Parts, archive};
use crate::{Result, run};

/// Signs `libraries` in the app and then the app, and has Apple notarize it if asked to. Without
/// a certificate the signature names nobody, and the app runs only where nothing asks who made
/// it, as on this system.
pub(super) fn app(app: &Path, libraries: &[PathBuf], parts: &Parts) -> Result<()> {
    let certificate = parts.options.sign.as_deref();
    for part in libraries.iter().map(PathBuf::as_path).chain([app]) {
        let mut command = Command::new("/usr/bin/codesign");
        command.args(["--force", "--sign", certificate.unwrap_or("-")]);
        if certificate.is_some() {
            // Notarization asks for both.
            command.args(["--options", "runtime", "--timestamp"]);
        }
        run(command.arg(part))?;
    }
    if let Some(profile) = &parts.options.notarize {
        notarize(app, profile, parts.work)?;
    }
    Ok(())
}

fn notarize(app: &Path, profile: &str, work: &Path) -> Result<()> {
    let archive = work.join("notarize.zip");
    archive::zip(app, &archive)?;
    eprintln!("Waiting for the notary service");
    let mut submit = xcode("notarytool");
    submit.arg("submit").arg(&archive);
    let told = run(submit.args(["--keychain-profile", profile, "--wait"]))?;
    // The tool succeeds even where the service refuses.
    if !told.contains("status: Accepted") {
        return Err(format!("the app was not notarized:\n{told}"));
    }
    run(xcode("stapler").arg("staple").arg(app))?;
    Ok(())
}
