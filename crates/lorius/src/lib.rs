/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The entry to Lorius: re-exports its crates.

#[cfg(feature = "audio")]
pub use lorius_audio as audio;
pub use lorius_gfx as gfx;
#[cfg(feature = "kit")]
pub use lorius_kit as kit;
#[cfg(all(feature = "media-interposer", any(target_os = "macos", windows)))]
pub use lorius_media_interposer as media_interposer;
pub use lorius_ui as ui;
pub use lorius_ui::*;

/// Adds the module `assets`, which `lorius_build::build()` makes in the build script. See
/// `docs/assets.md`.
#[macro_export]
macro_rules! assets {
    () => {
        #[allow(clippy::all, dead_code, unused_imports, unused_variables)]
        pub(crate) mod assets {
            use $crate as lorius;
            include!(concat!(env!("OUT_DIR"), "/assets.rs"));
        }
    };
}
