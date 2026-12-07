//! Encode a local H.264 MP4 with the Windows Media Foundation sink writer.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use stohs_core::image_io::RgbaImage;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSinkWriter, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_VERSION, MFCreateAttributes,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFMediaType_Video, MFSTARTUP_FULL, MFShutdown, MFStartup, MFVideoFormat_H264,
    MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
};
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, PCWSTR, w};

use crate::audio_capture::{PCM_CHANNELS, PCM_RATE};
use crate::raii::ComGuard;
use crate::{Win32Error, Win32Result};
use windows::Win32::Media::MediaFoundation::{
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFMediaType_Audio,
};

struct MediaSession {
    _com: ComGuard,
    _platform: SystemMediaLibrary,
    _read_write: SystemMediaLibrary,
}

struct SystemMediaLibrary(HMODULE);

impl SystemMediaLibrary {
    fn load(name: PCWSTR) -> Win32Result<Self> {
        // SAFETY: The name is a static NUL-terminated system DLL name. Only System32 is searched.
        unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map(Self)
            .map_err(|err| Win32Error::Win32 {
                op: "load Media Foundation for MP4 recording",
                detail: format!(
                    "{}. On Windows N, install the Media Feature Pack.",
                    err.message()
                ),
            })
    }
}

impl Drop for SystemMediaLibrary {
    fn drop(&mut self) {
        // SAFETY: Each guard owns one reference from LoadLibraryExW.
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

impl MediaSession {
    fn startup() -> Win32Result<Self> {
        // Media Foundation work queues use MTA and the recording worker does not pump STA messages.
        let com = ComGuard::mta().map_err(|err| media_error("initialize recording COM", err))?;
        let platform = SystemMediaLibrary::load(w!("mfplat.dll"))?;
        let read_write = SystemMediaLibrary::load(w!("mfreadwrite.dll"))?;
        // SAFETY: Initialize the media platform on the same worker thread that owns the writer.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)
                .map_err(|err| media_error("initialize Media Foundation", err))?;
        }
        Ok(Self {
            _com: com,
            _platform: platform,
            _read_write: read_write,
        })
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        // SAFETY: Balances the successful startup after the writer and samples are released.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

pub struct Mp4Writer {
    writer: IMFSinkWriter,
    _media: MediaSession,
    stream: u32,
    audio_stream: Option<u32>,
    audio_frames: i64,
    width: u32,
    height: u32,
    frame_duration: i64,
    frames: i64,
}

impl Mp4Writer {
    pub fn new(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        audio: bool,
    ) -> Win32Result<Self> {
        if width == 0
            || height == 0
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || fps == 0
        {
            return Err(Win32Error::CaptureFailed(
                "MP4 requires a non-empty, even-sized region".into(),
            ));
        }
        let media = MediaSession::startup()?;
        let build = || -> windows::core::Result<_> {
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            let output = video_type(&MFVideoFormat_H264, width, height, fps)?;
            let input = video_type(&MFVideoFormat_RGB32, width, height, fps)?;
            // SAFETY: Initialized Media Foundation objects stay on the worker thread. The target
            // is a NUL-terminated filesystem path selected for staging by the caller.
            let (writer, stream, audio_stream) = unsafe {
                let mut attributes = None;
                MFCreateAttributes(&mut attributes, 1)?;
                if let Some(attributes) = attributes.as_ref() {
                    attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                }
                let writer =
                    MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, attributes.as_ref())?;
                output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
                input.SetUINT32(&MF_MT_DEFAULT_STRIDE, (-(width as i32 * 4)) as u32)?;
                let stream = writer.AddStream(&output)?;
                writer.SetInputMediaType(stream, &input, None)?;
                let audio_stream = if audio {
                    let aac = audio_type(true)?;
                    let pcm = audio_type(false)?;
                    let stream = writer.AddStream(&aac)?;
                    writer.SetInputMediaType(stream, &pcm, None)?;
                    Some(stream)
                } else {
                    None
                };
                writer.BeginWriting()?;
                (writer, stream, audio_stream)
            };
            Ok(Self {
                writer,
                _media: media,
                stream,
                audio_stream,
                audio_frames: 0,
                width,
                height,
                frame_duration: 10_000_000 / i64::from(fps),
                frames: 0,
            })
        };
        build().map_err(|err| media_error("start MP4 recording", err))
    }

    pub fn append(&mut self, frame: &RgbaImage) -> Win32Result<()> {
        if frame.width != self.width || frame.height != self.height {
            return Err(Win32Error::CaptureFailed(
                "The MP4 capture dimensions changed".into(),
            ));
        }
        let stride = self.width as usize * 4;
        let len = frame.pixels.len();
        if len != stride * self.height as usize {
            return Err(Win32Error::CaptureFailed(
                "Invalid pixel buffer for MP4".into(),
            ));
        }
        let write = || -> windows::core::Result<()> {
            // SAFETY: The allocated buffer owns len bytes. Unlock it before attaching it to a sample.
            unsafe {
                let buffer = MFCreateMemoryBuffer(len as u32)?;
                let mut dest = std::ptr::null_mut();
                buffer.Lock(&mut dest, None, None)?;
                if dest.is_null() {
                    buffer.Unlock()?;
                    return Err(windows::core::Error::from_hresult(
                        windows::Win32::Foundation::E_POINTER,
                    ));
                }
                let pixels = std::slice::from_raw_parts_mut(dest, len);
                for (out, input) in pixels
                    .chunks_exact_mut(stride)
                    .zip(frame.pixels.chunks_exact(stride).rev())
                {
                    for (bgra, rgba) in out
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(input.as_chunks::<4>().0.iter())
                    {
                        *bgra = [rgba[2], rgba[1], rgba[0], 255];
                    }
                }
                buffer.Unlock()?;
                buffer.SetCurrentLength(len as u32)?;
                let sample = MFCreateSample()?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(self.frames * self.frame_duration)?;
                sample.SetSampleDuration(self.frame_duration)?;
                self.writer.WriteSample(self.stream, &sample)?;
            }
            Ok(())
        };
        write().map_err(|err| media_error("encode MP4 frame", err))?;
        self.frames += 1;
        Ok(())
    }

    pub fn append_audio(&mut self, pcm: &[i16]) -> Win32Result<()> {
        let Some(stream) = self.audio_stream else {
            return Ok(());
        };
        if pcm.is_empty() {
            return Ok(());
        }
        let frames = (pcm.len() / PCM_CHANNELS) as i64;
        let start = self.audio_frames * 10_000_000 / PCM_RATE as i64;
        let end = (self.audio_frames + frames) * 10_000_000 / PCM_RATE as i64;
        let length = std::mem::size_of_val(pcm);
        let write = || -> windows::core::Result<()> {
            // SAFETY: Media Foundation owns the initialized sample and buffer. The copy
            // is exactly the allocated byte count, and the buffer is unlocked before enqueue.
            unsafe {
                let sample = MFCreateSample()?;
                let buffer = MFCreateMemoryBuffer(length as u32)?;
                let mut dest = std::ptr::null_mut();
                buffer.Lock(&mut dest, None, None)?;
                if dest.is_null() {
                    buffer.Unlock()?;
                    return Err(windows::core::Error::from_hresult(
                        windows::Win32::Foundation::E_POINTER,
                    ));
                }
                std::ptr::copy_nonoverlapping(pcm.as_ptr().cast::<u8>(), dest, length);
                buffer.Unlock()?;
                buffer.SetCurrentLength(length as u32)?;
                sample.AddBuffer(&buffer)?;
                sample.SetSampleTime(start)?;
                sample.SetSampleDuration(end - start)?;
                self.writer.WriteSample(stream, &sample)?;
            }
            Ok(())
        };
        write().map_err(|err| media_error("encode AAC samples", err))?;
        self.audio_frames += frames;
        Ok(())
    }

    pub fn finish(self) -> Win32Result<()> {
        // SAFETY: The initialized writer is finalized on its owning thread.
        unsafe { self.writer.Finalize() }.map_err(|err| media_error("finalize MP4 recording", err))
    }
}

fn video_type(
    encoding: &GUID,
    width: u32,
    height: u32,
    fps: u32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: Attribute initialization for a newly created Media Foundation type.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, encoding)?;
        ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        ty.SetUINT64(
            &MF_MT_FRAME_SIZE,
            (u64::from(width) << 32) | u64::from(height),
        )?;
        ty.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)?;
        ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1_u64 << 32) | 1)?;
        Ok(ty)
    }
}

fn audio_type(encoded: bool) -> windows::core::Result<IMFMediaType> {
    // SAFETY: These attributes describe PCM16 input or AAC output for a newly created type.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        ty.SetGUID(
            &MF_MT_SUBTYPE,
            if encoded {
                &MFAudioFormat_AAC
            } else {
                &MFAudioFormat_PCM
            },
        )?;
        ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, PCM_CHANNELS as u32)?;
        ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, PCM_RATE as u32)?;
        ty.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            if encoded {
                16_000
            } else {
                (PCM_RATE * PCM_CHANNELS * 2) as u32
            },
        )?;
        if !encoded {
            ty.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, (PCM_CHANNELS * 2) as u32)?;
        }
        Ok(ty)
    }
}

fn media_error(action: &'static str, err: windows::core::Error) -> Win32Error {
    Win32Error::Win32 {
        op: action,
        detail: err.message(),
    }
}
