//! Explicitly selected WASAPI microphone and system loopback input.

use std::collections::VecDeque;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE_ACTIVE,
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, STGM_READ,
};
use windows::core::PCWSTR;

use crate::single_instance::to_wide;
use crate::{Win32Error, Win32Result};

pub const PCM_RATE: usize = 48_000;
pub const PCM_CHANNELS: usize = 2;

pub fn available_endpoints(playback: bool) -> Win32Result<Vec<(String, String)>> {
    let _com = crate::raii::ComStaGuard::init();
    let enumerate = || -> windows::core::Result<_> {
        // SAFETY: The endpoint interfaces and allocations stay on this initialized thread.
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
            let endpoints = enumerator.EnumAudioEndpoints(
                if playback { eRender } else { eCapture },
                DEVICE_STATE_ACTIVE,
            )?;
            let count = endpoints.GetCount()?;
            let mut choices = Vec::with_capacity(count as usize);
            for index in 0..count {
                let device = endpoints.Item(index)?;
                let id_ptr = device.GetId()?;
                let id = id_ptr.to_string();
                CoTaskMemFree(Some(id_ptr.0.cast()));
                let Ok(id) = id else { continue };
                let name = (|| {
                    let store = device.OpenPropertyStore(STGM_READ).ok()?;
                    let mut value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
                    let name_ptr = PropVariantToStringAlloc(&value);
                    let _ = PropVariantClear(&mut value);
                    let name_ptr = name_ptr.ok()?;
                    let name = name_ptr.to_string();
                    CoTaskMemFree(Some(name_ptr.0.cast()));
                    name.ok()
                })()
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| id.clone());
                choices.push((id, name));
            }
            choices.sort_by(|left, right| left.1.cmp(&right.1).then(left.0.cmp(&right.0)));
            Ok(choices)
        }
    };
    enumerate().map_err(|err| failure("list recording audio devices", err))
}

pub struct PcmSource {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    pending: VecDeque<i16>,
    gain: f32,
    active: bool,
}

impl PcmSource {
    pub fn open(loopback: bool, device_id: &str, gain: f32) -> Win32Result<Self> {
        let setup = || -> windows::core::Result<_> {
            // SAFETY: All COM interfaces are constructed, started and polled on one initialized recording worker.
            unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
                let device = if device_id.is_empty() {
                    devices.GetDefaultAudioEndpoint(
                        if loopback { eRender } else { eCapture },
                        eConsole,
                    )?
                } else {
                    let name = to_wide(device_id);
                    devices.GetDevice(PCWSTR(name.as_ptr()))?
                };
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = WAVEFORMATEX {
                    wFormatTag: 1,
                    nChannels: PCM_CHANNELS as u16,
                    nSamplesPerSec: PCM_RATE as u32,
                    nAvgBytesPerSec: (PCM_RATE * PCM_CHANNELS * 2) as u32,
                    nBlockAlign: (PCM_CHANNELS * 2) as u16,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                let extra = if loopback {
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                } else {
                    0
                };
                client.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                        | extra,
                    10_000_000,
                    0,
                    &format,
                    None,
                )?;
                let capture: IAudioCaptureClient = client.GetService()?;
                client.Start()?;
                Ok(Self {
                    client,
                    capture,
                    pending: VecDeque::new(),
                    gain: gain.clamp(0.0, 4.0),
                    active: true,
                })
            }
        };
        setup().map_err(|err| {
            failure(
                if loopback {
                    "open system audio"
                } else {
                    "open microphone"
                },
                err,
            )
        })
    }

    pub fn set_paused(&mut self, paused: bool) -> Win32Result<()> {
        if self.active == paused {
            // SAFETY: Controls the capture client on its owning worker; resetting releases paused buffered samples.
            unsafe {
                if paused {
                    self.client
                        .Stop()
                        .map_err(|err| failure("pause audio", err))?;
                    self.active = false;
                    self.client
                        .Reset()
                        .map_err(|err| failure("reset paused audio", err))?;
                    self.pending.clear();
                } else {
                    self.client
                        .Start()
                        .map_err(|err| failure("resume audio", err))?;
                    self.active = true;
                }
            }
        }
        Ok(())
    }

    pub fn mix_into(&mut self, destination: &mut [i32]) -> Win32Result<()> {
        let mut read = || -> windows::core::Result<()> {
            // SAFETY: GetBuffer and the matching ReleaseBuffer run on the owning thread. Raw data
            // is read only within the returned PCM16 packet, and never for a silent packet.
            unsafe {
                while self.capture.GetNextPacketSize()? > 0 {
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0;
                    let mut flags = 0;
                    self.capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    let samples = frames as usize * PCM_CHANNELS;
                    let max_queue = PCM_RATE * PCM_CHANNELS;
                    let keep = max_queue.saturating_sub(self.pending.len()).min(samples);
                    if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        self.pending.extend(std::iter::repeat_n(0, keep));
                    } else {
                        let pcm = std::slice::from_raw_parts(data, keep * 2);
                        self.pending.extend(
                            pcm.as_chunks::<2>()
                                .0
                                .iter()
                                .copied()
                                .map(i16::from_le_bytes),
                        );
                    }
                    self.capture.ReleaseBuffer(frames)?;
                }
            }
            Ok(())
        };
        read().map_err(|err| failure("capture audio", err))?;
        for sample in destination {
            let next = f32::from(self.pending.pop_front().unwrap_or_default()) * self.gain;
            *sample += next.round() as i32;
        }
        Ok(())
    }
}

impl Drop for PcmSource {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: Releases the device on the same worker that started it.
            unsafe {
                let _ = self.client.Stop();
            }
        }
    }
}

fn failure(op: &'static str, err: windows::core::Error) -> Win32Error {
    Win32Error::Win32 {
        op,
        detail: err.message(),
    }
}
