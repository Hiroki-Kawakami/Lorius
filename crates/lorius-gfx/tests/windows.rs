/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(windows)]

use lorius_gfx::os::windows::DeviceExt;
use lorius_gfx::{Canvas, Color, Device, Rect, Renderer, Shape, TextureFormat};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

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
