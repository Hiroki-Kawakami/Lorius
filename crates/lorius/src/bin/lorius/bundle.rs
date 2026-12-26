/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Puts an app together for others to use. See `docs/assets.md`.

use std::process::ExitCode;

use lorius_build::Format;
use lorius_build::bundle::{Options, bundle};

pub(crate) const USAGE: &str = "  \
  bundle                     build the app here for others to use, as its lorius.ncl says
    --format FORMAT          app, folder or single, in place of those there; also many times
    -p, --package NAME       where many packages have a lorius.ncl
    --bin NAME               where the package has many executables
    --features FEATURES      as for cargo
    --target TRIPLE          as for cargo
    --debug                  without optimizations
    --zip                    also make an archive of each
    --sign CERTIFICATE       by its name in the keychain, for macOS
    --notarize PROFILE       by what `notarytool store-credentials` keeps, for macOS";

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            let value = args.next().cloned();
            value.ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--format" => {
                let name = value()?;
                let format = Format::named(&name);
                let format = format.ok_or_else(|| format!("there is no format {name}"))?;
                options.formats.push(format);
            }
            "-p" | "--package" => options.package = Some(value()?),
            "--bin" => options.bin = Some(value()?),
            "--features" => options.features.push(value()?),
            "--target" => options.target = Some(value()?),
            "--debug" => options.debug = true,
            "--zip" => options.zip = true,
            "--sign" => options.sign = Some(value()?),
            "--notarize" => options.notarize = Some(value()?),
            _ => return Err(format!("there is no option {arg}")),
        }
    }
    Ok(options)
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let options = match parse(args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("lorius: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match bundle(&options) {
        Ok(made) => {
            for path in made {
                println!("{}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("lorius: {e}");
            ExitCode::FAILURE
        }
    }
}
