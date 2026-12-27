/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Puts pictures on a window as the contents of a `CALayer`: IOSurfaces the GPU draws into and
//! the window server reads. Unlike a `CAMetalLayer`, whose drawables show up to a frame later,
//! the contents change in the same transaction as the layers around them.

use lorius_gfx::os::macos::DeviceExt;
use lorius_gfx::{Device, Error, Result, Texture, TextureFormat};
use objc2::rc::Retained;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_io_surface::{
    IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceColorSpace, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityResize, kCAGravityTopLeft};

use super::{WINDOWS, on_main};
use crate::platform::{Frame, WindowId};

/// One shows, one waits for the window server to let go of it, and one is drawn.
const BUFFERS: usize = 3;

struct Buffer {
    surface: CFRetained<IOSurfaceRef>,
    texture: Texture,
    /// Of the picture it is for.
    number: u64,
    /// The number of the picture it holds, as [`Frame::number`] has it.
    holds: u64,
    /// The GPU is not done with it.
    drawing: bool,
}

pub(super) struct Stage {
    pub(super) layer: Retained<CALayer>,
    buffers: Vec<Buffer>,
    last: u64,
    shown: u64,
}

impl Stage {
    pub(super) fn new(opaque: bool) -> Self {
        let layer = CALayer::new();
        layer.setOpaque(opaque);
        // A picture of the old size shows unscaled until the new one comes.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        Self {
            layer,
            buffers: Vec::new(),
            last: 0,
            shown: 0,
        }
    }

    /// Whether pictures fill the layer whatever its size.
    pub(super) fn stretch(&self, on: bool) {
        let gravity = unsafe {
            if on {
                kCAGravityResize
            } else {
                kCAGravityTopLeft
            }
        };
        self.layer.setContentsGravity(gravity);
    }

    /// Returns false when every buffer is in use.
    pub(super) fn draw(
        &mut self,
        window: WindowId,
        (width, height): (u32, u32),
        device: &Device,
        frame: Frame,
    ) -> Result<bool> {
        let fits =
            |buffer: &Buffer| (buffer.texture.width(), buffer.texture.height()) == (width, height);
        self.buffers.retain(fits);
        let shown = self.shown;
        let free = |buffer: &Buffer| {
            !buffer.drawing && buffer.number != shown && !buffer.surface.is_in_use()
        };
        let at = match self.buffers.iter().position(free) {
            Some(at) => at,
            None if self.buffers.len() < BUFFERS => {
                let surface = surface(width, height)?;
                let texture = device.texture_from_io_surface(&surface, TextureFormat::Target)?;
                self.buffers.push(Buffer {
                    surface,
                    texture,
                    number: 0,
                    holds: 0,
                    drawing: false,
                });
                self.buffers.len() - 1
            }
            None => return Ok(false),
        };
        self.last += 1;
        let number = self.last;
        let buffer = &mut self.buffers[at];
        buffer.number = number;
        let mut commands = device.commands()?;
        let held = std::mem::take(&mut buffer.holds);
        (frame.record)(&mut commands, &buffer.texture, held)?;
        let finished = frame.finished;
        if frame.with_window {
            let done = commands.commit_and_wait();
            finished();
            done?;
            buffer.holds = frame.number;
            self.show(number);
        } else {
            buffer.holds = frame.number;
            buffer.drawing = true;
            commands.commit_then(move |done| {
                finished();
                if let Err(e) = &done {
                    eprintln!("[lorius] draw: {e}");
                }
                let drawn = done.is_ok();
                on_main(move |_| {
                    WINDOWS.with_borrow_mut(|windows| {
                        if let Some(open) = windows.get_mut(&window) {
                            open.stage.finish(number, drawn);
                        }
                    });
                });
            });
        }
        Ok(true)
    }

    fn finish(&mut self, number: u64, drawn: bool) {
        let buffer = self.buffers.iter_mut().find(|b| b.number == number);
        if let Some(buffer) = buffer {
            buffer.drawing = false;
            if !drawn {
                buffer.holds = 0;
            } else if number > self.shown {
                self.show(number);
            }
        }
    }

    fn show(&mut self, number: u64) {
        if let Some(buffer) = self.buffers.iter().find(|b| b.number == number) {
            CATransaction::begin();
            CATransaction::setDisableActions(true);
            // IOSurfaceRef and the IOSurface class are the same objects.
            unsafe { self.layer.setContents(Some((*buffer.surface).as_ref())) };
            CATransaction::commit();
            self.shown = number;
        }
    }
}

fn surface(width: u32, height: u32) -> Result<CFRetained<IOSurfaceRef>> {
    let format = u32::from_be_bytes(*b"BGRA");
    let values = [width, height, 4, format].map(|value| CFNumber::new_i64(value.into()));
    let values: Vec<&CFType> = values.iter().map(|v| v.as_ref()).collect();
    let keys: [&CFString; 4] = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfacePixelFormat,
        ]
    };
    let properties = CFDictionary::<CFString, CFType>::from_slices(&keys, &values);
    let surface = unsafe { IOSurfaceRef::new(properties.as_opaque()) }
        .ok_or_else(|| Error::Failed(format!("{width}x{height} IOSurface failed")))?;
    // Untagged, colors would be taken for those of the display.
    let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    if let Some(srgb) = srgb.and_then(|space| space.property_list()) {
        unsafe { surface.set_value(kIOSurfaceColorSpace, &srgb) };
    }
    Ok(surface)
}
