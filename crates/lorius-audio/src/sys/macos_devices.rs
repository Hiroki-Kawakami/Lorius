/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::mem::{self, MaybeUninit};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError};

use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize,
    AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertyScope,
    AudioObjectPropertySelector, AudioObjectRemovePropertyListener, AudioObjectSetPropertyData,
    kAudioDevicePropertyDeviceUID, kAudioDevicePropertyLatency, kAudioDevicePropertyStreams,
    kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDefaultOutputDevice,
    kAudioHardwarePropertyDevices, kAudioHardwarePropertyRunLoop,
    kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput,
    kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject, kAudioStreamPropertyLatency,
};
use objc2_core_foundation::{CFRetained, CFString};

use crate::{Device, DeviceId, DeviceInfo, Direction, Error, Result};

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
const GLOBAL: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal;

pub(super) fn check(status: i32, context: &str) -> Result<()> {
    if status == 0 {
        return Ok(());
    }
    let letters = status.to_be_bytes();
    let message = match std::str::from_utf8(&letters) {
        Ok(letters) if letters.chars().all(|c| c.is_ascii_graphic()) => {
            format!("error '{letters}'")
        }
        _ => format!("error {status}"),
    };
    Err(Error::System {
        context: context.to_owned(),
        message,
    })
}

pub(super) fn scope(direction: Direction) -> AudioObjectPropertyScope {
    match direction {
        Direction::Output => kAudioObjectPropertyScopeOutput,
        Direction::Input => kAudioObjectPropertyScopeInput,
    }
}

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// A property of a type that any bits make a value of.
fn get<T: Copy>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Result<T> {
    let mut address = address(selector, scope);
    let mut size = size_of::<T>() as u32;
    let mut value = MaybeUninit::<T>::zeroed();
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    check(status, "read a property of an audio device")?;
    Ok(unsafe { value.assume_init() })
}

fn get_all(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Result<Vec<AudioObjectID>> {
    let mut address = address(selector, scope);
    let mut size = 0;
    let context = "read a list of audio devices";
    let status = unsafe {
        AudioObjectGetPropertyDataSize(
            object,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
        )
    };
    check(status, context)?;
    let mut all = vec![0; size as usize / size_of::<AudioObjectID>()];
    if all.is_empty() {
        return Ok(all);
    }
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&mut address),
            0,
            ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(all.as_mut_slice()).cast(),
        )
    };
    check(status, context)?;
    all.truncate(size as usize / size_of::<AudioObjectID>());
    Ok(all)
}

fn get_string(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Result<String> {
    let string: *mut CFString = get(object, selector, GLOBAL)?;
    let string = NonNull::new(string).map(|string| unsafe { CFRetained::from_raw(string) });
    Ok(string.map(|string| string.to_string()).unwrap_or_default())
}

fn default_device(direction: Direction) -> Option<AudioObjectID> {
    let selector = match direction {
        Direction::Output => kAudioHardwarePropertyDefaultOutputDevice,
        Direction::Input => kAudioHardwarePropertyDefaultInputDevice,
    };
    let device: AudioObjectID = get(SYSTEM, selector, GLOBAL).ok()?;
    (device != 0).then_some(device)
}

fn streams(device: AudioObjectID, direction: Direction) -> Vec<AudioObjectID> {
    get_all(device, kAudioDevicePropertyStreams, scope(direction)).unwrap_or_default()
}

pub(crate) fn devices(direction: Direction) -> Result<Vec<DeviceInfo>> {
    let default = default_device(direction);
    let mut found = Vec::new();
    for device in get_all(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL)? {
        if streams(device, direction).is_empty() {
            continue;
        }
        // One that goes away meanwhile is left out.
        let id = get_string(device, kAudioDevicePropertyDeviceUID);
        let name = get_string(device, kAudioObjectPropertyName);
        if let (Ok(id), Ok(name)) = (id, name) {
            found.push(DeviceInfo {
                id: DeviceId(id),
                name,
                is_default: Some(device) == default,
            });
        }
    }
    Ok(found)
}

pub(crate) fn resolve(direction: Direction, device: &Device) -> Option<DeviceId> {
    match device {
        Device::Default => {
            let id = get_string(default_device(direction)?, kAudioDevicePropertyDeviceUID);
            id.ok().map(DeviceId)
        }
        Device::Id(id) => {
            let object = object_of(id)?;
            (!streams(object, direction).is_empty()).then(|| id.clone())
        }
    }
}

pub(super) fn object_of(id: &DeviceId) -> Option<AudioObjectID> {
    let string = CFString::from_str(id.as_str());
    let string: *const CFString = &*string;
    let mut address = address(kAudioHardwarePropertyTranslateUIDToDevice, GLOBAL);
    let mut size = size_of::<AudioObjectID>() as u32;
    let mut device: AudioObjectID = 0;
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM,
            NonNull::from(&mut address),
            size_of::<*const CFString>() as u32,
            (&raw const string).cast(),
            NonNull::from(&mut size),
            NonNull::from(&mut device).cast(),
        )
    };
    (status == 0 && device != 0).then_some(device)
}

/// Frames of the device between the time that it tells for a sample and that sample itself.
pub(super) fn latency_frames(device: AudioObjectID, direction: Direction) -> u32 {
    let of_device: u32 = get(device, kAudioDevicePropertyLatency, scope(direction)).unwrap_or(0);
    let stream = streams(device, direction).first().copied();
    let of_stream = stream.map(|stream| get(stream, kAudioStreamPropertyLatency, GLOBAL));
    of_device + of_stream.and_then(Result::ok).unwrap_or(0)
}

type Listener = Arc<dyn Fn() + Send + Sync>;

/// By number, as a call may still be on its way when its listener was removed.
static LISTENERS: Mutex<BTreeMap<usize, Listener>> = Mutex::new(BTreeMap::new());

/// Calls a function on a thread of the system when a property changes.
pub(super) struct Listening {
    number: usize,
    properties: Vec<(AudioObjectID, AudioObjectPropertyAddress)>,
}

impl Listening {
    pub(super) fn new(
        listener: Listener,
        properties: &[(
            AudioObjectID,
            AudioObjectPropertySelector,
            AudioObjectPropertyScope,
        )],
    ) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        static OWN_THREAD: Once = Once::new();
        // Else the calls come on the main thread, and only while that runs a loop.
        OWN_THREAD.call_once(|| {
            let mut address = address(kAudioHardwarePropertyRunLoop, GLOBAL);
            let none: *mut c_void = ptr::null_mut();
            let status = unsafe {
                AudioObjectSetPropertyData(
                    SYSTEM,
                    NonNull::from(&mut address),
                    0,
                    ptr::null(),
                    size_of::<*mut c_void>() as u32,
                    NonNull::from(&none).cast(),
                )
            };
            if let Err(e) = check(status, "listen to audio devices") {
                eprintln!("[audio] {e}");
            }
        });
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.insert(number, listener);
        drop(listeners);
        let mut listening = Self {
            number,
            properties: Vec::new(),
        };
        for &(object, selector, scope) in properties {
            let mut address = address(selector, scope);
            let status = unsafe {
                AudioObjectAddPropertyListener(
                    object,
                    NonNull::from(&mut address),
                    Some(changed),
                    number as *mut c_void,
                )
            };
            match check(status, "listen to an audio device") {
                Ok(()) => listening.properties.push((object, address)),
                Err(e) => eprintln!("[audio] {e}"),
            }
        }
        listening
    }
}

unsafe extern "C-unwind" fn changed(
    _: AudioObjectID,
    _: u32,
    _: NonNull<AudioObjectPropertyAddress>,
    number: *mut c_void,
) -> i32 {
    let listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
    let listener = listeners.get(&(number as usize)).cloned();
    drop(listeners);
    if let Some(listener) = listener {
        listener();
    }
    0
}

impl Drop for Listening {
    fn drop(&mut self) {
        for (object, mut address) in mem::take(&mut self.properties) {
            // Fails if the device is gone, and then there is nothing to remove.
            unsafe {
                AudioObjectRemovePropertyListener(
                    object,
                    NonNull::from(&mut address),
                    Some(changed),
                    self.number as *mut c_void,
                )
            };
        }
        let mut listeners = LISTENERS.lock().unwrap_or_else(PoisonError::into_inner);
        listeners.remove(&self.number);
    }
}

/// Calls a function when devices come, go or become the default.
pub(crate) struct Watch(#[allow(dead_code)] Listening);

impl Watch {
    pub(crate) fn new(changed: impl Fn() + Send + Sync + 'static) -> Self {
        let properties = [
            kAudioHardwarePropertyDevices,
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioHardwarePropertyDefaultInputDevice,
        ];
        let properties = properties.map(|selector| (SYSTEM, selector, GLOBAL));
        Self(Listening::new(Arc::new(changed), &properties))
    }
}
