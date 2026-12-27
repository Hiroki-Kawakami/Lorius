/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::os::windows::io::AsRawHandle;

use lorius_media_interposer::os::windows::{InstanceExt, SurfaceExt};
use lorius_media_interposer::{PixelFormat, Storage, Surface};
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11Device1, ID3D11DeviceContext,
    ID3D11Texture2D,
};
use windows::core::Interface;

use super::common::*;
use super::{format, packed, video_flow, write_surface};

fn device(kind: D3D_DRIVER_TYPE) -> windows::core::Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    }?;
    Ok(device.unwrap())
}

fn device_of(texture: &ID3D11Texture2D) -> (ID3D11Device, ID3D11DeviceContext) {
    let device = unsafe { texture.GetDevice() }.unwrap();
    let context = unsafe { device.GetImmediateContext() }.unwrap();
    (device, context)
}

/// For each texture, where it starts in host memory, its bytes per row and its rows.
fn layouts(surface: &Surface) -> Vec<(usize, usize, usize)> {
    let format = surface.format();
    let planes = format.planes();
    if surface.textures().len() == 1 {
        let row = planes[0].bytes_per_row();
        return vec![(0, row, format.size() / row)];
    }
    let planes = planes.iter();
    planes
        .map(|plane| (plane.offset, plane.bytes_per_row(), plane.height as usize))
        .collect()
}

fn texture_bytes(texture: &ID3D11Texture2D, row: usize, rows: usize) -> Vec<u8> {
    let (device, context) = device_of(texture);
    let mut descriptor = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut descriptor) };
    let descriptor = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
        ..descriptor
    };
    let mut readable = None;
    unsafe { device.CreateTexture2D(&descriptor, None, Some(&mut readable)) }.unwrap();
    let readable = readable.unwrap();
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        context.CopyResource(&readable, texture);
        context
            .Map(&readable, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .unwrap();
    }
    let base = mapped.pData.cast::<u8>().cast_const();
    let mut bytes = Vec::new();
    for y in 0..rows {
        let start = unsafe { base.add(y * mapped.RowPitch as usize) };
        bytes.extend_from_slice(unsafe { std::slice::from_raw_parts(start, row) });
    }
    unsafe { context.Unmap(&readable, 0) };
    bytes
}

pub fn surface_bytes(surface: &Surface) -> Vec<u8> {
    let textures = surface.textures().iter().zip(layouts(surface));
    textures
        .flat_map(|(texture, (_, row, rows))| texture_bytes(texture, row, rows))
        .collect()
}

pub fn fill(surface: &Surface, image: &[u8]) {
    let (device, context) = device_of(&surface.textures()[0]);
    for (texture, (offset, row, rows)) in surface.textures().iter().zip(layouts(surface)) {
        let bytes = &image[offset..offset + row * rows];
        let data = bytes.as_ptr().cast();
        unsafe { context.UpdateSubresource(texture, 0, None, data, row as u32, 0) };
    }
    let descriptor = D3D11_QUERY_DESC {
        Query: D3D11_QUERY_EVENT,
        MiscFlags: 0,
    };
    let mut query = None;
    unsafe { device.CreateQuery(&descriptor, Some(&mut query)) }.unwrap();
    let query = query.unwrap();
    unsafe { context.End(&query) };
    let mut done = 0i32;
    while done == 0 {
        unsafe { context.GetData(&query, Some((&raw mut done).cast()), 4, 0) }.unwrap();
    }
}

#[test]
fn surfaces_are_of_the_device_given() {
    let device = device(D3D_DRIVER_TYPE_WARP).unwrap();
    for storage in [Storage::Gpu, Storage::Host] {
        let format = format(16, 8, PixelFormat::Nv12);
        let d = video_flow(format, storage);
        let domain = TempDomain::new();
        let instance = domain.instance().with_device(&device).unwrap();
        let (writer, _) = instance.create_flow_writer(&d).unwrap();
        let reader = instance.create_flow_reader(&d.id).unwrap();
        if storage == Storage::Gpu {
            write_surface(&writer, 0);
        } else {
            let mut grain = writer.open_grain(0).unwrap();
            grain.payload_mut().copy_from_slice(&packed(0, &format));
            grain.commit();
        }
        let grain = reader.get_grain(0, SECOND).unwrap();
        let surface = grain.surface().unwrap();
        for texture in surface.textures() {
            assert!(device_of(texture).0 == device);
        }
        assert_eq!(surface_bytes(surface), packed(0, &format));
    }
}

#[test]
fn grains_on_another_gpu_are_copied() {
    let Ok(ours) = device(D3D_DRIVER_TYPE_HARDWARE) else {
        eprintln!("skipped: there is no GPU");
        return;
    };
    let theirs = device(D3D_DRIVER_TYPE_WARP).unwrap();
    for pixel_format in super::PIXEL_FORMATS {
        let format = format(64, 16, pixel_format);
        let d = video_flow(format, Storage::Gpu);
        let domain = TempDomain::new();
        let writing = domain.instance().with_device(&theirs).unwrap();
        let reading = domain.instance().with_device(&ours).unwrap();
        let (writer, _) = writing.create_flow_writer(&d).unwrap();
        let reader = reading.create_flow_reader(&d.id).unwrap();
        for index in 0..5 {
            write_surface(&writer, index);
            let grain = reader.get_grain(index, SECOND).unwrap();
            let expected = packed(index, &format);
            assert_eq!(grain.payload().unwrap(), expected, "{format:?}");
            let surface = grain.surface().unwrap();
            assert!(device_of(&surface.textures()[0]).0 == ours);
            assert_eq!(surface_bytes(surface), expected, "{format:?}");
        }
    }
}

#[test]
fn other_devices_open_the_shared_handles() {
    for storage in [Storage::Gpu, Storage::Host] {
        for pixel_format in [PixelFormat::Rgba8, PixelFormat::P010, PixelFormat::P210] {
            let format = format(16, 8, pixel_format);
            let d = video_flow(format, storage);
            let (_domain, _instance, writer, reader) = open(&d);
            if storage == Storage::Gpu {
                write_surface(&writer, 0);
            } else {
                let mut grain = writer.open_grain(0).unwrap();
                grain.payload_mut().copy_from_slice(&packed(0, &format));
                grain.commit();
            }
            let grain = reader.get_grain(0, SECOND).unwrap();
            let surface = grain.surface().unwrap();
            let other = device(D3D_DRIVER_TYPE_HARDWARE)
                .or_else(|_| device(D3D_DRIVER_TYPE_WARP))
                .unwrap();
            let other: ID3D11Device1 = other.cast().unwrap();
            let mut bytes = Vec::new();
            let handles = surface.shared_handles().unwrap();
            assert_eq!(handles.len(), surface.textures().len());
            for (handle, (_, row, rows)) in handles.iter().zip(layouts(surface)) {
                let handle = HANDLE(handle.as_raw_handle());
                let texture: ID3D11Texture2D =
                    unsafe { other.OpenSharedResource1(handle) }.unwrap();
                bytes.extend(texture_bytes(&texture, row, rows));
            }
            assert_eq!(bytes, packed(0, &format), "{format:?} {storage:?}");
        }
    }
}
