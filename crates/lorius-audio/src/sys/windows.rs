/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, ERROR_TIMEOUT, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    IAudioCaptureClient, IAudioClient, IAudioClock, IAudioRenderClient, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent,
    WaitForSingleObject,
};
use windows_core::{HSTRING, w};

use super::windows_devices::{enumerator, failed};
use crate::render::{Renderer, Samples};
use crate::{DeviceId, Direction, Error, HostTime, MAX_CHANNELS, Result, StreamConfig};

/// What the device has in advance, in units of 100 ns.
const BUFFER: i64 = 200_000;
/// After so much sound, in seconds, a device that does not tell its position plays all the same.
const WITHOUT_POSITION: f64 = 0.5;
/// A device that asks for nothing for so long is taken to be lost.
const SILENT_FOR: Duration = Duration::from_secs(2);

/// That of `QueryPerformanceCounter`, in nanoseconds.
pub(crate) fn host_nanos() -> u64 {
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // Neither call fails on systems since Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        frequency.max(1) as u64
    });
    let mut count = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut count) };
    (count as u128 * 1_000_000_000 / u128::from(frequency)) as u64
}

/// A device in use. Dropping it waits for its thread to be done.
pub(crate) struct Stream {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    event: Event,
    stop: AtomicBool,
    lost: AtomicBool,
    latency: AtomicU64,
}

struct Event(HANDLE);

// Events are for use by several threads.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Stream {
    pub(crate) fn open(
        direction: Direction,
        id: &DeviceId,
        config: &StreamConfig,
        renderer: Arc<Mutex<Renderer>>,
        lost: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self> {
        let event = unsafe { CreateEventW(None, false, false, None) };
        let shared = Arc::new(Shared {
            event: Event(event.map_err(failed("create an event"))?),
            stop: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            latency: AtomicU64::new(0),
        });
        let (id, rate, of_thread) = (id.clone(), config.rate, Arc::clone(&shared));
        let (opened, wait) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("lorius-audio-device".into())
            .spawn(move || {
                let client = match Client::open(direction, &id, rate, &of_thread) {
                    Ok(client) => client,
                    Err(e) => {
                        let _ = opened.send(Err(e));
                        return;
                    }
                };
                let _ = opened.send(Ok(()));
                if let Err(e) = client.run(&renderer, &of_thread) {
                    eprintln!("[audio] a device stopped: {}", e.message().trim());
                    of_thread.lost.store(true, Ordering::Relaxed);
                    lost();
                }
            })
            .map_err(|e| Error::System {
                context: "start a thread".into(),
                message: e.to_string(),
            })?;
        let stream = Self {
            shared,
            thread: Some(thread),
        };
        wait.recv().unwrap_or(Err(Error::Closed))?;
        Ok(stream)
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.shared.lost.load(Ordering::Relaxed)
    }

    pub(crate) fn latency(&self) -> Duration {
        Duration::from_nanos(self.shared.latency.load(Ordering::Relaxed))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let _ = unsafe { SetEvent(self.shared.event.0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the thread of a device uses.
struct Client {
    client: IAudioClient,
    service: Service,
    channels: usize,
    rate: u32,
}

enum Service {
    Render {
        client: IAudioRenderClient,
        clock: IAudioClock,
        /// Of `clock`, in each second.
        frequency: u64,
        size: u32,
    },
    Capture(IAudioCaptureClient),
}

impl Client {
    fn open(direction: Direction, id: &DeviceId, rate: u32, shared: &Shared) -> Result<Self> {
        let enumerator = enumerator()?;
        let open = || unsafe {
            let device = enumerator.GetDevice(&HSTRING::from(id.as_str()))?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let own = client.GetMixFormat()?;
            let format = format(own, rate);
            CoTaskMemFree(Some(own.cast_const().cast()));
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER,
                0,
                (&raw const format).cast(),
                None,
            )?;
            client.SetEventHandle(shared.event.0)?;
            let service = match direction {
                Direction::Output => {
                    let clock: IAudioClock = client.GetService()?;
                    Service::Render {
                        client: client.GetService()?,
                        frequency: clock.GetFrequency()?,
                        clock,
                        size: client.GetBufferSize()?,
                    }
                }
                Direction::Input => Service::Capture(client.GetService()?),
            };
            Ok(Self {
                client,
                service,
                channels: usize::from(format.Format.nChannels),
                rate,
            })
        };
        open().map_err(failed("open an audio device"))
    }

    fn run(&self, renderer: &Mutex<Renderer>, shared: &Shared) -> windows_core::Result<()> {
        let mut index = 0;
        // Without it the thread runs as others do, which is enough while there is little load.
        let task = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) };
        let done = match &self.service {
            Service::Render { .. } => self.play(renderer, shared),
            Service::Capture(client) => self.record(client, renderer, shared),
        };
        let _ = unsafe { self.client.Stop() };
        if let Ok(task) = task {
            let _ = unsafe { AvRevertMmThreadCharacteristics(task) };
        }
        done
    }

    /// Waits for the device. Returns false when the thread should end.
    fn wait(&self, shared: &Shared) -> windows_core::Result<bool> {
        let timeout = SILENT_FOR.as_millis() as u32;
        let waited = unsafe { WaitForSingleObject(shared.event.0, timeout) };
        if shared.stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if waited != WAIT_OBJECT_0 {
            return Err(ERROR_TIMEOUT.to_hresult().into());
        }
        Ok(true)
    }

    fn play(&self, renderer: &Mutex<Renderer>, shared: &Shared) -> windows_core::Result<()> {
        let Service::Render {
            client,
            clock,
            frequency,
            size,
        } = &self.service
        else {
            return Ok(());
        };
        let mut written = 0u64;
        let mut started = false;
        loop {
            if started && !self.wait(shared)? {
                return Ok(());
            }
            let frames = size - unsafe { self.client.GetCurrentPadding()? };
            if frames > 0 {
                let now = host_nanos();
                let time = written as f64 / f64::from(self.rate);
                let (mut position, mut at) = (0, 0);
                unsafe { clock.GetPosition(&mut position, Some(&mut at))? };
                // There is no position until the device plays, and how long that takes is not
                // known. The nodes wait for it, as they would get wrong times.
                let plays = position > 0 || time > WITHOUT_POSITION;
                let time = if position > 0 {
                    let ahead = time - position as f64 / *frequency as f64;
                    (at * 100).saturating_add_signed((ahead * 1e9) as i64)
                } else {
                    now + (f64::from(size - frames) / f64::from(self.rate) * 1e9) as u64
                };
                let latency = time.saturating_sub(now);
                shared.latency.store(latency, Ordering::Relaxed);
                let count = frames as usize * self.channels;
                let samples = unsafe {
                    let data = client.GetBuffer(frames)?;
                    std::slice::from_raw_parts_mut(data.cast::<f32>(), count)
                };
                match renderer.try_lock() {
                    Ok(mut renderer) if plays => {
                        let output = Samples {
                            samples,
                            channels: self.channels,
                        };
                        let times = (HostTime::from_nanos(time), HostTime::from_nanos(now));
                        renderer.render(None, Some(output), frames as usize, times);
                    }
                    _ => samples.fill(0.0),
                }
                unsafe { client.ReleaseBuffer(frames, 0)? };
                written += u64::from(frames);
            }
            if !started {
                unsafe { self.client.Start()? };
                started = true;
            }
        }
    }

    fn record(
        &self,
        client: &IAudioCaptureClient,
        renderer: &Mutex<Renderer>,
        shared: &Shared,
    ) -> windows_core::Result<()> {
        let mut silence = Vec::new();
        unsafe { self.client.Start()? };
        while self.wait(shared)? {
            while unsafe { client.GetNextPacketSize()? } > 0 {
                let mut data = ptr::null_mut();
                let (mut frames, mut flags, mut at) = (0, 0, 0);
                unsafe {
                    client.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut at))?;
                }
                let now = host_nanos();
                let time = at * 100;
                shared
                    .latency
                    .store(now.saturating_sub(time), Ordering::Relaxed);
                let count = frames as usize * self.channels;
                let samples = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    silence.resize(count.max(silence.len()), 0.0);
                    &silence[..count]
                } else {
                    unsafe { std::slice::from_raw_parts(data.cast::<f32>(), count) }
                };
                if let Ok(mut renderer) = renderer.try_lock() {
                    let input = Samples {
                        samples,
                        channels: self.channels,
                    };
                    let times = (HostTime::from_nanos(time), HostTime::from_nanos(now));
                    renderer.render(Some(input), None, frames as usize, times);
                }
                unsafe { client.ReleaseBuffer(frames)? };
            }
        }
        Ok(())
    }
}

/// `own` as `f32` at `rate`.
///
/// # Safety
/// `own` points to a format as the system gives it.
unsafe fn format(own: *const WAVEFORMATEX, rate: u32) -> WAVEFORMATEXTENSIBLE {
    let base = unsafe { own.read_unaligned() };
    let channels = base.nChannels.clamp(1, MAX_CHANNELS as u16);
    let mask = if u32::from(base.wFormatTag) == WAVE_FORMAT_EXTENSIBLE {
        unsafe { own.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() }.dwChannelMask
    } else {
        0
    };
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(channels) * 4,
            nBlockAlign: channels * 4,
            wBitsPerSample: 32,
            cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: mask,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}
