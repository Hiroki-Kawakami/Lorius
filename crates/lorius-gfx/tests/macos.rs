/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(target_os = "macos")]

use lorius_gfx::os::macos::DeviceExt;
use lorius_gfx::{Canvas, Color, Device, Rect, Renderer, Shape, TextureFormat};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfacePlaneBytesPerElement, kIOSurfacePlaneHeight,
    kIOSurfacePlaneInfo, kIOSurfacePlaneWidth, kIOSurfaceWidth,
};

fn bgra_surface(width: i64, height: i64) -> CFRetained<IOSurfaceRef> {
    let format = i64::from(u32::from_be_bytes(*b"BGRA"));
    let values = [width, height, 4, format].map(CFNumber::new_i64);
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
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }.unwrap()
}

/// Of 5 by 3 pixels, with chroma half as wide and high.
fn nv12_surface() -> CFRetained<IOSurfaceRef> {
    let numbers = |values: [(&'static CFString, i64); 3]| {
        let numbers = values.map(|(_, value)| CFNumber::new_i64(value));
        let numbers: Vec<&CFType> = numbers.iter().map(|v| v.as_ref()).collect();
        CFDictionary::<CFString, CFType>::from_slices(&values.map(|(key, _)| key), &numbers)
    };
    let plane = |width, height, bytes| unsafe {
        numbers([
            (kIOSurfacePlaneWidth, width),
            (kIOSurfacePlaneHeight, height),
            (kIOSurfacePlaneBytesPerElement, bytes),
        ])
    };
    let planes = CFArray::from_retained_objects(&[plane(5, 3, 1), plane(3, 2, 2)]);
    let format = i64::from(u32::from_be_bytes(*b"420v"));
    let [width, height, format] = [5, 3, format].map(CFNumber::new_i64);
    let properties = unsafe {
        CFDictionary::<CFString, CFType>::from_slices(
            &[
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfacePixelFormat,
                kIOSurfacePlaneInfo,
            ],
            &[&width, &height, &format, planes.as_ref()],
        )
    };
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }.unwrap()
}

#[test]
fn planes_of_an_io_surface_are_textures() {
    let surface = nv12_surface();
    let device = Device::new().unwrap();
    for (plane, format, size) in [
        (0, TextureFormat::R8, (5, 3)),
        (1, TextureFormat::Rg8, (3, 2)),
    ] {
        let texture = device
            .texture_from_io_surface_plane(&surface, plane, format)
            .unwrap();
        assert_eq!((texture.width(), texture.height()), size);
        let row = size.0 as usize * (plane + 1);
        let bytes: Vec<u8> = (1..).take(row * size.1 as usize).collect();
        texture.write(0, 0, size.0, size.1, &bytes, row);
        let base = surface.base_address_of_plane(plane).cast::<u8>().as_ptr();
        let last = (size.1 as usize - 1) * surface.bytes_per_row_of_plane(plane) + row - 1;
        assert_eq!(unsafe { *base.add(last) }, bytes[bytes.len() - 1]);
    }
}

#[test]
fn draws_into_an_io_surface() {
    let surface = bgra_surface(30, 20);
    let device = Device::new().unwrap();
    let target = device
        .texture_from_io_surface(&surface, TextureFormat::Target)
        .unwrap();
    assert_eq!((target.width(), target.height()), (30, 20));

    let mut canvas = Canvas::new(1.0);
    canvas.shape(
        Rect::new(10.0, 5.0, 10.0, 10.0),
        &Shape {
            fill: Color::rgb(0x3a6fb5).into(),
            ..Shape::default()
        },
    );
    let mut commands = device.commands().unwrap();
    Renderer::new(&device)
        .unwrap()
        .draw(&mut commands, &target, Some(Color::rgb(0)), &canvas)
        .unwrap();
    commands.commit_and_wait().unwrap();

    let at = |x: usize, y: usize| unsafe {
        surface.lock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut());
        let base = surface.base_address().cast::<u8>().as_ptr();
        let pixel = base.add(y * surface.bytes_per_row() + x * 4);
        let pixel = pixel.cast::<[u8; 4]>().read_unaligned();
        surface.unlock(IOSurfaceLockOptions::ReadOnly, std::ptr::null_mut());
        pixel
    };
    assert_eq!(at(15, 10), [0xb5, 0x6f, 0x3a, 255]);
    assert_eq!(at(5, 10), [0, 0, 0, 255]);
}
