/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What an audio callback may call does not allocate.

#![cfg(any(target_os = "macos", windows))]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use lorius_media_interposer::{Error, MediaTime, SampleFormat, Samples, SamplesMut};

use common::*;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn reading_and_writing_samples_does_not_allocate() {
    let d = audio_flow(SampleFormat::Float32, 4800);
    let (_domain, _instance, mut writer, reader) = open_audio(&d);
    let block = [0.25f32; 960];
    let mut heard = [0f32; 960];
    let before = ALLOCATIONS.get();
    for round in 0..100 {
        let index = round * 480;
        let time = MediaTime::from_nanos(round * 10_000_000);
        writer
            .write(index, Some(time), Samples::Interleaved(&block))
            .unwrap();
        let into = SamplesMut::Interleaved(&mut heard);
        reader.read_non_blocking(index, into).unwrap();
        let into = SamplesMut::Interleaved(&mut heard);
        assert_eq!(reader.read_at_non_blocking(time, into).unwrap(), index);
        let into = SamplesMut::Interleaved(&mut heard);
        assert!(matches!(
            reader.read_non_blocking(index + 480, into),
            Err(Error::SamplesNotReady(_))
        ));
        reader.time_of(index).unwrap();
    }
    assert_eq!(ALLOCATIONS.get() - before, 0);
    assert_eq!(heard, block);
}
