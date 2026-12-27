/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_media_interposer::Surface;
use lorius_media_interposer::os::windows::SurfaceExt;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DESC,
    D3D11_QUERY_EVENT, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

use super::check::{Result, STAMP_LEN};

/// The pixels the stamp takes, of 4 bytes each.
const STAMP: D3D11_BOX = D3D11_BOX {
    left: 0,
    top: 0,
    front: 0,
    right: STAMP_LEN as u32 / 4,
    bottom: 1,
    back: 1,
};

pub fn now_ns() -> u64 {
    let (mut count, mut frequency) = (0, 1);
    unsafe {
        let _ = QueryPerformanceCounter(&mut count);
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    (count as u128 * 1_000_000_000 / frequency as u128) as u64
}

fn device_of(texture: &ID3D11Texture2D) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let device = unsafe { texture.GetDevice() }?;
    let context = unsafe { device.GetImmediateContext() }?;
    Ok((device, context))
}

pub fn write_stamp(surface: &Surface, stamp: &[u8; STAMP_LEN]) -> Result<()> {
    let texture = &surface.textures()[0];
    let (device, context) = device_of(texture)?;
    let row = STAMP_LEN as u32;
    let data = stamp.as_ptr().cast();
    unsafe { context.UpdateSubresource(texture, 0, Some(&STAMP), data, row, 0) };
    let descriptor = D3D11_QUERY_DESC {
        Query: D3D11_QUERY_EVENT,
        MiscFlags: 0,
    };
    let mut query = None;
    unsafe { device.CreateQuery(&descriptor, Some(&mut query)) }?;
    let query = query.ok_or("no query was made")?;
    unsafe { context.End(&query) };
    let mut done = 0i32;
    while done == 0 {
        unsafe { context.GetData(&query, Some((&raw mut done).cast()), 4, 0) }?;
        std::thread::yield_now();
    }
    Ok(())
}

pub fn read_stamp(surface: &Surface) -> Result<[u8; STAMP_LEN]> {
    let texture = &surface.textures()[0];
    let (device, context) = device_of(texture)?;
    let mut descriptor = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut descriptor) };
    let descriptor = D3D11_TEXTURE2D_DESC {
        Width: STAMP.right,
        Height: STAMP.bottom,
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
        ..descriptor
    };
    let mut readable = None;
    unsafe { device.CreateTexture2D(&descriptor, None, Some(&mut readable)) }?;
    let readable = readable.ok_or("no texture was made")?;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe {
        context.CopySubresourceRegion(&readable, 0, 0, 0, 0, texture, 0, Some(&STAMP));
        context.Map(&readable, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let stamp = mapped.pData.cast::<[u8; STAMP_LEN]>().read_unaligned();
        context.Unmap(&readable, 0);
        Ok(stamp)
    }
}
