/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use objc2_io_surface::IOSurfaceRef;

use crate::Surface;

pub trait SurfaceExt {
    /// Rows may be padded beyond the width.
    fn io_surface(&self) -> &IOSurfaceRef;
}

impl SurfaceExt for Surface {
    fn io_surface(&self) -> &IOSurfaceRef {
        self.inner.io_surface()
    }
}
