/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! WIC decodes what the system knows, turned as the file says and in sRGB.

use lorius_gfx::Alpha;
use lorius_gfx::gpu::level_size;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{Interface, Result as WinResult, w};

use super::Extent;
use super::decode::{Decoder, Encoded, Picture};
use super::pixels::{Orientation, PixelFormat, Pixels, Plane, skipped};

/// Of the EXIF color space.
const SRGB: u32 = 1;

thread_local! {
    static FACTORY: WinResult<IWICImagingFactory> = {
        // It fails where the thread is set up another way already, which does as well.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
    };
}

fn factory() -> WinResult<IWICImagingFactory> {
    FACTORY.with(Clone::clone)
}

pub(super) struct System;

impl Decoder for System {
    fn accepts(&self, _: &Encoded) -> bool {
        true
    }

    fn open(&self, encoded: Encoded) -> Result<Box<dyn Picture>, String> {
        let known = with_first_frame(&encoded, |_, frame| {
            let (mut width, mut height) = (0, 0);
            unsafe { frame.GetSize(&mut width, &mut height)? };
            Ok(((width, height), orientation(frame)))
        });
        let (stored, orientation) = known.map_err(|e| e.to_string())?;
        Ok(Box::new(File {
            encoded,
            stored,
            orientation,
        }))
    }
}

/// The frame reads from the data only as it is used.
fn with_first_frame<R>(
    encoded: &Encoded,
    read: impl FnOnce(&IWICImagingFactory, &IWICBitmapFrameDecode) -> WinResult<R>,
) -> WinResult<R> {
    let factory = factory()?;
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(encoded.data())?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        read(&factory, &decoder.GetFrame(0)?)
    }
}

fn orientation(frame: &IWICBitmapFrameDecode) -> Orientation {
    let mut value = PROPVARIANT::default();
    let found = unsafe {
        frame
            .GetMetadataQueryReader()
            .and_then(|reader| reader.GetMetadataByName(w!("System.Photo.Orientation"), &mut value))
    };
    let value = found.and_then(|()| u16::try_from(&value)).ok();
    value
        .and_then(Orientation::new)
        .unwrap_or(Orientation::AS_IS)
}

// What WIC makes cannot go to another thread, so it is made each time.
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
        let skip = skipped(self.stored, self.orientation.turned(wanted));
        let decoded = with_first_frame(&self.encoded, |factory, frame| {
            let source: IWICBitmapSource = frame.cast()?;
            let small = level_size(self.stored.0, self.stored.1, skip);
            // Some formats of pixels cannot be scaled. They are shrunk later.
            let scaled = (skip > 0).then(|| scaled(factory, &source, small));
            let (source, size) = match scaled {
                Some(Ok(scaled)) => (scaled, small),
                _ => (source, self.stored),
            };
            let profile = profile(factory, frame);
            Ok((rgba(factory, &source, size, profile.as_ref())?, size))
        });
        let (data, size) = decoded.map_err(|e| e.to_string())?;
        let (width, height) = self.orientation.turned(size);
        Ok(Pixels {
            format: PixelFormat::Bgra8,
            alpha: Alpha::Straight,
            width,
            height,
            planes: vec![Plane {
                data: self.orientation.turn(data, size),
                bytes_per_row: width as usize * 4,
            }],
        })
    }
}

fn scaled(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    (width, height): Extent,
) -> WinResult<IWICBitmapSource> {
    unsafe {
        let scaler = factory.CreateBitmapScaler()?;
        scaler.Initialize(source, width, height, WICBitmapInterpolationModeFant)?;
        scaler.cast()
    }
}

/// The color space of the frame, unless it is sRGB or not said.
fn profile(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
) -> Option<IWICColorContext> {
    unsafe {
        let mut count = 0;
        frame.GetColorContexts(&mut [], &mut count).ok()?;
        let contexts = (0..count).map(|_| factory.CreateColorContext());
        let mut contexts: Vec<_> = contexts.map(Result::ok).collect();
        frame.GetColorContexts(&mut contexts, &mut count).ok()?;
        let mut contexts = contexts.into_iter().flatten();
        let first = contexts.next()?;
        let is_srgb = first.GetType() == Ok(WICColorContextExifColorSpace)
            && first.GetExifColorSpace() == Ok(SRGB);
        (!is_srgb).then_some(first)
    }
}

/// The pixels of `source` as BGRA in sRGB.
fn rgba(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    (width, height): Extent,
    profile: Option<&IWICColorContext>,
) -> WinResult<Vec<u8>> {
    let mut data = vec![0; width as usize * height as usize * 4];
    let plain = || unsafe { WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, source) };
    let converted = profile.map(|profile| {
        in_srgb(factory, source, profile).or_else(|_| in_srgb(factory, &plain()?, profile))
    });
    let converted = match converted {
        Some(Ok(converted)) => converted,
        Some(Err(e)) => {
            eprintln!("[lorius] the color profile of an image: {e}");
            plain()?
        }
        None => plain()?,
    };
    unsafe { converted.CopyPixels(std::ptr::null(), width * 4, &mut data)? };
    Ok(data)
}

fn in_srgb(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    profile: &IWICColorContext,
) -> WinResult<IWICBitmapSource> {
    unsafe {
        let srgb = factory.CreateColorContext()?;
        srgb.InitializeFromExifColorSpace(SRGB)?;
        let transform = factory.CreateColorTransformer()?;
        transform.Initialize(source, profile, &srgb, &GUID_WICPixelFormat32bppBGRA)?;
        transform.cast()
    }
}

/// `pixels` of 4 channels, the first three RGB, from the color space of the ICC `profile`.
pub(super) fn to_srgb(
    pixels: &[u8],
    (width, height): Extent,
    profile: &[u8],
) -> WinResult<Vec<u8>> {
    let factory = factory()?;
    let context = unsafe {
        let context = factory.CreateColorContext()?;
        context.InitializeFromMemory(profile)?;
        context
    };
    let source = unsafe {
        factory.CreateBitmapFromMemory(
            width,
            height,
            &GUID_WICPixelFormat32bppRGBA,
            width * 4,
            pixels,
        )?
    };
    let mut data = rgba(&factory, &source.cast()?, (width, height), Some(&context))?;
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Ok(data)
}
