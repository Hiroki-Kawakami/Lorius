/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use lorius_gfx::Color;
#[cfg(target_os = "macos")]
use lorius_media_interposer::os::macos::SurfaceExt;
#[cfg(windows)]
use lorius_media_interposer::os::windows::SurfaceExt;
use lorius_media_interposer::{
    Alpha, ChromaSiting, Clock, ColorSpace, FlowDefinition, FlowId, FlowKind, FlowWriter,
    IndexMode, Instance, MediaTime, PixelFormat, Result, Storage, Surface, VideoFormat, Yuv,
    YuvMatrix, YuvRange,
};
#[cfg(target_os = "macos")]
use objc2_io_surface::IOSurfaceLockOptions;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_DESC, D3D11_QUERY_EVENT};

use super::tests::show;
use crate::automation::TestApp;
use crate::{ElementExt, FlowSource, IntoElement, PaintExt, flow_source, surface};

const TICK: Duration = Duration::from_millis(20);
/// Long enough for a source to look for a writer again.
const WHILE: Duration = Duration::from_millis(600);
const BLUE: [u8; 4] = [255, 0, 0, 255];

struct Domain(PathBuf);

impl Domain {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("lorius-flow-test-{}", FlowId::random())))
    }

    fn writer(&self, definition: &FlowDefinition) -> FlowWriter {
        let instance = Instance::new(&self.0).unwrap();
        instance.create_flow_writer(definition).unwrap().0
    }

    /// Shows the flow over blue.
    fn show(&self, flow: &FlowId) -> TestApp {
        self.show_with(flow, |source| source)
    }

    fn show_with(
        &self,
        flow: &FlowId,
        with: impl FnOnce(Rc<FlowSource>) -> Rc<FlowSource>,
    ) -> TestApp {
        let source = with(flow_source(&self.0, flow.clone()));
        show(move |_| {
            let on = surface(&source).size(100.0, 100.0);
            on.background(Color::rgb(0x0000ff)).into_element()
        })
    }
}

impl Drop for Domain {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn flow(pixel_format: PixelFormat, alpha: Alpha, storage: Storage) -> FlowDefinition {
    FlowDefinition {
        id: FlowId::random(),
        kind: FlowKind::Video(VideoFormat {
            width: 16,
            height: 16,
            pixel_format,
            alpha,
            color: ColorSpace::BT709,
            yuv: pixel_format.has_chroma().then_some(Yuv {
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                siting: ChromaSiting::Left,
            }),
        }),
        storage,
        max_hold: 3,
        history: 0,
        index: IndexMode::Sequential,
        clock: None,
        grain_rate: None,
    }
}

/// Fills each plane of a grain with one pixel of `planes`.
fn write(writer: &FlowWriter, index: u64, planes: &[&[u8]]) {
    write_at(writer, index, None, planes);
}

fn write_at(writer: &FlowWriter, index: u64, time: Option<MediaTime>, planes: &[&[u8]]) {
    let mut grain = writer.open_grain(index).unwrap();
    if let Some(time) = time {
        grain.set_time(time);
    }
    let FlowKind::Video(format) = writer.definition().kind else {
        unreachable!();
    };
    if writer.definition().storage == Storage::Host {
        let bytes = grain.payload_mut();
        for (plane, pixel) in format.planes().iter().zip(planes) {
            let part = &mut bytes[plane.offset..plane.offset + plane.size()];
            part.copy_from_slice(&pixel.repeat(part.len() / pixel.len()));
        }
    } else {
        fill(grain.surface(), planes);
    }
    grain.commit();
}

#[cfg(target_os = "macos")]
fn fill(surface: &Surface, planes: &[&[u8]]) {
    let io = surface.io_surface();
    let options = IOSurfaceLockOptions::empty();
    unsafe { io.lock(options, std::ptr::null_mut()) };
    for (i, (plane, pixel)) in surface.format().planes().iter().zip(planes).enumerate() {
        let (base, stride) = if io.plane_count() > 0 {
            (io.base_address_of_plane(i), io.bytes_per_row_of_plane(i))
        } else {
            (io.base_address(), io.bytes_per_row())
        };
        let row = pixel.repeat(plane.width as usize);
        for y in 0..plane.height as usize {
            let to = unsafe { base.as_ptr().cast::<u8>().add(y * stride) };
            unsafe { std::ptr::copy_nonoverlapping(row.as_ptr(), to, row.len()) };
        }
    }
    unsafe { io.unlock(options, std::ptr::null_mut()) };
}

#[cfg(windows)]
fn fill(surface: &Surface, planes: &[&[u8]]) {
    let format = surface.format();
    let layout = format.planes();
    let parts = layout.iter().zip(planes);
    let parts: Vec<_> = parts
        .map(|(plane, pixel)| pixel.repeat(plane.size() / pixel.len()))
        .collect();
    let textures = surface.textures();
    let images = match textures {
        [_] => vec![parts.concat()],
        _ => parts,
    };
    let device = unsafe { textures[0].GetDevice() }.unwrap();
    let context = unsafe { device.GetImmediateContext() }.unwrap();
    for ((texture, image), plane) in textures.iter().zip(&images).zip(&layout) {
        let row = plane.bytes_per_row() as u32;
        unsafe { context.UpdateSubresource(texture, 0, None, image.as_ptr().cast(), row, 0) };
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

#[track_caller]
fn assert_shows(app: &mut TestApp, color: [u8; 4], what: &str) {
    let [found] = app.colors([(50.0, 50.0)]);
    let near = found.iter().zip(&color).all(|(a, b)| a.abs_diff(*b) <= 3);
    assert!(near, "{what}: {found:?} for {color:?}");
}

#[test]
fn flows_of_every_format_show() {
    let green = [0, 255, 0, 255];
    let high = |bytes: &[u8]| -> Vec<u8> {
        let wide = bytes.iter().map(|&b| u16::from(b) << 8);
        wide.flat_map(u16::to_ne_bytes).collect()
    };
    let (luma, chroma) = (high(&[173]), high(&[42, 26]));
    for storage in [Storage::Gpu, Storage::Host] {
        for (pixel_format, planes) in [
            (PixelFormat::Rgba8, vec![&green[..]]),
            (PixelFormat::Bgra8, vec![&green[..]]),
            (PixelFormat::Nv12, vec![&[173][..], &[42, 26][..]]),
            (PixelFormat::P010, vec![&luma[..], &chroma[..]]),
            (PixelFormat::P210, vec![&luma[..], &chroma[..]]),
        ] {
            let domain = Domain::new();
            let definition = flow(pixel_format, Alpha::Opaque, storage);
            let writer = domain.writer(&definition);
            write(&writer, 0, &planes);
            let mut app = domain.show(&definition.id);
            app.advance(TICK);
            assert_shows(&mut app, green, &format!("{pixel_format:?} {storage:?}"));
        }
    }
}

#[test]
fn alpha_is_as_the_flow_says() {
    for (alpha, color) in [
        (Alpha::Opaque, [0, 0, 128, 255]),
        (Alpha::Straight, [127, 0, 64, 255]),
        (Alpha::Premultiplied, [127, 0, 128, 255]),
    ] {
        let domain = Domain::new();
        let definition = flow(PixelFormat::Rgba8, alpha, Storage::Gpu);
        let writer = domain.writer(&definition);
        write(&writer, 0, &[&[128, 0, 0, 128]]);
        let mut app = domain.show(&definition.id);
        app.advance(TICK);
        assert_shows(&mut app, color, &format!("{alpha:?}"));
    }
}

#[test]
fn a_flow_shows_while_it_has_a_writer() {
    let domain = Domain::new();
    let definition = flow(PixelFormat::Bgra8, Alpha::Opaque, Storage::Gpu);
    let mut app = domain.show(&definition.id);
    app.advance(WHILE);
    assert_shows(&mut app, BLUE, "before the writer");

    for round in 0..2 {
        let writer = domain.writer(&definition);
        for index in 0..8 {
            let gray = [index as u8 * 20 + round * 10, 0, 0, 255];
            write(&writer, index, &[&gray]);
            app.advance(if index == 0 { WHILE } else { TICK });
            assert_shows(&mut app, gray, "a grain");
        }
        app.advance(WHILE);
        assert_shows(&mut app, [140 + round * 10, 0, 0, 255], "the last grain");
        drop(writer);
        app.advance(WHILE);
        assert_shows(&mut app, BLUE, "after the writer");
    }
}

/// Tells what it is set to, in milliseconds.
#[derive(Default)]
struct Studio(AtomicU64);

impl Studio {
    fn set(&self, millis: u64) {
        self.0.store(millis, Ordering::SeqCst);
    }
}

impl Clock for Studio {
    fn now(&self) -> Result<MediaTime> {
        Ok(at(self.0.load(Ordering::SeqCst)))
    }
}

fn at(millis: u64) -> MediaTime {
    MediaTime::from_nanos(millis * 1_000_000)
}

fn studio_flow(history: u32) -> FlowDefinition {
    FlowDefinition {
        history,
        clock: Some("studio".into()),
        ..flow(PixelFormat::Bgra8, Alpha::Opaque, Storage::Gpu)
    }
}

fn gray(index: u64) -> [u8; 4] {
    [index as u8 * 10 + 10, 0, 0, 255]
}

#[test]
fn a_delayed_flow_shows_what_is_due() {
    let domain = Domain::new();
    let definition = studio_flow(4);
    let writer = domain.writer(&definition);
    let studio = Arc::new(Studio::default());
    let clock = Arc::clone(&studio);
    let mut app = domain.show_with(&definition.id, |source| {
        let delay = Duration::from_millis(70);
        source.clock("studio", clock).delay(delay)
    });
    app.advance(WHILE);
    for index in 0..20 {
        let time = 1000 + index * 20;
        write_at(&writer, index, Some(at(time)), &[&gray(index)]);
        studio.set(time);
        app.advance(TICK);
        // Grain 0 is due at 1070, between grain 3 and 4.
        let due = match index {
            0..4 => BLUE,
            _ => gray(index - 4),
        };
        assert_shows(&mut app, due, &format!("at {time}"));
    }
    studio.set(5000);
    app.advance(TICK);
    assert_shows(&mut app, gray(19), "long after the last grain");
}

#[test]
fn a_delay_that_cannot_be_kept_shows_the_latest() {
    let delayed = |source: Rc<FlowSource>| source.delay(Duration::from_millis(200));
    let studio = Arc::new(Studio::default());
    let clock = Arc::clone(&studio);
    let with_clock = move |source: Rc<FlowSource>| delayed(source.clock("studio", clock));
    let run = |what: &str, mut app: TestApp, writer: FlowWriter, timed: bool| {
        app.advance(WHILE);
        for index in 0..8 {
            let time = 1000 + index * 20;
            let given = timed.then_some(at(time));
            write_at(&writer, index, given, &[&gray(index)]);
            studio.set(time);
            app.advance(TICK);
        }
        assert_shows(&mut app, gray(7), what);
    };

    let (domain, definition) = (Domain::new(), studio_flow(20));
    let writer = domain.writer(&definition);
    let app = domain.show_with(&definition.id, delayed);
    run("without the clock", app, writer, true);

    let (domain, definition) = (Domain::new(), studio_flow(20));
    let writer = domain.writer(&definition);
    let app = domain.show_with(&definition.id, with_clock.clone());
    run("without times", app, writer, false);

    let (domain, definition) = (Domain::new(), studio_flow(0));
    let writer = domain.writer(&definition);
    let app = domain.show_with(&definition.id, with_clock);
    run("without the history", app, writer, true);
}

#[test]
fn a_source_that_was_left_behind_catches_up() {
    let domain = Domain::new();
    let definition = flow(PixelFormat::Bgra8, Alpha::Opaque, Storage::Gpu);
    let writer = domain.writer(&definition);
    let mut app = domain.show(&definition.id);
    write(&writer, 0, &[&[10, 0, 0, 255]]);
    app.advance(WHILE);
    for index in 1..10 {
        write(&writer, index, &[&[200, 0, 0, 255]]);
    }
    app.advance(TICK * 2);
    assert_shows(&mut app, [200, 0, 0, 255], "the latest grain");
}
