/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! ImageIO decodes what the system knows, turned as the file says and in sRGB.

use std::ffi::c_void;

use lorius_gfx::Alpha;
use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_image_io::{
    CGImageSource, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight,
    kCGImagePropertyPixelWidth, kCGImageSourceCreateThumbnailFromImageAlways,
    kCGImageSourceThumbnailMaxPixelSize,
};

use super::Extent;
use super::decode::{Decoder, Encoded, Picture};
use super::pixels::{Orientation, PixelFormat, Pixels, Plane, skipped};

pub(super) struct System;

impl Decoder for System {
    fn accepts(&self, _: &Encoded) -> bool {
        true
    }

    fn open(&self, encoded: Encoded) -> Result<Box<dyn Picture>, String> {
        let source = source(&encoded)?;
        let first = unsafe { source.primary_image_index() };
        let properties = unsafe { source.properties_at_index(first, None) };
        let properties = properties.ok_or("the system does not know this format")?;
        let number = |key: &CFString| {
            // SAFETY: the keys are strings, and the values objects.
            let properties = unsafe { properties.cast_unchecked::<CFString, CFType>() };
            let value = properties.get(key)?;
            value.downcast_ref::<CFNumber>()?.as_i64()
        };
        let (width, height, orientation) = unsafe {
            (
                number(kCGImagePropertyPixelWidth),
                number(kCGImagePropertyPixelHeight),
                number(kCGImagePropertyOrientation),
            )
        };
        let side = |side: Option<i64>| {
            side.and_then(|side| u32::try_from(side).ok())
                .filter(|&side| side > 0)
                .ok_or("a picture without a size")
        };
        let orientation = orientation
            .and_then(|value| Orientation::new(value.try_into().ok()?))
            .unwrap_or(Orientation::AS_IS);
        Ok(Box::new(File {
            encoded,
            stored: (side(width)?, side(height)?),
            orientation,
        }))
    }
}

fn source(encoded: &Encoded) -> Result<CFRetained<CGImageSource>, String> {
    let data = CFData::from_bytes(encoded.data());
    let source = unsafe { CGImageSource::with_data(&data, None) };
    let source = source.filter(|source| unsafe { source.count() } > 0);
    source.ok_or_else(|| "the system does not know this format".into())
}

// The source of ImageIO cannot go to another thread, so it is made each time.
struct File {
    encoded: Encoded,
    /// As in the file, before it is turned.
    stored: Extent,
    orientation: Orientation,
}

impl Picture for File {
    fn size(&self) -> Extent {
        self.orientation.turned(self.stored)
    }

    fn draw(&mut self, wanted: Extent) -> Result<Pixels, String> {
        let source = source(&self.encoded)?;
        let longest = self.stored.0.max(self.stored.1);
        let skip = skipped(self.stored, self.orientation.turned(wanted));
        let longest = longest.div_ceil(1 << skip);
        // ImageIO can turn it too, but garbles pictures of a few pixels as it mirrors them.
        let options = unsafe {
            CFDictionary::<CFString, CFType>::from_slices(
                &[
                    kCGImageSourceCreateThumbnailFromImageAlways,
                    kCGImageSourceThumbnailMaxPixelSize,
                ],
                &[CFBoolean::new(true), &CFNumber::new_i64(longest.into())],
            )
        };
        let image = unsafe {
            source.thumbnail_at_index(source.primary_image_index(), Some(options.as_opaque()))
        };
        let image = image.ok_or("the system cannot decode it")?;
        pixels_of(&image, self.orientation)
    }
}

fn pixels_of(image: &CGImage, orientation: Orientation) -> Result<Pixels, String> {
    let (width, height) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let mut data = vec![0u8; width * height * 4];
    let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or("no sRGB")?;
    let context = unsafe {
        CGBitmapContextCreate(
            data.as_mut_ptr().cast::<c_void>(),
            width,
            height,
            8,
            width * 4,
            Some(&srgb),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }
    .ok_or("no memory to decode it into")?;
    let all = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as f64, height as f64),
    );
    CGContext::draw_image(Some(&context), all, Some(image));
    drop(context);
    let size = (width as u32, height as u32);
    let (width, height) = orientation.turned(size);
    Ok(Pixels {
        format: PixelFormat::Rgba8,
        alpha: Alpha::Premultiplied,
        width,
        height,
        planes: vec![Plane {
            data: orientation.turn(data, size),
            bytes_per_row: width as usize * 4,
        }],
    })
}
