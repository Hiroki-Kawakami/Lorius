/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::c_void;
use std::io;
use std::os::windows::io::OwnedHandle;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_QUERY_DESC,
    D3D11_QUERY_EVENT, D3D11_RESOURCE_MISC_SHARED, D3D11_RESOURCE_MISC_SHARED_NTHANDLE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11Device1, ID3D11DeviceContext, ID3D11Multithread,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_FORMAT_P010,
    DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIAdapter,
    IDXGIDevice, IDXGIFactory4, IDXGIResource1,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use super::windows::{io_error, object_name, owned};
use crate::{PixelFormat, VideoFormat};

/// The device surfaces are used with. Without one given, it is made on first use.
#[derive(Clone, Default)]
pub(crate) struct Gpu(Arc<OnceLock<Context>>);

struct Context {
    device: ID3D11Device,
    immediate: ID3D11DeviceContext,
    /// An identifier of the GPU on this machine until it restarts.
    adapter: u64,
    /// Nobody else can wait for what it does.
    is_own: bool,
}

// Devices of Direct3D 11 are thread-safe, and immediate contexts told to protect themselves are.
unsafe impl Send for Context {}
unsafe impl Sync for Context {}

impl Context {
    fn new(device: ID3D11Device, is_own: bool) -> windows::core::Result<Self> {
        let immediate = unsafe { device.GetImmediateContext() }?;
        let protect: ID3D11Multithread = immediate.cast()?;
        let _ = unsafe { protect.SetMultithreadProtected(true) };
        let adapter = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()? };
        let LUID { LowPart, HighPart } = adapter.AdapterLuid;
        Ok(Self {
            device,
            immediate,
            adapter: u64::from(HighPart as u32) << 32 | u64::from(LowPart),
            is_own,
        })
    }

    fn create(
        adapter: Option<&IDXGIAdapter>,
        kind: D3D_DRIVER_TYPE,
    ) -> windows::core::Result<Self> {
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                adapter,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        }?;
        Self::new(device.expect("a device was made"), true)
    }

    fn texture(&self, descriptor: &D3D11_TEXTURE2D_DESC) -> io::Result<ID3D11Texture2D> {
        let mut texture = None;
        unsafe {
            self.device
                .CreateTexture2D(descriptor, None, Some(&mut texture))
        }
        .map_err(io_error)?;
        Ok(texture.expect("a texture was made"))
    }

    fn finish(&self) -> windows::core::Result<()> {
        let descriptor = D3D11_QUERY_DESC {
            Query: D3D11_QUERY_EVENT,
            MiscFlags: 0,
        };
        let mut query = None;
        unsafe { self.device.CreateQuery(&descriptor, Some(&mut query)) }?;
        let query = query.expect("a query was made");
        unsafe { self.immediate.End(&query) };
        let mut done = 0i32;
        while done == 0 {
            let to = (&raw mut done).cast::<c_void>();
            unsafe { self.immediate.GetData(&query, Some(to), 4, 0) }?;
            thread::yield_now();
        }
        Ok(())
    }
}

impl Gpu {
    pub(crate) fn with(device: &ID3D11Device) -> io::Result<Self> {
        let context = Context::new(device.clone(), false).map_err(io_error)?;
        Ok(Self(Arc::new(OnceLock::from(context))))
    }

    fn context(&self) -> io::Result<&Context> {
        if let Some(context) = self.0.get() {
            return Ok(context);
        }
        let made = Context::create(None, D3D_DRIVER_TYPE_HARDWARE).or_else(|e| {
            eprintln!("[media-interposer] no GPU to use: {e}");
            Context::create(None, D3D_DRIVER_TYPE_WARP)
        });
        let made = made.map_err(io_error)?;
        Ok(self.0.get_or_init(|| made))
    }

    pub(crate) fn adapter(&self) -> io::Result<u64> {
        self.context().map(|context| context.adapter)
    }

    /// This one if it is on `adapter`, or else another that is.
    pub(crate) fn on(&self, adapter: u64) -> io::Result<Self> {
        if self.adapter()? == adapter {
            return Ok(self.clone());
        }
        let luid = LUID {
            LowPart: adapter as u32,
            HighPart: (adapter >> 32) as i32,
        };
        let context = unsafe { CreateDXGIFactory1::<IDXGIFactory4>() }
            .and_then(|factory| unsafe { factory.EnumAdapterByLuid::<IDXGIAdapter>(luid) })
            .and_then(|adapter| Context::create(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN))
            .map_err(io_error)?;
        Ok(Self(Arc::new(OnceLock::from(context))))
    }

    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// What one texture holds of a grain in host memory.
struct Part {
    format: DXGI_FORMAT,
    width: u32,
    height: u32,
    offset: usize,
    bytes_per_row: usize,
    /// More than `height` where chroma follows luma in the same texture.
    rows: usize,
}

/// Whether luma and chroma are in one texture, as decoders and encoders have them. Direct3D has
/// no such format for odd sides, nor for chroma of full height with 10 bits.
fn is_joined(format: &VideoFormat) -> bool {
    matches!(format.pixel_format, PixelFormat::Nv12 | PixelFormat::P010)
        && format.width.is_multiple_of(2)
        && format.height.is_multiple_of(2)
}

fn parts(format: &VideoFormat) -> Vec<Part> {
    let planes = format.planes();
    if is_joined(format) {
        let bytes_per_row = planes[0].bytes_per_row();
        return vec![Part {
            format: match format.pixel_format {
                PixelFormat::Nv12 => DXGI_FORMAT_NV12,
                _ => DXGI_FORMAT_P010,
            },
            width: format.width,
            height: format.height,
            offset: 0,
            bytes_per_row,
            rows: format.size() / bytes_per_row,
        }];
    }
    let formats: &[DXGI_FORMAT] = match format.pixel_format {
        PixelFormat::Rgba8 => &[DXGI_FORMAT_R8G8B8A8_UNORM],
        PixelFormat::Bgra8 => &[DXGI_FORMAT_B8G8R8A8_UNORM],
        PixelFormat::Nv12 => &[DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM],
        PixelFormat::P010 | PixelFormat::P210 => &[DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM],
    };
    let parts = planes.iter().zip(formats).map(|(plane, &format)| Part {
        format,
        width: plane.width,
        height: plane.height,
        offset: plane.offset,
        bytes_per_row: plane.bytes_per_row(),
        rows: plane.height as usize,
    });
    parts.collect()
}

#[derive(Clone)]
pub(crate) struct Surface(Arc<Inner>);

struct Inner {
    gpu: Gpu,
    parts: Vec<Part>,
    textures: Vec<ID3D11Texture2D>,
    /// What the GPU copies to for the CPU to read, made on first use.
    readable: Mutex<Vec<ID3D11Texture2D>>,
    access: u32,
    /// Other processes find the textures by name while these are open.
    _names: Vec<OwnedHandle>,
}

// As the device they are of.
unsafe impl Send for Inner {}
unsafe impl Sync for Inner {}

fn texture_name(shm_name: &str, slot: usize, part: usize) -> HSTRING {
    object_name(shm_name, &format!("-s{slot}-{part}"))
}

fn share(texture: &ID3D11Texture2D, access: u32, name: PCWSTR) -> io::Result<OwnedHandle> {
    let resource: IDXGIResource1 = texture.cast().map_err(io_error)?;
    let handle = unsafe { resource.CreateSharedHandle(None, access, name) };
    handle.map(owned).map_err(io_error)
}

impl Surface {
    pub(crate) fn can_share(format: &VideoFormat) -> bool {
        is_joined(format) || !matches!(format.pixel_format, PixelFormat::Nv12 | PixelFormat::P010)
    }

    pub(crate) fn create(gpu: &Gpu, format: &VideoFormat) -> io::Result<Self> {
        let context = gpu.context()?;
        let parts = parts(format);
        let shared = D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0;
        let textures = parts.iter().map(|part| {
            context.texture(&D3D11_TEXTURE2D_DESC {
                Width: part.width,
                Height: part.height,
                MipLevels: 1,
                ArraySize: 1,
                Format: part.format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                CPUAccessFlags: 0,
                MiscFlags: shared as u32,
            })
        });
        let textures = textures.collect::<io::Result<_>>()?;
        Ok(Self(Arc::new(Inner {
            gpu: gpu.clone(),
            parts,
            textures,
            readable: Mutex::default(),
            access: DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
            _names: Vec::new(),
        })))
    }

    /// One that other processes find as that of `slot`. They need no number to do so.
    pub(crate) fn share(
        gpu: &Gpu,
        format: &VideoFormat,
        shm_name: &str,
        slot: usize,
    ) -> io::Result<(Self, u32)> {
        let mut surface = Self::create(gpu, format)?;
        let inner = Arc::get_mut(&mut surface.0).expect("just made");
        for (i, texture) in inner.textures.iter().enumerate() {
            let name = texture_name(shm_name, slot, i);
            let handle = share(texture, DXGI_SHARED_RESOURCE_READ.0, PCWSTR(name.as_ptr()))?;
            inner._names.push(handle);
        }
        Ok((surface, 0))
    }

    /// `None` if there is none, or it is not shaped as given.
    pub(crate) fn open(
        gpu: &Gpu,
        format: &VideoFormat,
        shm_name: &str,
        slot: usize,
        _: u32,
    ) -> io::Result<Option<Self>> {
        let device: ID3D11Device1 = gpu.context()?.device.cast().map_err(io_error)?;
        let parts = parts(format);
        let mut textures = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let name = texture_name(shm_name, slot, i);
            let access = DXGI_SHARED_RESOURCE_READ.0;
            let texture: ID3D11Texture2D =
                match unsafe { device.OpenSharedResourceByName(&name, access) }.map_err(io_error) {
                    Ok(texture) => texture,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                    Err(e) => return Err(e),
                };
            let mut descriptor = D3D11_TEXTURE2D_DESC::default();
            unsafe { texture.GetDesc(&mut descriptor) };
            let shape = (descriptor.Width, descriptor.Height, descriptor.Format);
            if shape != (part.width, part.height, part.format) {
                return Ok(None);
            }
            textures.push(texture);
        }
        Ok(Some(Self(Arc::new(Inner {
            gpu: gpu.clone(),
            parts,
            textures,
            readable: Mutex::default(),
            access: DXGI_SHARED_RESOURCE_READ.0,
            _names: Vec::new(),
        }))))
    }

    pub(crate) fn same_image(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn textures(&self) -> &[ID3D11Texture2D] {
        &self.0.textures
    }

    pub(crate) fn shared_handles(&self) -> io::Result<Vec<OwnedHandle>> {
        let textures = self.0.textures.iter();
        textures
            .map(|texture| share(texture, self.0.access, PCWSTR::null()))
            .collect()
    }

    pub(crate) fn write(&self, _: &VideoFormat, src: &[u8]) -> io::Result<()> {
        let context = self.0.gpu.context()?;
        for (part, texture) in self.0.parts.iter().zip(&self.0.textures) {
            let bytes = &src[part.offset..][..part.bytes_per_row * part.rows];
            unsafe {
                context.immediate.UpdateSubresource(
                    texture,
                    0,
                    None,
                    bytes.as_ptr().cast(),
                    part.bytes_per_row as u32,
                    0,
                );
            }
        }
        if context.is_own {
            context.finish().map_err(io_error)?;
        }
        Ok(())
    }

    pub(crate) fn read(&self, format: &VideoFormat) -> io::Result<HostView> {
        let context = self.0.gpu.context()?;
        let mut readable = self.0.readable.lock().unwrap();
        if readable.is_empty() {
            let made = self.0.textures.iter().map(|texture| {
                let mut descriptor = D3D11_TEXTURE2D_DESC::default();
                unsafe { texture.GetDesc(&mut descriptor) };
                context.texture(&D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                    ..descriptor
                })
            });
            *readable = made.collect::<io::Result<_>>()?;
        }
        let mut bytes = Vec::with_capacity(format.size());
        for (from, to) in self.0.textures.iter().zip(&*readable) {
            unsafe { context.immediate.CopyResource(to, from) };
        }
        for (part, texture) in self.0.parts.iter().zip(&*readable) {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe {
                context
                    .immediate
                    .Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            }
            .map_err(io_error)?;
            let base = mapped.pData.cast::<u8>().cast_const();
            for y in 0..part.rows {
                bytes.extend_from_slice(unsafe {
                    let row = base.add(y * mapped.RowPitch as usize);
                    std::slice::from_raw_parts(row, part.bytes_per_row)
                });
            }
            unsafe { context.immediate.Unmap(texture, 0) };
        }
        Ok(HostView(bytes))
    }
}

/// Contents of a surface as bytes.
pub(crate) struct HostView(Vec<u8>);

impl HostView {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.0
    }
}
