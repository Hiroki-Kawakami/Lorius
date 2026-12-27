/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Puts pictures on a window: a swap chain that DirectComposition shows over all of it.

use lorius_gfx::os::windows::DeviceExt;
use lorius_gfx::{Device, Error, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionTarget,
    IDCompositionVisual2,
};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_PRESENT_PARAMETERS,
    DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain2,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::{Error as OsError, IUnknown, Interface};

use crate::platform::Frame;

/// How long a picture that must show with its window waits for the one before it to show.
const TURN_MS: u32 = 100;
/// One shows, and one is drawn.
const BUFFERS: usize = 2;

fn failed(call: &str, e: &OsError) -> Error {
    Error::Failed(format!("{call}: {e}"))
}

struct Chain {
    device: Device,
    swap_chain: IDXGISwapChain2,
    /// Signaled when the system takes another picture.
    turn: HANDLE,
    size: (u32, u32),
    /// The number of the picture in each buffer, as [`Frame::number`] has it, or 0; the one to
    /// draw into comes first.
    holds: [u64; BUFFERS],
}

impl Chain {
    fn new(device: &Device, size: (u32, u32)) -> Result<Self> {
        let descriptor = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0,
            Height: size.1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFERS as u32,
            Scaling: DXGI_SCALING_STRETCH,
            // What a buffer holds is drawn over only where that changed.
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        let made = || -> windows::core::Result<_> {
            unsafe {
                let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
                let swap_chain =
                    factory.CreateSwapChainForComposition(device.d3d11(), &descriptor, None)?;
                let swap_chain: IDXGISwapChain2 = swap_chain.cast()?;
                swap_chain.SetMaximumFrameLatency(1)?;
                let turn = swap_chain.GetFrameLatencyWaitableObject();
                Ok((swap_chain, turn))
            }
        };
        let (swap_chain, turn) = made().map_err(|e| failed("making a swap chain", &e))?;
        Ok(Self {
            device: device.clone(),
            swap_chain,
            turn,
            size,
            holds: [0; BUFFERS],
        })
    }

    fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if self.size == size {
            return Ok(());
        }
        unsafe {
            // Views of the buffers go away for good only once the GPU gets to it.
            if let Ok(context) = self.device.d3d11().GetImmediateContext() {
                context.ClearState();
                context.Flush();
            }
            self.swap_chain.ResizeBuffers(
                0,
                size.0,
                size.1,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )
        }
        .map_err(|e| failed("ResizeBuffers", &e))?;
        self.size = size;
        self.holds = [0; BUFFERS];
        Ok(())
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.turn) };
    }
}

pub(super) struct Stage {
    composition: IDCompositionDesktopDevice,
    visual: IDCompositionVisual2,
    /// Shows the visual for as long as it lives.
    _target: IDCompositionTarget,
    chain: Option<Chain>,
}

impl Stage {
    pub(super) fn new(hwnd: HWND) -> Result<Self> {
        let made = || -> windows::core::Result<Self> {
            unsafe {
                let composition: IDCompositionDesktopDevice =
                    DCompositionCreateDevice2(None::<&IUnknown>)?;
                let target = composition.CreateTargetForHwnd(hwnd, true)?;
                let visual = composition.CreateVisual()?;
                target.SetRoot(&visual)?;
                composition.Commit()?;
                Ok(Self {
                    composition,
                    visual,
                    _target: target,
                    chain: None,
                })
            }
        };
        made().map_err(|e| failed("DirectComposition", &e))
    }

    /// Shows pictures at `scale`, from the top left.
    pub(super) fn set_scale(&mut self, scale: f32) -> Result<()> {
        let set = || -> windows::core::Result<()> {
            unsafe {
                let transform = self.composition.CreateScaleTransform()?;
                transform.SetScaleX2(scale)?;
                transform.SetScaleY2(scale)?;
                self.visual.SetTransform(&transform)?;
                self.composition.Commit()
            }
        };
        set().map_err(|e| failed("scaling a panel", &e))
    }

    /// Returns false when the picture before still waits to show.
    pub(super) fn draw(&mut self, size: (u32, u32), device: &Device, frame: Frame) -> Result<bool> {
        let drawn = self.try_draw(size, device, frame);
        if drawn.is_err() {
            // Its turn is used up without a picture.
            self.chain = None;
        }
        drawn
    }

    fn try_draw(&mut self, size: (u32, u32), device: &Device, frame: Frame) -> Result<bool> {
        self.chain.take_if(|chain| !chain.device.is_same(device));
        let fresh = self.chain.is_none();
        if fresh {
            self.chain = Some(Chain::new(device, size)?);
        }
        let chain = self.chain.as_mut().expect("made above");
        let wait = if frame.with_window { TURN_MS } else { 0 };
        let turn = unsafe { WaitForSingleObject(chain.turn, wait) } == WAIT_OBJECT_0;
        if !turn && !frame.with_window {
            return Ok(false);
        }
        chain.resize(size)?;
        let mut commands = device.commands()?;
        {
            let buffer: ID3D11Texture2D =
                unsafe { chain.swap_chain.GetBuffer(0) }.map_err(|e| failed("GetBuffer", &e))?;
            let texture = device.texture_from_d3d11(&buffer)?;
            (frame.record)(&mut commands, &texture, chain.holds[0])?;
        }
        // The first picture of a size has to be told of as a whole.
        let mut changed = Vec::new();
        if chain.holds[1] != 0 && !frame.changed.is_everything() {
            let rects = frame.changed.within(size.0, size.1);
            changed.extend(rects.map(|[left, top, width, height]| RECT {
                left: left as i32,
                top: top as i32,
                right: (left + width) as i32,
                bottom: (top + height) as i32,
            }));
        }
        let parameters = DXGI_PRESENT_PARAMETERS {
            DirtyRectsCount: changed.len() as u32,
            pDirtyRects: changed.as_mut_ptr(),
            ..DXGI_PRESENT_PARAMETERS::default()
        };
        let finished = frame.finished;
        commands.commit_then(move |done| {
            finished();
            if let Err(e) = done {
                eprintln!("[lorius] draw: {e}");
            }
        });
        unsafe {
            let shown = chain.swap_chain.Present1(0, DXGI_PRESENT(0), &parameters);
            shown.ok().map_err(|e| failed("Present1", &e))?;
            chain.holds = [chain.holds[1], frame.number];
            if fresh {
                let content = self.visual.SetContent(&chain.swap_chain);
                content.map_err(|e| failed("SetContent", &e))?;
            }
            if fresh || frame.with_window {
                let committed = self.composition.Commit();
                committed.map_err(|e| failed("Commit", &e))?;
            }
            if frame.with_window {
                // The window takes its new size right after, and the picture of that size has
                // to be there by then.
                let _ = DwmFlush();
            }
        }
        Ok(true)
    }
}
