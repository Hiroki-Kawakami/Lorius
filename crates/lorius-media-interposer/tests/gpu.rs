/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(target_os = "macos")]

mod common;

use lorius_media_interposer::os::macos::SurfaceExt;
use lorius_media_interposer::{
    Alpha, ChromaSiting, ColorSpace, Error, FlowDefinition, FlowId, FlowKind, FlowWriter,
    IndexMode, PixelFormat, Storage, Surface, VideoFormat, Yuv, YuvMatrix, YuvRange,
};
use objc2_io_surface::IOSurfaceLockOptions;

use common::*;

const PIXEL_FORMATS: [PixelFormat; 5] = [
    PixelFormat::Rgba8,
    PixelFormat::Bgra8,
    PixelFormat::Nv12,
    PixelFormat::P010,
    PixelFormat::P210,
];

fn format(width: u32, height: u32, pixel_format: PixelFormat) -> VideoFormat {
    VideoFormat {
        width,
        height,
        pixel_format,
        alpha: Alpha::Opaque,
        color: ColorSpace::BT709,
        yuv: pixel_format.has_chroma().then_some(Yuv {
            matrix: YuvMatrix::Bt709,
            range: YuvRange::Limited,
            siting: ChromaSiting::Left,
        }),
    }
}

fn video_flow(format: VideoFormat, storage: Storage) -> FlowDefinition {
    FlowDefinition {
        id: FlowId::random(),
        kind: FlowKind::Video(format),
        storage,
        max_hold: 2,
        index: IndexMode::Sequential,
        grain_rate: None,
    }
}

/// What grain `index` holds, as in host memory.
fn packed(index: u64, format: &VideoFormat) -> Vec<u8> {
    (0..format.size())
        .map(|at| (index as usize * 7 + at * 3 + at / 251) as u8)
        .collect()
}

/// Reads or writes the surface through the platform object, honoring its row padding. `row` is
/// given where the row is in host memory.
fn with_rows(surface: &Surface, read_only: bool, mut row: impl FnMut(usize, &mut [u8])) {
    let io = surface.io_surface();
    let options = if read_only {
        IOSurfaceLockOptions::ReadOnly
    } else {
        IOSurfaceLockOptions::empty()
    };
    assert_eq!(unsafe { io.lock(options, std::ptr::null_mut()) }, 0);
    let planar = io.plane_count() > 0;
    for (i, plane) in surface.format().planes().iter().enumerate() {
        let (base, stride) = if planar {
            (io.base_address_of_plane(i), io.bytes_per_row_of_plane(i))
        } else {
            (io.base_address(), io.bytes_per_row())
        };
        let base = base.as_ptr().cast::<u8>();
        for y in 0..plane.height as usize {
            row(plane.offset + y * plane.bytes_per_row(), unsafe {
                std::slice::from_raw_parts_mut(base.add(y * stride), plane.bytes_per_row())
            });
        }
    }
    unsafe { io.unlock(options, std::ptr::null_mut()) };
}

fn surface_bytes(surface: &Surface) -> Vec<u8> {
    let mut bytes = Vec::new();
    with_rows(surface, true, |_, row| bytes.extend_from_slice(row));
    bytes
}

fn write_surface(writer: &FlowWriter, index: u64) {
    let grain = writer.open_grain(index).unwrap();
    let surface = grain.surface();
    let image = packed(index, surface.format());
    with_rows(surface, false, |at, row| {
        row.copy_from_slice(&image[at..at + row.len()])
    });
    grain.commit();
}

#[test]
fn gpu_grains_are_read_as_surfaces_and_bytes() {
    for pixel_format in PIXEL_FORMATS {
        for (width, height) in [(64, 16), (17, 5)] {
            let format = format(width, height, pixel_format);
            let d = video_flow(format, Storage::Gpu);
            let (_domain, _instance, writer, reader) = open(&d);
            for index in 0..5 {
                write_surface(&writer, index);
                let grain = reader.get_grain(index, SECOND).unwrap();
                let expected = packed(index, &format);
                assert_eq!(grain.payload().unwrap(), expected, "{format:?}");
                let surface = grain.surface().unwrap();
                assert_eq!(surface.format(), &format);
                assert_eq!(surface_bytes(surface), expected, "{format:?}");
            }
        }
    }
}

#[test]
fn held_gpu_grains_outlive_their_writer() {
    let format = format(32, 8, PixelFormat::Rgba8);
    let d = video_flow(format, Storage::Gpu);
    let (_domain, _instance, writer, reader) = open(&d);
    write_surface(&writer, 0);
    let grain = reader.get_grain(0, SECOND).unwrap();
    drop(writer);
    let expected = packed(0, &format);
    assert_eq!(surface_bytes(grain.surface().unwrap()), expected);
    assert_eq!(grain.payload().unwrap(), expected);
}

#[test]
fn readers_share_the_writers_surfaces() {
    let d = video_flow(format(32, 8, PixelFormat::Nv12), Storage::Gpu);
    let (_domain, _instance, writer, reader) = open(&d);
    let grain = writer.open_grain(0).unwrap();
    let id = grain.surface().io_surface().id();
    grain.commit();
    let read = reader.get_grain(0, SECOND).unwrap();
    assert_eq!(read.surface().unwrap().io_surface().id(), id);
}

#[test]
fn host_grains_are_read_as_surfaces() {
    for pixel_format in PIXEL_FORMATS {
        let format = format(17, 5, pixel_format);
        let d = video_flow(format, Storage::Host);
        let (_domain, _instance, writer, reader) = open(&d);
        for index in 0..5 {
            let image = packed(index, &format);
            let mut grain = writer.open_grain(index).unwrap();
            grain.payload_mut().copy_from_slice(&image);
            grain.commit();
            let read = reader.get_grain(index, SECOND).unwrap();
            assert_eq!(surface_bytes(read.surface().unwrap()), image, "{format:?}");
        }
    }
}

#[test]
fn data_flows_have_no_surfaces() {
    let d = data_flow(64, 2);
    let (_domain, _instance, writer, reader) = open(&d);
    write(&writer, 0);
    assert!(matches!(
        reader.get_grain(0, SECOND).unwrap().surface(),
        Err(Error::Unsupported(_))
    ));
}

const CROSS_PROCESS_GRAINS: u64 = 20;

#[test]
fn gpu_grains_cross_processes() {
    for pixel_format in [PixelFormat::Rgba8, PixelFormat::P010] {
        let d = video_flow(format(640, 360, pixel_format), Storage::Gpu);
        let domain = TempDomain::new();
        let instance = domain.instance();
        let (writer, _) = instance.create_flow_writer(&d).unwrap();

        let mut child = ChildProcess::spawn("cross_process_gpu_reader", &domain, &d.id);
        child.wait_for("ready");
        for index in 0..CROSS_PROCESS_GRAINS {
            write_surface(&writer, index);
            child.wait_for(&format!("checked {index}"));
        }
        assert!(child.child.wait().unwrap().success());
    }
}

/// Run by `gpu_grains_cross_processes` in a child process: checks every grain as bytes and as
/// a surface.
#[test]
#[ignore]
fn cross_process_gpu_reader() {
    let Some((instance, id)) = child_flow() else {
        return;
    };
    let reader = instance.create_flow_reader(&id).unwrap();
    println!("ready");
    for index in 0..CROSS_PROCESS_GRAINS {
        let grain = reader.get_grain(index, 5 * SECOND).unwrap();
        let surface = grain.surface().unwrap();
        let expected = packed(index, surface.format());
        assert!(
            grain.payload().unwrap() == expected,
            "grain {index} differs"
        );
        assert!(
            surface_bytes(surface) == expected,
            "surface of grain {index} differs"
        );
        println!("checked {index}");
    }
}
