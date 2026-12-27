/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::c_void;
use std::mem;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use objc2_audio_toolbox::{
    AURenderCallback, AURenderCallbackStruct, AudioComponentDescription, AudioComponentFindNext,
    AudioComponentInstanceDispose, AudioComponentInstanceNew, AudioConverterComplexInputDataProc,
    AudioConverterDispose, AudioConverterFillComplexBuffer, AudioConverterNew, AudioConverterRef,
    AudioOutputUnitStart, AudioOutputUnitStop, AudioUnit, AudioUnitElement, AudioUnitGetProperty,
    AudioUnitInitialize, AudioUnitPropertyID, AudioUnitRender, AudioUnitRenderActionFlags,
    AudioUnitScope, AudioUnitSetProperty, AudioUnitUninitialize,
    kAudioOutputUnitProperty_CurrentDevice, kAudioOutputUnitProperty_EnableIO,
    kAudioOutputUnitProperty_SetInputCallback, kAudioUnitManufacturer_Apple,
    kAudioUnitProperty_Latency, kAudioUnitProperty_MaximumFramesPerSlice,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Global,
    kAudioUnitScope_Input, kAudioUnitScope_Output, kAudioUnitSubType_HALOutput,
    kAudioUnitType_Output,
};
use objc2_core_audio::{
    AudioConvertHostTimeToNanos, AudioGetCurrentHostTime, kAudioDevicePropertyDeviceIsAlive,
    kAudioDevicePropertyNominalSampleRate, kAudioDevicePropertyStreamConfiguration,
    kAudioObjectPropertyScopeGlobal,
};

use super::macos_devices::{Listening, check, latency_frames, object_of, scope};
use crate::render::{Renderer, Samples};
use crate::{DeviceId, Direction, Error, HostTime, MAX_CHANNELS, Result, StreamConfig};

/// That of `mach_absolute_time`, in nanoseconds.
pub(crate) fn host_nanos() -> u64 {
    unsafe { AudioConvertHostTimeToNanos(AudioGetCurrentHostTime()) }
}

/// `AudioStreamBasicDescription`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

impl Format {
    fn interleaved(rate: f64, channels: usize) -> Self {
        let bytes = channels as u32 * 4;
        Self {
            rate,
            id: u32::from_be_bytes(*b"lpcm"),
            // Float and packed.
            flags: 1 | 8,
            bytes_per_packet: bytes,
            frames_per_packet: 1,
            bytes_per_frame: bytes,
            channels: channels as u32,
            bits: 32,
            reserved: 0,
        }
    }
}

/// `AudioBufferList` with a single buffer.
#[repr(C)]
struct Buffers {
    count: u32,
    first: One,
}

/// `AudioBuffer`.
#[repr(C)]
struct One {
    channels: u32,
    bytes: u32,
    data: *mut c_void,
}

impl Buffers {
    fn of(samples: &mut [f32], channels: usize) -> Self {
        Self {
            count: 1,
            first: One {
                channels: channels as u32,
                bytes: mem::size_of_val(samples) as u32,
                data: samples.as_mut_ptr().cast(),
            },
        }
    }
}

/// `AudioTimeStamp`.
#[repr(C)]
struct Stamp {
    sample: f64,
    host: u64,
    rate: f64,
    word_clock: u64,
    smpte: [u8; 24],
    flags: u32,
    reserved: u32,
}

const HOST_TIME_VALID: u32 = 2;

type RenderProc = unsafe extern "C-unwind" fn(
    NonNull<c_void>,
    NonNull<AudioUnitRenderActionFlags>,
    NonNull<Stamp>,
    u32,
    u32,
    *mut Buffers,
) -> i32;

/// A device in use. Dropping it waits for its thread to be done.
pub(crate) struct Stream {
    unit: AudioUnit,
    running: *mut Running,
    lost: Arc<AtomicBool>,
    latency: Arc<AtomicU64>,
    _listening: Listening,
}

// The unit may be used from any thread.
unsafe impl Send for Stream {}

/// What the thread of the device uses.
struct Running {
    unit: AudioUnit,
    renderer: Arc<Mutex<Renderer>>,
    channels: usize,
    /// Of what the renderer gets or makes.
    rate: u32,
    /// Between a sample at the device and its sound, in nanoseconds.
    delay: u64,
    latency: Arc<AtomicU64>,
    recorded: Vec<f32>,
    converter: Option<Converter>,
}

/// Has the system bring recorded sound to the rate of the section, which an output unit only
/// does for what it plays.
struct Converter {
    converter: AudioConverterRef,
    from: f64,
    converted: Vec<f32>,
    /// Sound that went in and did not come out yet, in seconds.
    held: f64,
}

/// An audio unit that is not in use yet, or no longer.
struct Unit(AudioUnit);

impl Unit {
    fn new() -> Result<Self> {
        let mut description = AudioComponentDescription {
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_HALOutput,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0,
        };
        let mut unit: AudioUnit = ptr::null_mut();
        let status = unsafe {
            let component =
                AudioComponentFindNext(ptr::null_mut(), NonNull::from(&mut description));
            AudioComponentInstanceNew(component, NonNull::from(&mut unit))
        };
        check(status, "create an audio unit")?;
        Ok(Self(unit))
    }

    fn set<T>(
        &self,
        property: AudioUnitPropertyID,
        (scope, element): (AudioUnitScope, AudioUnitElement),
        value: &T,
    ) -> Result<()> {
        let size = size_of::<T>() as u32;
        let value = ptr::from_ref(value).cast();
        let status = unsafe { AudioUnitSetProperty(self.0, property, scope, element, value, size) };
        check(status, "set up an audio unit")
    }

    fn get<T: Default>(
        &self,
        property: AudioUnitPropertyID,
        (scope, element): (AudioUnitScope, AudioUnitElement),
    ) -> Result<T> {
        let mut value = T::default();
        let mut size = size_of::<T>() as u32;
        let status = unsafe {
            AudioUnitGetProperty(
                self.0,
                property,
                scope,
                element,
                NonNull::from(&mut value).cast(),
                NonNull::from(&mut size),
            )
        };
        check(status, "read the setup of an audio unit")?;
        Ok(value)
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        unsafe {
            AudioUnitUninitialize(self.0);
            AudioComponentInstanceDispose(self.0);
        }
    }
}

const GLOBAL: (AudioUnitScope, AudioUnitElement) = (kAudioUnitScope_Global, 0);
/// The side of the device of what is played, and that of the app.
const PLAYED_AT_DEVICE: (AudioUnitScope, AudioUnitElement) = (kAudioUnitScope_Output, 0);
const PLAYED: (AudioUnitScope, AudioUnitElement) = (kAudioUnitScope_Input, 0);
const RECORDED_AT_DEVICE: (AudioUnitScope, AudioUnitElement) = (kAudioUnitScope_Input, 1);
const RECORDED: (AudioUnitScope, AudioUnitElement) = (kAudioUnitScope_Output, 1);

impl Stream {
    pub(crate) fn open(
        direction: Direction,
        id: &DeviceId,
        config: &StreamConfig,
        renderer: Arc<Mutex<Renderer>>,
        lost: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let device = object_of(id).ok_or_else(|| Error::System {
            context: "open an audio device".into(),
            message: "it is gone".into(),
        })?;
        let unit = Unit::new()?;
        if direction == Direction::Input {
            unit.set(kAudioOutputUnitProperty_EnableIO, RECORDED_AT_DEVICE, &1u32)?;
            unit.set(kAudioOutputUnitProperty_EnableIO, PLAYED_AT_DEVICE, &0u32)?;
        }
        unit.set(kAudioOutputUnitProperty_CurrentDevice, GLOBAL, &device)?;
        let (at_device, at_app, callback) = match direction {
            Direction::Output => (
                PLAYED_AT_DEVICE,
                PLAYED,
                (kAudioUnitProperty_SetRenderCallback, PLAYED),
            ),
            Direction::Input => (
                RECORDED_AT_DEVICE,
                RECORDED,
                (kAudioOutputUnitProperty_SetInputCallback, GLOBAL),
            ),
        };
        let own: Format = unit.get(kAudioUnitProperty_StreamFormat, at_device)?;
        let channels = (own.channels as usize).clamp(1, MAX_CHANNELS);
        let rate = f64::from(config.rate);
        let at_rate = match direction {
            Direction::Output => rate,
            Direction::Input => own.rate,
        };
        let format = Format::interleaved(at_rate, channels);
        unit.set(kAudioUnitProperty_StreamFormat, at_app, &format)?;
        let most: u32 = unit.get(kAudioUnitProperty_MaximumFramesPerSlice, GLOBAL)?;

        let (mut recorded, mut converter) = (Vec::new(), None);
        if direction == Direction::Input {
            recorded = vec![0.0; most as usize * channels];
            if own.rate != rate {
                converter = Some(Converter::new(own.rate, rate, channels, most as usize)?);
            }
        }
        let latency = Arc::new(AtomicU64::new(0));
        let running = Box::into_raw(Box::new(Running {
            unit: unit.0,
            renderer,
            channels,
            rate: config.rate,
            delay: 0,
            latency: Arc::clone(&latency),
            recorded,
            converter,
        }));
        let is_lost = Arc::new(AtomicBool::new(false));
        let tell = Arc::clone(&is_lost);
        let listener = move || {
            tell.store(true, Ordering::Relaxed);
            lost();
        };
        let properties = [
            (
                kAudioDevicePropertyDeviceIsAlive,
                kAudioObjectPropertyScopeGlobal,
            ),
            (
                kAudioDevicePropertyNominalSampleRate,
                kAudioObjectPropertyScopeGlobal,
            ),
            (kAudioDevicePropertyStreamConfiguration, scope(direction)),
        ];
        let properties = properties.map(|(selector, scope)| (device, selector, scope));
        let stream = Self {
            unit: unit.0,
            running,
            lost: is_lost,
            latency,
            _listening: Listening::new(Arc::new(listener), &properties),
        };
        // `stream` disposes of the unit from here on.
        let unit = mem::ManuallyDrop::new(unit);

        let proc: RenderProc = match direction {
            Direction::Output => play,
            Direction::Input => record,
        };
        let callback_struct = AURenderCallbackStruct {
            // The structs that are pointed to have other names here.
            inputProc: unsafe {
                mem::transmute::<Option<RenderProc>, AURenderCallback>(Some(proc))
            },
            inputProcRefCon: running.cast(),
        };
        unit.set(callback.0, callback.1, &callback_struct)?;
        check(
            unsafe { AudioUnitInitialize(unit.0) },
            "start an audio unit",
        )?;
        let in_unit: f64 = unit.get(kAudioUnitProperty_Latency, GLOBAL).unwrap_or(0.0);
        let in_device = f64::from(latency_frames(device, direction)) / own.rate;
        unsafe { (*running).delay = ((in_unit + in_device) * 1e9) as u64 };
        check(
            unsafe { AudioOutputUnitStart(unit.0) },
            "start an audio device",
        )?;
        Ok(stream)
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    pub(crate) fn latency(&self) -> Duration {
        Duration::from_nanos(self.latency.load(Ordering::Relaxed))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            AudioOutputUnitStop(self.unit);
            drop(Unit(self.unit));
            drop(Box::from_raw(self.running));
        }
    }
}

fn stamped(stamp: &Stamp) -> u64 {
    if stamp.flags & HOST_TIME_VALID != 0 {
        unsafe { AudioConvertHostTimeToNanos(stamp.host) }
    } else {
        host_nanos()
    }
}

unsafe extern "C-unwind" fn play(
    running: NonNull<c_void>,
    _: NonNull<AudioUnitRenderActionFlags>,
    stamp: NonNull<Stamp>,
    _: u32,
    frames: u32,
    buffers: *mut Buffers,
) -> i32 {
    let running = unsafe { running.cast::<Running>().as_mut() };
    let count = frames as usize * running.channels;
    let samples = unsafe {
        let One { bytes, data, .. } = (*buffers).first;
        std::slice::from_raw_parts_mut(data.cast::<f32>(), count.min(bytes as usize / 4))
    };
    let now = host_nanos();
    let time = stamped(unsafe { stamp.as_ref() }) + running.delay;
    running
        .latency
        .store(time.saturating_sub(now), Ordering::Relaxed);
    let Ok(mut renderer) = running.renderer.try_lock() else {
        samples.fill(0.0);
        return 0;
    };
    let frames = samples.len() / running.channels;
    let output = Samples {
        samples,
        channels: running.channels,
    };
    let times = (HostTime::from_nanos(time), HostTime::from_nanos(now));
    renderer.render(None, Some(output), frames, times);
    0
}

unsafe extern "C-unwind" fn record(
    running: NonNull<c_void>,
    flags: NonNull<AudioUnitRenderActionFlags>,
    stamp: NonNull<Stamp>,
    bus: u32,
    frames: u32,
    _: *mut Buffers,
) -> i32 {
    let running = unsafe { running.cast::<Running>().as_mut() };
    let channels = running.channels;
    let count = frames as usize * channels;
    let Some(recorded) = running.recorded.get_mut(..count) else {
        return 0;
    };
    let mut buffers = Buffers::of(recorded, channels);
    let status = unsafe {
        AudioUnitRender(
            running.unit,
            flags.as_ptr(),
            stamp.cast(),
            bus,
            frames,
            NonNull::from(&mut buffers).cast(),
        )
    };
    if status != 0 {
        return status;
    }
    let now = host_nanos();
    let mut time = stamped(unsafe { stamp.as_ref() }).saturating_sub(running.delay);
    running
        .latency
        .store(now.saturating_sub(time), Ordering::Relaxed);
    let mut samples = &*recorded;
    if let Some(converter) = &mut running.converter {
        time = time.saturating_sub((converter.held.max(0.0) * 1e9) as u64);
        samples = converter.convert(recorded, channels, running.rate);
    }
    if let Ok(mut renderer) = running.renderer.try_lock() {
        let frames = samples.len() / channels;
        let input = Samples { samples, channels };
        let times = (HostTime::from_nanos(time), HostTime::from_nanos(now));
        renderer.render(Some(input), None, frames, times);
    }
    0
}

/// What [`supply`] gives to a converter.
struct Given {
    buffers: Buffers,
    frames: u32,
}

type SupplyProc = unsafe extern "C-unwind" fn(
    AudioConverterRef,
    NonNull<u32>,
    NonNull<Buffers>,
    *mut *mut c_void,
    *mut c_void,
) -> i32;

/// Says that there is no more for now, which is no error.
const NO_MORE: i32 = i32::from_be_bytes(*b"more");

impl Converter {
    fn new(from: f64, to: f64, channels: usize, most: usize) -> Result<Self> {
        let mut source = Format::interleaved(from, channels);
        let mut target = Format::interleaved(to, channels);
        let mut converter: AudioConverterRef = ptr::null_mut();
        let status = unsafe {
            AudioConverterNew(
                NonNull::from(&mut source).cast(),
                NonNull::from(&mut target).cast(),
                NonNull::from(&mut converter),
            )
        };
        check(status, "create an audio converter")?;
        let most = (most as f64 * to / from) as usize + 256;
        Ok(Self {
            converter,
            from,
            converted: vec![0.0; most * channels],
            held: 0.0,
        })
    }

    fn convert(&mut self, samples: &mut [f32], channels: usize, rate: u32) -> &[f32] {
        let frames = samples.len() / channels;
        let mut given = Given {
            buffers: Buffers::of(samples, channels),
            frames: frames as u32,
        };
        let mut made = (self.converted.len() / channels) as u32;
        let mut buffers = Buffers::of(&mut self.converted, channels);
        let status = unsafe {
            AudioConverterFillComplexBuffer(
                self.converter,
                mem::transmute::<Option<SupplyProc>, AudioConverterComplexInputDataProc>(Some(
                    supply,
                )),
                (&raw mut given).cast(),
                NonNull::from(&mut made),
                NonNull::from(&mut buffers).cast(),
                ptr::null_mut(),
            )
        };
        if status != 0 && status != NO_MORE {
            made = 0;
        }
        self.held += frames as f64 / self.from - f64::from(made) / f64::from(rate);
        &self.converted[..made as usize * channels]
    }
}

unsafe extern "C-unwind" fn supply(
    _: AudioConverterRef,
    frames: NonNull<u32>,
    buffers: NonNull<Buffers>,
    _: *mut *mut c_void,
    given: *mut c_void,
) -> i32 {
    let given = unsafe { &mut *given.cast::<Given>() };
    unsafe { frames.write(given.frames) };
    if given.frames == 0 {
        return NO_MORE;
    }
    // The converter takes all it is given, even if that is more than it asked for.
    given.frames = 0;
    let One { bytes, data, .. } = given.buffers.first;
    unsafe {
        (*buffers.as_ptr()).first.bytes = bytes;
        (*buffers.as_ptr()).first.data = data;
    }
    0
}

impl Drop for Converter {
    fn drop(&mut self) {
        unsafe { AudioConverterDispose(self.converter) };
    }
}
