/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{Parts, at, copy, copy_assets, create, empty, sign};
use crate::app_icon::Art;
use crate::{Result, libraries, run};

/// The oldest macOS that Lorius runs on.
const OLDEST: &str = "15.0";

/// `directory/Name.app`.
pub(super) fn make(parts: &Parts, directory: &Path) -> Result<PathBuf> {
    let app = parts.definition.app.as_ref();
    let id = app
        .and_then(|app| app.id.as_deref())
        .ok_or("app.id: an app for macOS needs one, such as \"com.example.notes\"")?;
    let whole = directory.join(format!("{}.app", parts.name));
    empty(&whole)?;
    let contents = whole.join("Contents");
    let resources = contents.join("Resources");
    create(&resources)?;
    let executable = parts.executable.file_name().unwrap_or_default();
    copy(parts.executable, &contents.join("MacOS").join(executable))?;
    copy_assets(parts, &resources)?;
    let frameworks = contents.join("Frameworks");
    let libraries = &parts.definition.bundle.libraries;
    let libraries = libraries::bundle(libraries, parts.target, &frameworks)?;

    let executable = executable.to_string_lossy();
    let mut values = vec![
        ("CFBundleDisplayName", parts.name),
        ("CFBundleExecutable", &executable),
        ("CFBundleIdentifier", id),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", parts.name),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", &parts.package.version),
        ("CFBundleVersion", &parts.package.version),
        ("LSMinimumSystemVersion", OLDEST),
        ("NSPrincipalClass", "NSApplication"),
    ];
    if let Some(icon) = app.and_then(|app| app.icon.as_deref()) {
        values.extend(add_icon(icon, &resources, parts.work)?);
    }
    let languages = crate::languages(parts.definition)?;
    let plist = contents.join("Info.plist");
    at(
        &plist,
        std::fs::write(&plist, information(&values, &languages)),
    )?;
    sign::app(&whole, &libraries, parts)?;
    Ok(whole)
}

/// Returns what tells of the icon.
fn add_icon(
    icon: &Path,
    resources: &Path,
    work: &Path,
) -> Result<Vec<(&'static str, &'static str)>> {
    let file = ("CFBundleIconFile", "AppIcon");
    if icon.extension().is_some_and(|e| e == "icon") {
        // It goes by the name of the file.
        let named = work.join("AppIcon.icon");
        run(Command::new("cp").arg("-R").arg(icon).arg(&named))?;
        compile(&named, resources, work)?;
        Ok(vec![file, ("CFBundleIconName", "AppIcon")])
    } else {
        let to = resources.join("AppIcon.icns");
        at(&to, std::fs::write(&to, Art::load(icon)?.macos()?))?;
        Ok(vec![file])
    }
}

/// Makes what the system reads of an icon of Icon Composer, and an `.icns` for older ones.
fn compile(icon: &Path, resources: &Path, work: &Path) -> Result<()> {
    let mut command = xcode("actool");
    command
        .arg(icon)
        .arg("--compile")
        .arg(resources)
        .args(["--app-icon", "AppIcon", "--platform", "macosx"])
        .args(["--minimum-deployment-target", OLDEST])
        .arg("--output-partial-info-plist")
        .arg(work.join("icon.plist"));
    let told = run(&mut command).map_err(|e| format!("app.icon: this takes Xcode 26: {e}"))?;
    if resources.join("Assets.car").is_file() {
        Ok(())
    } else {
        Err(format!("app.icon: actool made nothing of it:\n{told}"))
    }
}

/// A tool of the Xcode that is chosen on this system.
pub(super) fn xcode(tool: &str) -> Command {
    let mut command = Command::new("/usr/bin/xcrun");
    // Development shells set these to an SDK that has no such tools.
    command.env_remove("DEVELOPER_DIR").env_remove("SDKROOT");
    command.arg(tool);
    command
}

fn information(values: &[(&str, &str)], languages: &[&str]) -> String {
    let escaped = |text: &str| {
        let text = text.replace('&', "&amp;");
        text.replace('<', "&lt;").replace('>', "&gt;")
    };
    let mut plist = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    for (key, value) in values {
        let _ = writeln!(
            plist,
            "\t<key>{key}</key>\n\t<string>{}</string>",
            escaped(value)
        );
    }
    plist.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n");
    // For what the system adds to menus to be in the language of the app.
    if let Some(first) = languages.first() {
        let _ = writeln!(
            plist,
            "\t<key>CFBundleDevelopmentRegion</key>\n\t<string>{first}</string>\n\
             \t<key>CFBundleLocalizations</key>\n\t<array>"
        );
        for language in languages {
            let _ = writeln!(plist, "\t\t<string>{language}</string>");
        }
        plist.push_str("\t</array>\n");
    }
    plist.push_str("</dict>\n</plist>\n");
    plist
}
