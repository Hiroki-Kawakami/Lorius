/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(windows)]

use lorius_gfx::os::windows::DeviceExt;
use lorius_gfx::{Canvas, Color, Device, Rect, Renderer, Shape, TextureFormat};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_RESOURCE_MISC_FLAG,
    D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX,
    D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_FORMAT_P010, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{DXGI_SHARED_RESOURCE_READ, IDXGIResource1};
use windows::core::{Interface, PCWSTR};

/// A texture of `device` for others to open by the handle.
fn shared_texture(device: &Device, flags: D3D11_RESOURCE_MISC_FLAG) -> (ID3D11Texture2D, HANDLE) {
    let descriptor = D3D11_TEXTURE2D_DESC {
        Width: 4,
        Height: 2,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        MiscFlags: (flags.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32,
        ..D3D11_TEXTURE2D_DESC::default()
    };
    let mut texture = None;
    unsafe {
        let made = device
            .d3d11()
            .CreateTexture2D(&descriptor, None, Some(&mut texture));
        made.unwrap();
        let texture = texture.unwrap();
        let resource: IDXGIResource1 = texture.cast().unwrap();
        let access = DXGI_SHARED_RESOURCE_READ.0;
        let handle = resource.CreateSharedHandle(None, access, PCWSTR::null());
        (texture, handle.unwrap())
    }
}

#[test]
fn takes_what_another_device_drew() {
    let (device, other) = (Device::new().unwrap(), Device::new().unwrap());
    let (texture, handle) = shared_texture(&other, D3D11_RESOURCE_MISC_SHARED);
    let target = other.texture_from_d3d11(&texture).unwrap();
    let mut commands = other.commands().unwrap();
    Renderer::new(&other)
        .unwrap()
        .draw(
            &mut commands,
            &target,
            Some(Color::rgb(0x3a6fb5)),
            &Canvas::new(1.0),
        )
        .unwrap();
    commands.commit_and_wait().unwrap();

    let taken = device.texture_from_shared_handle(handle).unwrap();
    unsafe { CloseHandle(handle) }.unwrap();
    assert_eq!((taken.width(), taken.height()), (4, 2));
    assert_eq!(taken.read(), [0xb5, 0x6f, 0x3a, 255].repeat(8));
}

#[test]
fn luma_and_chroma_of_one_texture_are_textures() {
    let device = Device::new().unwrap();
    for (format, luma, chroma, bytes) in [
        (DXGI_FORMAT_NV12, TextureFormat::R8, TextureFormat::Rg8, 1),
        (DXGI_FORMAT_P010, TextureFormat::R16, TextureFormat::Rg16, 2),
    ] {
        let descriptor = D3D11_TEXTURE2D_DESC {
            Width: 4,
            Height: 2,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..D3D11_TEXTURE2D_DESC::default()
        };
        let row = 4 * bytes;
        let pixels: Vec<u8> = (1..).take(row * 3).collect();
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: row as u32,
            ..D3D11_SUBRESOURCE_DATA::default()
        };
        let mut texture = None;
        unsafe {
            device
                .d3d11()
                .CreateTexture2D(&descriptor, Some(&data), Some(&mut texture))
        }
        .unwrap();
        let texture = texture.unwrap();
        let plane = |plane, format| device.texture_from_d3d11_plane(&texture, plane, format);
        let (luma, chroma) = (plane(0, luma).unwrap(), plane(1, chroma).unwrap());
        assert_eq!((luma.width(), luma.height()), (4, 2));
        assert_eq!((chroma.width(), chroma.height()), (2, 1));
        assert_eq!(luma.read(), pixels[..row * 2]);
        assert_eq!(chroma.read(), pixels[row * 2..]);
    }
}

#[test]
fn a_keyed_mutex_is_refused() {
    let (device, other) = (Device::new().unwrap(), Device::new().unwrap());
    let (_texture, handle) = shared_texture(&other, D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX);
    assert!(device.texture_from_shared_handle(handle).is_err());
    unsafe { CloseHandle(handle) }.unwrap();
}

#[test]
fn draws_into_a_texture_of_direct3d() {
    let device = Device::new().unwrap();
    let descriptor = D3D11_TEXTURE2D_DESC {
        Width: 30,
        Height: 20,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..D3D11_TEXTURE2D_DESC::default()
    };
    let mut texture = None;
    unsafe {
        device
            .d3d11()
            .CreateTexture2D(&descriptor, None, Some(&mut texture))
    }
    .unwrap();
    let target = device.texture_from_d3d11(&texture.unwrap()).unwrap();
    assert_eq!((target.width(), target.height()), (30, 20));
    assert_eq!(target.format(), TextureFormat::Target);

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

    let pixels = target.read();
    let at = |x: usize, y: usize| &pixels[(y * 30 + x) * 4..][..4];
    assert_eq!(at(15, 10), [0xb5, 0x6f, 0x3a, 255]);
    assert_eq!(at(5, 10), [0, 0, 0, 255]);
}
