/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Prints the code for what Lorius says in English. See `tools/generate-strings.sh`.

const HEADER: &str = "/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What Lorius says, from `strings/en.ncl` of lorius-build.

use crate::core::language::lorius_string;
";

fn main() -> Result<(), String> {
    print!("{HEADER}{}", lorius_build::english()?);
    Ok(())
}
