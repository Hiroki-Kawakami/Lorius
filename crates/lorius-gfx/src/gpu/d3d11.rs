/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::{CString, c_void};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};
use std::thread;

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HMODULE, RECT, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, D3D11_SRV_DIMENSION_TEXTURE2D,
    ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_NV12, DXGI_FORMAT_P010,
    DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
    DXGI_ERROR_DRIVER_INTERNAL_ERROR, IDXGIDevice2,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, PCSTR};

use super::{ShaderSource, TextureFormat, level_size};
use crate::{Color, Error, Result};

const CONSTANTS_MAX: usize = 4096;

/// How long to wait for the GPU before asking whether it is still there.
const WAIT_MS: u32 = 1000;

/// The bindings do not mark COM objects as thread-safe. Those of Direct3D 11 are, but for the
/// immediate context, which is told to protect itself.
#[derive(Clone)]
struct Shared<T>(T);

unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

fn failed(what: &str, e: &windows::core::Error) -> Error {
    let message = format!("{what}: {e}");
    let lost = [
        DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DEVICE_HUNG,
        DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    ];
    if lost.contains(&e.code()) {
        Error::DeviceLost(message)
    } else {
        Error::Failed(message)
    }
}

/// What `make` puts into the place it is given.
fn made<T>(
    what: &str,
    make: impl FnOnce(Option<*mut Option<T>>) -> windows::core::Result<()>,
) -> Result<T> {
    let mut object = None;
    make(Some(&mut object)).map_err(|e| failed(what, &e))?;
    object.ok_or_else(|| Error::Failed(format!("{what} made nothing")))
}

struct Event(HANDLE);

unsafe impl Send for Event {}

impl Event {
    fn new() -> Result<Self> {
        let event = unsafe { CreateEventW(None, false, false, None) };
        event.map(Self).map_err(|e| failed("CreateEvent", &e))
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Inner {
    device: Shared<ID3D11Device>,
    immediate: Shared<ID3D11DeviceContext>,
    dxgi: Shared<IDXGIDevice2>,
    samplers: Shared<[Option<ID3D11SamplerState>; 2]>,
    blend: Shared<ID3D11BlendState>,
    rasterizer: Shared<ID3D11RasterizerState>,
    constants: Shared<ID3D11Buffer>,
    /// To the thread that waits for the GPU.
    waiter: OnceLock<Sender<Waiting>>,
}

struct Waiting {
    event: Event,
    device: Shared<ID3D11Device>,
    done: Box<dyn FnOnce(Result<()>) + Send>,
}

#[derive(Clone)]
pub struct Device(Arc<Inner>);

fn check(device: &ID3D11Device) -> Result<()> {
    unsafe { device.GetDeviceRemovedReason() }
        .map_err(|e| Error::DeviceLost(format!("Direct3D: {e}")))
}

fn wait(event: &Event, device: &ID3D11Device) -> Result<()> {
    loop {
        match unsafe { WaitForSingleObject(event.0, WAIT_MS) } {
            WAIT_OBJECT_0 => return check(device),
            WAIT_TIMEOUT => check(device)?,
            WAIT_EVENT(other) => {
                return Err(Error::Failed(format!("waiting for the GPU: {other}")));
            }
        }
    }
}

fn create(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| failed("D3D11CreateDevice", &e))?;
    device
        .zip(context)
        .ok_or_else(|| Error::Failed("D3D11CreateDevice made nothing".into()))
}

impl Device {
    /// The GPU, or where there is none, the processor in its place.
    pub fn new() -> Result<Self> {
        let (device, immediate) = create(D3D_DRIVER_TYPE_HARDWARE).or_else(|e| {
            eprintln!("[lorius] drawing without a GPU: {e}");
            create(D3D_DRIVER_TYPE_WARP)
        })?;
        let protect: ID3D11Multithread = immediate
            .cast()
            .map_err(|e| failed("ID3D11Multithread", &e))?;
        let _ = unsafe { protect.SetMultithreadProtected(true) };
        let dxgi = device.cast().map_err(|e| failed("IDXGIDevice2", &e))?;

        let sampler = |filter| {
            let descriptor = D3D11_SAMPLER_DESC {
                Filter: filter,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: D3D11_FLOAT32_MAX,
                ..D3D11_SAMPLER_DESC::default()
            };
            made("CreateSamplerState", |to| unsafe {
                device.CreateSamplerState(&descriptor, to)
            })
        };
        let samplers = [
            Some(sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?),
            Some(sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?),
        ];

        let mut blend = D3D11_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let blend = made("CreateBlendState", |to| unsafe {
            device.CreateBlendState(&blend, to)
        })?;

        let rasterizer = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ScissorEnable: true.into(),
            ..D3D11_RASTERIZER_DESC::default()
        };
        let rasterizer = made("CreateRasterizerState", |to| unsafe {
            device.CreateRasterizerState(&rasterizer, to)
        })?;

        let constants = D3D11_BUFFER_DESC {
            ByteWidth: CONSTANTS_MAX as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..D3D11_BUFFER_DESC::default()
        };
        let constants = made("CreateBuffer", |to| unsafe {
            device.CreateBuffer(&constants, None, to)
        })?;

        Ok(Self(Arc::new(Inner {
            device: Shared(device),
            immediate: Shared(immediate),
            dxgi: Shared(dxgi),
            samplers: Shared(samplers),
            blend: Shared(blend),
            rasterizer: Shared(rasterizer),
            constants: Shared(constants),
            waiter: OnceLock::new(),
        })))
    }

    /// Whether textures made with one can be drawn with the other.
    pub fn is_same(&self, other: &Device) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn d3d11(&self) -> &ID3D11Device {
        &self.0.device.0
    }

    /// A pipeline drawing into [`TextureFormat::Target`], blending premultiplied colors over
    /// what is there. `vertex` and `fragment` name functions of `source`.
    pub fn pipeline(
        &self,
        source: &ShaderSource,
        vertex: &str,
        fragment: &str,
    ) -> Result<Pipeline> {
        self.make_pipeline(source, vertex, fragment, true)
    }

    /// As [`pipeline`](Self::pipeline), but with the colors in the place of what is there.
    pub fn replacing_pipeline(
        &self,
        source: &ShaderSource,
        vertex: &str,
        fragment: &str,
    ) -> Result<Pipeline> {
        self.make_pipeline(source, vertex, fragment, false)
    }

    fn make_pipeline(
        &self,
        source: &ShaderSource,
        vertex: &str,
        fragment: &str,
        blends: bool,
    ) -> Result<Pipeline> {
        let device = self.d3d11();
        let code = compile(source, vertex, "vs_5_0")?;
        let vertex = made("CreateVertexShader", |to| unsafe {
            device.CreateVertexShader(blob_bytes(&code), None, to)
        })?;
        let code = compile(source, fragment, "ps_5_0")?;
        let fragment = made("CreatePixelShader", |to| unsafe {
            device.CreatePixelShader(blob_bytes(&code), None, to)
        })?;
        Ok(Pipeline {
            vertex: Shared(vertex),
            fragment: Shared(fragment),
            blends,
        })
    }

    /// Tells with [`Error::DeviceLost`] once the GPU is gone or was reset.
    pub fn check(&self) -> Result<()> {
        check(self.d3d11())
    }

    /// A buffer holding a copy of `bytes`, items of `stride` bytes each and at least one.
    pub fn buffer(&self, bytes: &[u8], stride: usize) -> Result<Buffer> {
        assert!(!bytes.is_empty() && bytes.len().is_multiple_of(stride));
        let descriptor = D3D11_BUFFER_DESC {
            ByteWidth: bytes.len() as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
            StructureByteStride: stride as u32,
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: bytes.as_ptr().cast(),
            ..D3D11_SUBRESOURCE_DATA::default()
        };
        let device = self.d3d11();
        let what = format!("buffer of {} bytes", bytes.len());
        let buffer: ID3D11Buffer = made(&what, |to| unsafe {
            device.CreateBuffer(&descriptor, Some(&data), to)
        })?;
        let view = made(&what, |to| unsafe {
            device.CreateShaderResourceView(&buffer, None, to)
        })?;
        Ok(Buffer(Shared(view)))
    }

    /// A texture with undefined contents until written or drawn into.
    pub fn texture(&self, width: u32, height: u32, format: TextureFormat) -> Result<Texture> {
        self.texture_with_levels(width, height, format, 1)
    }

    /// A texture that also holds itself at smaller sizes, for drawing it small. There are
    /// `levels` with the first, each of the size [`level_size`] tells.
    pub fn texture_with_levels(
        &self,
        width: u32,
        height: u32,
        format: TextureFormat,
        levels: u32,
    ) -> Result<Texture> {
        let drawn = match format {
            TextureFormat::Target => D3D11_BIND_RENDER_TARGET.0,
            _ => 0,
        };
        let descriptor = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            // 0 would stand for all there can be.
            MipLevels: levels.max(1),
            ArraySize: 1,
            Format: dxgi_format(format),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | drawn) as u32,
            ..D3D11_TEXTURE2D_DESC::default()
        };
        let what = format!("{width}x{height} texture");
        let texture = made(&what, |to| unsafe {
            self.d3d11().CreateTexture2D(&descriptor, None, to)
        })?;
        self.texture_from_d3d11(&texture)
    }

    pub(crate) fn texture_from_shared_handle(&self, handle: HANDLE) -> Result<Texture> {
        let device: ID3D11Device1 = self
            .d3d11()
            .cast()
            .map_err(|e| failed("ID3D11Device1", &e))?;
        let texture: ID3D11Texture2D = unsafe { device.OpenSharedResource1(handle) }
            .map_err(|e| failed("OpenSharedResource1", &e))?;
        let mut descriptor = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut descriptor) };
        if descriptor.MiscFlags & D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32 != 0 {
            return Err(Error::Failed("shared texture with a keyed mutex".into()));
        }
        self.texture_from_d3d11(&texture)
    }

    pub(crate) fn texture_from_d3d11(&self, texture: &ID3D11Texture2D) -> Result<Texture> {
        let mut descriptor = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut descriptor) };
        let format = [
            TextureFormat::R8,
            TextureFormat::Rg8,
            TextureFormat::R16,
            TextureFormat::Rg16,
            TextureFormat::Rgba8,
            TextureFormat::Target,
        ]
        .into_iter()
        .find(|format| dxgi_format(*format) == descriptor.Format)
        .ok_or_else(|| Error::Failed(format!("texture of format {}", descriptor.Format.0)))?;
        let has = |flag: D3D11_BIND_FLAG| descriptor.BindFlags & flag.0 as u32 != 0;
        let device = self.d3d11();
        let read = if has(D3D11_BIND_SHADER_RESOURCE) {
            Some(made("CreateShaderResourceView", |to| unsafe {
                device.CreateShaderResourceView(texture, None, to)
            })?)
        } else {
            None
        };
        let drawn = if has(D3D11_BIND_RENDER_TARGET) {
            Some(made("CreateRenderTargetView", |to| unsafe {
                device.CreateRenderTargetView(texture, None, to)
            })?)
        } else {
            None
        };
        Ok(Texture(Arc::new(TextureInner {
            device: self.clone(),
            texture: Shared(texture.clone()),
            read: Shared(read),
            drawn: Shared(drawn),
            width: descriptor.Width,
            height: descriptor.Height,
            levels: descriptor.MipLevels,
            format,
            plane: None,
        })))
    }

    pub(crate) fn texture_from_d3d11_plane(
        &self,
        texture: &ID3D11Texture2D,
        plane: usize,
        format: TextureFormat,
    ) -> Result<Texture> {
        let mut descriptor = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut descriptor) };
        let expected = match (descriptor.Format, plane) {
            (DXGI_FORMAT_NV12, 0) => TextureFormat::R8,
            (DXGI_FORMAT_NV12, 1) => TextureFormat::Rg8,
            (DXGI_FORMAT_P010, 0) => TextureFormat::R16,
            (DXGI_FORMAT_P010, 1) => TextureFormat::Rg16,
            (DXGI_FORMAT(number), _) => {
                let what = format!("plane {plane} of a texture of format {number}");
                return Err(Error::Failed(what));
            }
        };
        assert_eq!(format, expected);
        let mut view = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: dxgi_format(format),
            ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            ..D3D11_SHADER_RESOURCE_VIEW_DESC::default()
        };
        view.Anonymous.Texture2D = D3D11_TEX2D_SRV {
            MostDetailedMip: 0,
            MipLevels: 1,
        };
        let read = made("CreateShaderResourceView", |to| unsafe {
            self.d3d11()
                .CreateShaderResourceView(texture, Some(&view), to)
        })?;
        let smaller = if plane == 0 { 1 } else { 2 };
        Ok(Texture(Arc::new(TextureInner {
            device: self.clone(),
            texture: Shared(texture.clone()),
            read: Shared(Some(read)),
            drawn: Shared(None),
            width: descriptor.Width / smaller,
            height: descriptor.Height / smaller,
            levels: 1,
            format,
            plane: Some(plane),
        })))
    }

    pub fn commands(&self) -> Result<Commands> {
        let context = made("CreateDeferredContext", |to| unsafe {
            self.d3d11().CreateDeferredContext(0, to)
        })?;
        Ok(Commands {
            device: self.clone(),
            context,
        })
    }

    fn waiter(&self) -> &Sender<Waiting> {
        self.0.waiter.get_or_init(|| {
            let (sender, waiting) = channel::<Waiting>();
            thread::spawn(move || {
                for Waiting {
                    event,
                    device,
                    done,
                } in waiting
                {
                    done(wait(&event, &device.0));
                }
            });
            sender
        })
    }
}

fn compile(source: &ShaderSource, name: &str, target: &str) -> Result<ID3DBlob> {
    let (_, text) = source
        .hlsl
        .iter()
        .find(|(function, _)| *function == name)
        .ok_or_else(|| Error::Failed(format!("{name}: no HLSL source")))?;
    let c_string = |text: &str| {
        CString::new(text).map_err(|_| Error::Failed(format!("{text:?} is not a shader's name")))
    };
    let (entry, target) = (c_string(name)?, c_string(target)?);
    let (mut code, mut errors) = (None, None);
    let compiled = unsafe {
        D3DCompile(
            text.as_ptr().cast(),
            text.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    compiled.map_err(|e| {
        let said = errors.as_ref().map(blob_bytes).unwrap_or_default();
        let said = String::from_utf8_lossy(said);
        Error::Failed(format!("shader {name}: {e} {said}"))
    })?;
    code.ok_or_else(|| Error::Failed(format!("shader {name}: compiled to nothing")))
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

fn dxgi_format(format: TextureFormat) -> DXGI_FORMAT {
    match format {
        TextureFormat::R8 => DXGI_FORMAT_R8_UNORM,
        TextureFormat::Rg8 => DXGI_FORMAT_R8G8_UNORM,
        TextureFormat::R16 => DXGI_FORMAT_R16_UNORM,
        TextureFormat::Rg16 => DXGI_FORMAT_R16G16_UNORM,
        TextureFormat::Rgba8 => DXGI_FORMAT_R8G8B8A8_UNORM,
        TextureFormat::Target => DXGI_FORMAT_B8G8R8A8_UNORM,
    }
}

struct TextureInner {
    device: Device,
    texture: Shared<ID3D11Texture2D>,
    read: Shared<Option<ID3D11ShaderResourceView>>,
    drawn: Shared<Option<ID3D11RenderTargetView>>,
    width: u32,
    height: u32,
    levels: u32,
    format: TextureFormat,
    /// Which one this is, of a texture with luma and chroma.
    plane: Option<usize>,
}

/// Clones refer to the same texture.
#[derive(Clone)]
pub struct Texture(Arc<TextureInner>);

impl Texture {
    pub fn width(&self) -> u32 {
        self.0.width
    }

    pub fn height(&self) -> u32 {
        self.0.height
    }

    pub fn format(&self) -> TextureFormat {
        self.0.format
    }

    pub fn levels(&self) -> u32 {
        self.0.levels
    }

    pub fn is_same(&self, other: &Texture) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Copies rows of pixels into the region at (`x`, `y`). Must not race with GPU work using
    /// the region.
    pub fn write(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        bytes: &[u8],
        bytes_per_row: usize,
    ) {
        assert!(x + width <= self.width() && y + height <= self.height());
        let region = D3D11_BOX {
            left: x,
            top: y,
            front: 0,
            right: x + width,
            bottom: y + height,
            back: 1,
        };
        self.replace(0, region, bytes, bytes_per_row);
    }

    /// Copies rows of pixels into all of level `level`, which has the size [`level_size`]
    /// tells. Must not race with GPU work using it.
    pub fn write_level(&self, level: u32, bytes: &[u8], bytes_per_row: usize) {
        assert!(level < self.levels());
        let (width, height) = level_size(self.width(), self.height(), level);
        let region = D3D11_BOX {
            right: width,
            bottom: height,
            back: 1,
            ..D3D11_BOX::default()
        };
        self.replace(level, region, bytes, bytes_per_row);
    }

    fn replace(&self, level: u32, region: D3D11_BOX, bytes: &[u8], bytes_per_row: usize) {
        assert!(self.0.plane.is_none(), "a plane cannot be written alone");
        let (width, height) = (region.right - region.left, region.bottom - region.top);
        assert!(bytes_per_row >= width as usize * self.format().bytes_per_pixel());
        assert!(bytes.len() >= bytes_per_row * height as usize);
        unsafe {
            self.0.device.0.immediate.0.UpdateSubresource(
                &self.0.texture.0,
                level,
                Some(&region),
                bytes.as_ptr().cast::<c_void>(),
                bytes_per_row as u32,
                0,
            );
        }
    }

    /// The pixels, rows packed, as stored: BGRA for a [`TextureFormat::Target`]. The GPU work
    /// writing them must have completed.
    pub fn read(&self) -> Vec<u8> {
        self.try_read().unwrap_or_else(|e| {
            eprintln!("[lorius] reading a texture: {e}");
            let pixels = self.width() as usize * self.height() as usize;
            vec![0; pixels * self.format().bytes_per_pixel()]
        })
    }

    fn try_read(&self) -> Result<Vec<u8>> {
        let mut descriptor = D3D11_TEXTURE2D_DESC::default();
        unsafe { self.0.texture.0.GetDesc(&mut descriptor) };
        descriptor.Usage = D3D11_USAGE_STAGING;
        descriptor.BindFlags = 0;
        descriptor.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        descriptor.MiscFlags = 0;
        let device = &self.0.device;
        let copy: ID3D11Texture2D = made("CreateTexture2D", |to| unsafe {
            device.d3d11().CreateTexture2D(&descriptor, None, to)
        })?;
        let context = &device.0.immediate.0;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            context.CopyResource(&copy, &self.0.texture.0);
            context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| failed("Map", &e))?;
        }
        let length = self.width() as usize * self.format().bytes_per_pixel();
        let mut pixels = Vec::with_capacity(length * self.height() as usize);
        // Chroma follows the rows of luma.
        let first = match self.0.plane {
            Some(1) => descriptor.Height as usize,
            _ => 0,
        };
        for row in first..first + self.height() as usize {
            let start = unsafe {
                let base = mapped.pData.cast::<u8>().cast_const();
                base.add(row * mapped.RowPitch as usize)
            };
            pixels.extend_from_slice(unsafe { std::slice::from_raw_parts(start, length) });
        }
        unsafe { context.Unmap(&copy, 0) };
        Ok(pixels)
    }
}

pub struct Pipeline {
    vertex: Shared<ID3D11VertexShader>,
    fragment: Shared<ID3D11PixelShader>,
    blends: bool,
}

pub struct Buffer(Shared<ID3D11ShaderResourceView>);

/// Work for the GPU, which starts once committed. Dropped uncommitted, it never runs.
pub struct Commands {
    device: Device,
    context: ID3D11DeviceContext,
}

impl Commands {
    /// Draws into `target`, a [`TextureFormat::Target`], cleared to `clear` first if given. The
    /// pass ends when dropped.
    pub fn render_pass(
        &mut self,
        target: &Texture,
        clear: Option<Color>,
    ) -> Result<RenderPass<'_>> {
        assert_eq!(target.format(), TextureFormat::Target);
        let view = &target.0.drawn.0;
        let Some(drawn) = view else {
            return Err(Error::Failed("the texture cannot be drawn into".into()));
        };
        let device = &self.device.0;
        let context = &self.context;
        let viewport = D3D11_VIEWPORT {
            Width: target.width() as f32,
            Height: target.height() as f32,
            MaxDepth: 1.0,
            ..D3D11_VIEWPORT::default()
        };
        let constants = [Some(device.constants.0.clone())];
        unsafe {
            context.ClearState();
            if let Some(c) = clear {
                let color = [c.r * c.a, c.g * c.a, c.b * c.a, c.a];
                context.ClearRenderTargetView(drawn, &color);
            }
            context.OMSetRenderTargets(Some(std::slice::from_ref(view)), None);
            context.RSSetState(&device.rasterizer.0);
            context.RSSetViewports(Some(&[viewport]));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.PSSetSamplers(0, Some(&device.samplers.0));
            context.VSSetConstantBuffers(0, Some(&constants));
            context.PSSetConstantBuffers(0, Some(&constants));
        }
        let mut pass = RenderPass { commands: self };
        pass.set_scissor(0, 0, target.width(), target.height());
        Ok(pass)
    }

    fn submit(&self) -> Result<()> {
        let list: ID3D11CommandList = made("FinishCommandList", |to| unsafe {
            self.context.FinishCommandList(false, to)
        })?;
        let context = &self.device.0.immediate.0;
        unsafe { context.ExecuteCommandList(&list, false) };
        Ok(())
    }

    fn submit_with_event(&self) -> Result<Event> {
        self.submit()?;
        let event = Event::new()?;
        unsafe { self.device.0.dxgi.0.EnqueueSetEvent(event.0) }
            .map_err(|e| failed("EnqueueSetEvent", &e))?;
        Ok(event)
    }

    /// Returns without waiting for the work to run. Whether it failed is not reported.
    pub fn commit(self) {
        if let Err(e) = self.submit() {
            eprintln!("[lorius] GPU work: {e}");
        }
        unsafe { self.device.0.immediate.0.Flush() };
    }

    /// Returns without waiting for the work to run, and calls `done` with how it went once it
    /// has, on a thread of the system's.
    pub fn commit_then(self, done: impl FnOnce(Result<()>) + Send + 'static) {
        match self.submit_with_event() {
            Ok(event) => {
                let waiting = Waiting {
                    event,
                    device: self.device.0.device.clone(),
                    done: Box::new(done),
                };
                if let Err(unsent) = self.device.waiter().send(waiting) {
                    let Waiting { device, done, .. } = unsent.0;
                    done(check(&device.0));
                }
            }
            Err(e) => done(Err(e)),
        }
    }

    /// Blocks until the work has run.
    pub fn commit_and_wait(self) -> Result<()> {
        let event = self.submit_with_event()?;
        wait(&event, self.device.d3d11())
    }
}

/// Resources set on a pass stay alive until its commands have run.
pub struct RenderPass<'a> {
    commands: &'a mut Commands,
}

impl RenderPass<'_> {
    /// Has only what is in the box show from here on, which must lie within the target.
    pub fn set_scissor(&mut self, x: u32, y: u32, width: u32, height: u32) {
        let rect = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + width) as i32,
            bottom: (y + height) as i32,
        };
        unsafe { self.commands.context.RSSetScissorRects(Some(&[rect])) };
    }

    pub fn set_pipeline(&mut self, pipeline: &Pipeline) {
        let context = &self.commands.context;
        let blend = pipeline.blends.then_some(&self.commands.device.0.blend.0);
        unsafe {
            context.OMSetBlendState(blend, None, u32::MAX);
            context.VSSetShader(&pipeline.vertex.0, None);
            context.PSSetShader(&pipeline.fragment.0, None);
        }
    }

    /// At most 4 KiB.
    pub fn set_constants(&mut self, bytes: &[u8]) {
        assert!(bytes.len() <= CONSTANTS_MAX);
        let context = &self.commands.context;
        let buffer = &self.commands.device.0.constants.0;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        let map = unsafe { context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) };
        if let Err(e) = map {
            eprintln!("[lorius] shader constants: {e}");
            return;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData.cast(), bytes.len());
            context.Unmap(buffer, 0);
        }
    }

    pub fn set_buffer(&mut self, index: usize, buffer: &Buffer) {
        assert!((1..8).contains(&index));
        self.set_view(index, &buffer.0.0);
    }

    pub fn set_texture(&mut self, index: usize, texture: &Texture) {
        assert!((8..16).contains(&index));
        match &texture.0.read.0 {
            Some(view) => self.set_view(index, view),
            None => eprintln!("[lorius] a texture that shaders cannot read was set"),
        }
    }

    fn set_view(&mut self, index: usize, view: &ID3D11ShaderResourceView) {
        let context = &self.commands.context;
        let view = [Some(view.clone())];
        unsafe {
            context.VSSetShaderResources(index as u32, Some(&view));
            context.PSSetShaderResources(index as u32, Some(&view));
        }
    }

    pub fn draw_triangle_strips(&mut self, vertices: usize, instances: usize) {
        let context = &self.commands.context;
        unsafe { context.DrawInstanced(vertices as u32, instances as u32, 0, 0) };
    }
}
