/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::Once;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IMMDevice, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture, eConsole,
    eRender,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSCTX_ALL, CoCreateInstance, CoIncrementMTAUsage, CoTaskMemFree, STGM_READ,
};
use windows_core::{HSTRING, PCWSTR, PWSTR, implement};

use crate::{Device, DeviceId, DeviceInfo, Direction, Error, Result};

pub(super) fn failed(context: &str) -> impl FnOnce(windows_core::Error) -> Error {
    move |e| Error::System {
        context: context.to_owned(),
        message: e.message().trim().to_owned(),
    }
}

pub(super) fn enumerator() -> Result<IMMDeviceEnumerator> {
    static COM: Once = Once::new();
    // Threads that did not set up COM themselves can use it from here on.
    COM.call_once(|| {
        if let Err(e) = unsafe { CoIncrementMTAUsage() } {
            eprintln!("[audio] COM could not be set up: {e}");
        }
    });
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .map_err(failed("look for audio devices"))
}

fn data_flow(direction: Direction) -> EDataFlow {
    match direction {
        Direction::Output => eRender,
        Direction::Input => eCapture,
    }
}

fn take_string(string: PWSTR) -> String {
    let text = unsafe { string.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(string.0.cast())) };
    text
}

fn id_of(device: &IMMDevice) -> windows_core::Result<DeviceId> {
    unsafe { device.GetId() }.map(|id| DeviceId(take_string(id)))
}

fn name_of(device: &IMMDevice) -> windows_core::Result<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let name = store.GetValue(&PKEY_Device_FriendlyName)?;
        PropVariantToStringAlloc(&name).map(take_string)
    }
}

fn default_device(enumerator: &IMMDeviceEnumerator, direction: Direction) -> Option<DeviceId> {
    // Fails where there is no device at all.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(data_flow(direction), eConsole) };
    id_of(&device.ok()?).ok()
}

pub(crate) fn devices(direction: Direction) -> Result<Vec<DeviceInfo>> {
    let enumerator = enumerator()?;
    let default = default_device(&enumerator, direction);
    let all = || unsafe {
        let all = enumerator.EnumAudioEndpoints(data_flow(direction), DEVICE_STATE_ACTIVE)?;
        let count = all.GetCount()?;
        Ok((0..count).filter_map(|i| all.Item(i).ok()).collect())
    };
    let all: Vec<IMMDevice> = all().map_err(failed("list the audio devices"))?;
    // One that goes away meanwhile is left out.
    let infos = all.iter().filter_map(|device| {
        let (id, name) = (id_of(device).ok()?, name_of(device).ok()?);
        Some(DeviceInfo {
            is_default: Some(&id) == default.as_ref(),
            id,
            name,
        })
    });
    Ok(infos.collect())
}

pub(crate) fn resolve(direction: Direction, device: &Device) -> Option<DeviceId> {
    let enumerator = enumerator().ok()?;
    match device {
        Device::Default => default_device(&enumerator, direction),
        Device::Id(id) => {
            let device = unsafe { enumerator.GetDevice(&HSTRING::from(id.as_str())) }.ok()?;
            let state = unsafe { device.GetState() }.ok()?;
            (state == DEVICE_STATE_ACTIVE).then(|| id.clone())
        }
    }
}

/// Calls a function when devices come, go or become the default.
pub(crate) struct Watch(Option<(IMMDeviceEnumerator, IMMNotificationClient)>);

impl Watch {
    pub(crate) fn new(changed: impl Fn() + Send + Sync + 'static) -> Self {
        let watch = || {
            let enumerator = enumerator()?;
            let client: IMMNotificationClient = Client(Box::new(changed)).into();
            unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }
                .map_err(failed("listen to audio devices"))?;
            Ok((enumerator, client))
        };
        Self(match watch() {
            Ok(watch) => Some(watch),
            Err(e) => {
                let e: Error = e;
                eprintln!("[audio] {e}");
                None
            }
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((enumerator, client)) = &self.0 {
            let _ = unsafe { enumerator.UnregisterEndpointNotificationCallback(client) };
        }
    }
}

#[implement(IMMNotificationClient)]
struct Client(Box<dyn Fn() + Send + Sync>);

impl IMMNotificationClient_Impl for Client_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows_core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows_core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows_core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows_core::Result<()> {
        (self.0)();
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows_core::Result<()> {
        Ok(())
    }
}
