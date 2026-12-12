//! Recording controls and staged output. Encoding runs off the GUI thread.

use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use stohs_core::i18n::translate;
use stohs_core::image_io::RgbaImage;
use stohs_core::{
    CoreError, CoreResult,
    config::{FileExistAction, HotkeyType, SupportedLanguage, TaskSettingsCapture},
};
use stohs_win32::audio_capture::{PCM_CHANNELS, PCM_RATE, PcmSource};
use stohs_win32::capture::{capture_cursor, capture_screen_rect, cursor_capture_composite};
use stohs_win32::d3d11_host::{EguiAppUi, EguiD3D11Window, HostWindowOptions, WM_APP_WAKE};
use stohs_win32::overlay_state::ScreenRect;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
};

const COUNTDOWN: u8 = 0;
const PREPARING: u8 = 1;
const CAPTURING: u8 = 2;
const PAUSED: u8 = 3;
const FINISHING: u8 = 4;
const ABORTING: u8 = 5;

type WorkerResult = Result<Option<PreparedRecording>, String>;

pub struct ActiveRecording {
    state: Arc<AtomicU8>,
    response: mpsc::Receiver<WorkerResult>,
    worker: Option<JoinHandle<()>>,
    _controls: Option<EguiD3D11Window>,
}

impl ActiveRecording {
    pub fn start(
        bounds: ScreenRect,
        options: TaskSettingsCapture,
        target: PathBuf,
        owner: HWND,
        dark: bool,
        language: SupportedLanguage,
        policy: FileExistAction,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let state = Arc::new(AtomicU8::new(COUNTDOWN));
        let mp4 = target.extension().and_then(|ext| ext.to_str()) == Some("mp4");
        let kind = if mp4 { "MP4" } else { "GIF" };
        let controls = if options.screen_record_show_bar {
            let win = EguiD3D11Window::create(
                HostWindowOptions {
                    title: format!(
                        "Stohs - {}",
                        translate(language, "StohsUi_RecordingWindow", "{format} recording")
                            .replace("{format}", kind),
                    ),
                    width: 380,
                    height: 166,
                    language,
                    dark_theme: dark,
                    hide_on_close: false,
                    ..Default::default()
                },
                Box::new(RecordingControls {
                    state: Arc::clone(&state),
                    kind,
                    language,
                    confirm_abort: options.screen_record_ask_confirmation_on_abort,
                    show_abort_prompt: false,
                }),
                move |ctx| stohs_ui::apply_stohs_theme(ctx, dark),
            )?;
            // SAFETY: Excludes only our own top-level recording controls from the capture.
            unsafe {
                SetWindowDisplayAffinity(win.hwnd(), WDA_EXCLUDEFROMCAPTURE)?;
            }
            win.show_and_focus();
            Some(win)
        } else {
            None
        };
        let (sender, response) = mpsc::sync_channel(1);
        let thread_state = Arc::clone(&state);
        let wake = owner.0 as isize;
        let controls_hwnd = controls.as_ref().map(|window| window.hwnd().0 as isize);
        let worker = thread::Builder::new()
            .name("stohs-recording".into())
            .spawn(move || {
                let first_frame = || {
                    if let Some(hwnd) = controls_hwnd {
                        // SAFETY: The controls HWND is held by the session until the worker joins.
                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(hwnd as *mut _)),
                                WM_APP_WAKE,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                };
                let result = if mp4 {
                    record_mp4(bounds, options, target, &thread_state, policy, first_frame)
                } else {
                    record_gif(bounds, options, target, &thread_state, policy, first_frame)
                }
                .map_err(|err| err.to_string());
                let _ = sender.send(result);
                // SAFETY: Posts a notification to the application's GUI controller; no pointers in the message payload.
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(wake as *mut _)),
                        crate::app::WM_APP_MAIN_UI_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            })?;
        Ok(Self {
            state,
            response,
            worker: Some(worker),
            _controls: controls,
        })
    }

    pub fn command(&self, job: HotkeyType) {
        match job {
            HotkeyType::AbortScreenRecording => self.state.store(ABORTING, Ordering::Release),
            HotkeyType::PauseScreenRecording => toggle_pause(&self.state),
            _ => request_finish(&self.state),
        }
    }

    pub fn poll(&self) -> Option<WorkerResult> {
        match self.response.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("The recording worker stopped unexpectedly.".into()))
            }
        }
    }
}

impl Drop for ActiveRecording {
    fn drop(&mut self) {
        self.state.store(ABORTING, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct PreparedRecording {
    file: tempfile::TempPath,
    pub suggested: PathBuf,
    pub policy: FileExistAction,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
}

impl PreparedRecording {
    pub fn commit(
        mut self,
        owner: HWND,
        language: SupportedLanguage,
    ) -> CoreResult<Option<PathBuf>> {
        if self.policy == FileExistAction::Overwrite {
            self.file
                .persist(&self.suggested)
                .map_err(|err| err.error)?;
            return Ok(Some(self.suggested));
        }
        for index in 0..=10_000 {
            let path = if index == 0 {
                self.suggested.clone()
            } else {
                let stem = self
                    .suggested
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy();
                let suffix = self
                    .suggested
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy();
                self.suggested
                    .with_file_name(format!("{stem} ({index}).{suffix}"))
            };
            match self.file.persist_noclobber(&path) {
                Ok(_) => return Ok(Some(path)),
                Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    self.file = err.path;
                    match self.policy {
                        FileExistAction::UniqueName => continue,
                        FileExistAction::Ask
                            if crate::pipeline::confirm_replace(owner, &path, language) =>
                        {
                            self.file.persist(&path).map_err(|err| err.error)?;
                            return Ok(Some(path));
                        }
                        FileExistAction::Ask => return Ok(None),
                        _ => return Err(CoreError::FileAlreadyExists(path.display().to_string())),
                    }
                }
                Err(err) => return Err(err.error.into()),
            }
        }
        Err(CoreError::UnsafePath(
            "Could not reserve a recording filename".into(),
        ))
    }
}

struct RecordingControls {
    state: Arc<AtomicU8>,
    kind: &'static str,
    language: SupportedLanguage,
    confirm_abort: bool,
    show_abort_prompt: bool,
}

impl EguiAppUi for RecordingControls {
    fn render(&mut self, ui: &mut egui::Ui) {
        let phase = self.state.load(Ordering::Acquire);
        let language = self.language;
        let label = |key, english| translate(language, key, english);
        use stohs_ui::theme::{action_button, action_name, action_width};

        let status = match phase {
            COUNTDOWN => label("StohsUi_RecordingStarting", "Starting {format} recording"),
            PREPARING => label("StohsUi_RecordingPreparing", "Preparing {format} encoder"),
            PAUSED => label("StohsUi_RecordingPaused", "{format} recording paused"),
            FINISHING => label("StohsUi_RecordingSaving", "Saving {format}"),
            ABORTING => label("StohsUi_RecordingDiscarding", "Discarding {format}"),
            _ => label("StohsUi_RecordingActive", "Recording {format}"),
        };
        let tokens = stohs_ui::theme::ThemeTokens::for_ui(ui);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(tokens.bg_card)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 44.0;
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 24.0), egui::Sense::hover());
                    let indicator = if phase == CAPTURING {
                        tokens.danger
                    } else {
                        tokens.text_secondary
                    };
                    ui.painter().circle_filled(rect.center(), 4.5, indicator);
                    ui.heading(
                        egui::RichText::new(status.replace("{format}", self.kind))
                            .size(20.0)
                            .strong(),
                    );
                });
                ui.add_space(10.0);
                if self.show_abort_prompt {
                    ui.label(label(
                        "StohsUi_RecordingDiscardQuestion",
                        "Discard this recording?",
                    ));
                    ui.horizontal_wrapped(|ui| {
                        let width = action_width(ui, 2);
                        let keep = label("StohsUi_RecordingKeep", "Keep recording");
                        let keep_caption = label("StohsUi_KeepAction", "Keep");
                        if action_name(action_button(ui, keep_caption, width, true), keep).clicked()
                        {
                            self.show_abort_prompt = false;
                        }
                        if action_button(ui, label("StohsUi_Discard", "Discard"), width, false)
                            .clicked()
                        {
                            self.state.store(ABORTING, Ordering::Release);
                        }
                    });
                } else if phase < FINISHING {
                    ui.horizontal_wrapped(|ui| {
                        let width = action_width(ui, 3);
                        let active = matches!(phase, CAPTURING | PAUSED);
                        if ui
                            .add_enabled_ui(active, |ui| {
                                let stop = label("StohsUi_StopRecording", "Stop recording");
                                action_name(
                                    action_button(
                                        ui,
                                        label("StohsUi_StopAction", "Stop"),
                                        width,
                                        true,
                                    ),
                                    stop,
                                )
                                .clicked()
                            })
                            .inner
                        {
                            request_finish(&self.state);
                        }
                        let pause_action = if phase == PAUSED {
                            label("StohsUi_RecordingResume", "Resume")
                        } else {
                            label("StohsUi_RecordingPause", "Pause")
                        };
                        if ui
                            .add_enabled_ui(active, |ui| {
                                action_button(ui, pause_action, width, false).clicked()
                            })
                            .inner
                        {
                            toggle_pause(&self.state);
                        }
                        if action_button(ui, label("StohsUi_RecordingAbort", "Abort"), width, false)
                            .clicked()
                        {
                            self.request_abort();
                        }
                    });
                }
            });
        ui.ctx().request_repaint_after(Duration::from_millis(150));
    }

    fn on_close_requested(&mut self) -> bool {
        self.request_abort();
        false
    }
}

impl RecordingControls {
    fn request_abort(&mut self) {
        if self.confirm_abort {
            self.show_abort_prompt = true;
        } else {
            self.state.store(ABORTING, Ordering::Release);
        }
    }
}

fn request_finish(state: &AtomicU8) {
    let _ = state.try_update(Ordering::AcqRel, Ordering::Acquire, |phase| {
        (phase < FINISHING).then_some(FINISHING)
    });
}

fn toggle_pause(state: &AtomicU8) {
    let _ = state.try_update(Ordering::AcqRel, Ordering::Acquire, |phase| match phase {
        CAPTURING => Some(PAUSED),
        PAUSED => Some(CAPTURING),
        _ => None,
    });
}

fn record_gif(
    bounds: ScreenRect,
    options: TaskSettingsCapture,
    target: PathBuf,
    state: &AtomicU8,
    policy: FileExistAction,
    first_frame: impl FnOnce(),
) -> Result<Option<PreparedRecording>, Box<dyn std::error::Error>> {
    if !start_after_countdown(&options, state) {
        return Ok(None);
    }
    let width = u16::try_from(bounds.width)?;
    let height = u16::try_from(bounds.height)?;
    let fps = options.gif_fps.clamp(1, 50) as u64;
    let mut file = tempfile::NamedTempFile::new_in(output_folder(&target)?)?;
    let written = {
        let mut encoder = gif::Encoder::new(file.as_file_mut(), width, height, &[])?;
        encoder.set_repeat(gif::Repeat::Infinite)?;
        let count = capture_recording_frames(bounds, &options, state, fps, first_frame, |tick| {
            if let RecordingTick::Frame(mut image, start, period) = tick {
                let mut frame = gif::Frame::from_rgba_speed(width, height, &mut image.pixels, 10);
                let frame_time = start.elapsed().max(period);
                frame.delay = ((frame_time.as_millis() + 5) / 10).clamp(1, u16::MAX as u128) as u16;
                encoder.write_frame(&frame)?;
            }
            Ok(())
        })?;
        encoder.into_inner()?;
        count
    };
    finish_capture(
        file.into_temp_path(),
        target,
        policy,
        bounds,
        state,
        written,
    )
}

fn record_mp4(
    bounds: ScreenRect,
    options: TaskSettingsCapture,
    target: PathBuf,
    state: &AtomicU8,
    policy: FileExistAction,
    first_frame: impl FnOnce(),
) -> Result<Option<PreparedRecording>, Box<dyn std::error::Error>> {
    if !start_after_countdown(&options, state) {
        return Ok(None);
    }
    let fps = options.screen_record_fps.clamp(1, 60) as u32;
    let path = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(output_folder(&target)?)?
        .into_temp_path();
    let mut writer = stohs_win32::mp4::Mp4Writer::new(
        &path,
        bounds.width as u32,
        bounds.height as u32,
        fps,
        options.screen_record_video_bitrate.clamp(250, 100_000) * 1000,
        options.screen_record_system_audio || options.screen_record_microphone,
    )?;
    let mut audio = Vec::new();
    if options.screen_record_system_audio {
        audio.push(PcmSource::open(
            true,
            &options.screen_record_system_audio_device_id,
            options.screen_record_system_audio_gain,
        )?);
    }
    if options.screen_record_microphone {
        audio.push(PcmSource::open(
            false,
            &options.screen_record_microphone_device_id,
            options.screen_record_microphone_gain,
        )?);
    }
    let mut video_frames = 0_usize;
    let mut mixed = Vec::new();
    let mut samples = Vec::new();
    let written = capture_recording_frames(
        bounds,
        &options,
        state,
        u64::from(fps),
        first_frame,
        |tick| {
            match tick {
                RecordingTick::Frame(image, _, _) => {
                    writer.append(&image)?;
                    if !audio.is_empty() {
                        let start = video_frames * PCM_RATE / fps as usize;
                        let end = (video_frames + 1) * PCM_RATE / fps as usize;
                        mixed.resize((end - start) * PCM_CHANNELS, 0_i32);
                        mixed.fill(0);
                        for source in &mut audio {
                            source.mix_into(&mut mixed)?;
                        }
                        samples.clear();
                        samples.extend(mixed.iter().map(|&value| {
                            value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
                        }));
                        writer.append_audio(&samples)?;
                    }
                    video_frames += 1;
                }
                RecordingTick::Pause(paused) => {
                    for source in &mut audio {
                        source.set_paused(paused)?;
                    }
                }
            }
            Ok(())
        },
    )?;
    drop(audio);
    if state.load(Ordering::Acquire) == ABORTING || written == 0 {
        return Ok(None);
    }
    writer.finish()?;
    finish_capture(path, target, policy, bounds, state, written)
}

fn start_after_countdown(options: &TaskSettingsCapture, state: &AtomicU8) -> bool {
    let countdown = if options.screen_record_start_delay_enabled {
        Duration::from_secs_f32(options.screen_record_start_delay.clamp(0.0, 30.0))
    } else {
        Duration::ZERO
    };
    let until = Instant::now() + countdown;
    while state.load(Ordering::Acquire) == COUNTDOWN && Instant::now() < until {
        thread::sleep(Duration::from_millis(15));
    }
    state
        .compare_exchange(COUNTDOWN, PREPARING, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

enum RecordingTick {
    Frame(RgbaImage, Instant, Duration),
    Pause(bool),
}

fn capture_recording_frames(
    bounds: ScreenRect,
    options: &TaskSettingsCapture,
    state: &AtomicU8,
    fps: u64,
    first_frame: impl FnOnce(),
    mut encode: impl FnMut(RecordingTick) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<u32, Box<dyn std::error::Error>> {
    let period = Duration::from_micros(1_000_000 / fps);
    let limit = options
        .screen_record_fixed_duration
        .then(|| Duration::from_secs_f32(options.screen_record_duration.clamp(0.1, 3600.0)));
    let mut written = 0_u32;
    let mut elapsed = Duration::ZERO;
    let mut paused = false;
    let mut first_frame = Some(first_frame);
    while state.load(Ordering::Acquire) < FINISHING {
        let now_paused = state.load(Ordering::Acquire) == PAUSED;
        if now_paused != paused {
            encode(RecordingTick::Pause(now_paused))?;
            paused = now_paused;
        }
        if paused {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        let started = Instant::now();
        let mut image = capture_screen_rect(bounds)?;
        if options.screen_record_show_cursor
            && let Some(cursor) = capture_cursor()
        {
            cursor_capture_composite(&mut image, bounds, &cursor);
        }
        encode(RecordingTick::Frame(image, started, period))?;
        written += 1;
        if let Some(first_frame) = first_frame.take()
            && state
                .compare_exchange(PREPARING, CAPTURING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            first_frame();
        }
        elapsed += started.elapsed().max(period);
        if limit.is_some_and(|limit| elapsed >= limit) {
            request_finish(state);
        }
        while state.load(Ordering::Acquire) == CAPTURING && started.elapsed() < period {
            thread::sleep((period - started.elapsed().min(period)).min(Duration::from_millis(15)));
        }
    }
    Ok(written)
}

fn output_folder(target: &Path) -> std::io::Result<&Path> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    Ok(parent)
}

fn finish_capture(
    file: tempfile::TempPath,
    target: PathBuf,
    policy: FileExistAction,
    bounds: ScreenRect,
    state: &AtomicU8,
    frames: u32,
) -> Result<Option<PreparedRecording>, Box<dyn std::error::Error>> {
    if state.load(Ordering::Acquire) == ABORTING || frames == 0 {
        return Ok(None);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)?
        .sync_all()?;
    Ok(Some(PreparedRecording {
        file,
        suggested: target,
        policy,
        width: bounds.width as u32,
        height: bounds.height as u32,
        frames,
    }))
}
