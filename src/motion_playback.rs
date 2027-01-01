//! One-shot Motion Photo / Live Photo playback orchestration.
//!
//! Container extraction stays in `still_core`; this module owns only the
//! cross-platform playback session state and a thin platform-backend bridge.
//! Windows currently decodes with Media Foundation; other platforms report an
//! unavailable backend without affecting the still image.

use crate::i18n::{tfmt, tr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use gpui::RenderImage;

use crate::{StillApp, trace};

#[cfg(target_os = "windows")]
#[path = "motion_playback/windows.rs"]
mod platform;

#[cfg(not(target_os = "windows"))]
mod platform {
    use std::path::Path;
    use std::sync::Arc;

    use super::Shared;

    pub(super) const AVAILABLE: bool = false;

    pub(super) fn run(_media: &Path, shared: Arc<Shared>) -> Result<(), String> {
        if shared.is_stopped() {
            Ok(())
        } else {
            Err(tr("当前平台尚未接入动态照片播放后端").to_owned())
        }
    }

    pub(super) fn interrupt_audio() {}
}

/// Media source for a playback worker. Embedded Android Motion Photos are
/// remuxed to a private temporary MP4; Apple Live Photos already have a MOV.
#[derive(Clone, Debug)]
pub(super) enum PlaybackSource {
    File(PathBuf),
    Embedded {
        input: PathBuf,
        temporary_output: PathBuf,
    },
}

struct TemporaryMedia(PathBuf);

impl Drop for TemporaryMedia {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl PlaybackSource {
    fn resolve(&self) -> Result<(PathBuf, Option<TemporaryMedia>), String> {
        match self {
            Self::File(path) => {
                if path.is_file() {
                    Ok((path.clone(), None))
                } else {
                    Err(tfmt("动态视频文件不存在：{}", &[("", &(path.display()))]))
                }
            }
            Self::Embedded {
                input,
                temporary_output,
            } => {
                let _ = std::fs::remove_file(temporary_output);
                still_core::extract_motion_photo_video(input, temporary_output)?;
                Ok((
                    temporary_output.clone(),
                    Some(TemporaryMedia(temporary_output.clone())),
                ))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PlaybackStats {
    pub width: u32,
    pub height: u32,
    pub stride: i32,
    pub rotation: u32,
    pub frames: u64,
    pub has_audio: bool,
}

#[derive(Default)]
struct Inner {
    image: Option<Arc<RenderImage>>,
    pts_100ns: i64,
    finished: bool,
    error: Option<String>,
    stats: PlaybackStats,
}

/// Thread-safe hand-off between the Media Foundation worker and the GPUI
/// foreground ticker. Only one decoded frame is retained at a time.
pub(super) struct Shared {
    inner: Mutex<Inner>,
    stopped: AtomicBool,
}

impl Shared {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            stopped: AtomicBool::new(false),
        }
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub(super) fn set_video_info(
        &self,
        width: u32,
        height: u32,
        stride: i32,
        rotation: u32,
        has_audio: bool,
    ) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.stats.width = width;
        inner.stats.height = height;
        inner.stats.stride = stride;
        inner.stats.rotation = rotation;
        inner.stats.has_audio = has_audio;
    }

    pub(super) fn publish(&self, pts_100ns: i64, image: Arc<RenderImage>) {
        if self.is_stopped() {
            return;
        }
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.is_stopped() {
            return;
        }
        inner.image = Some(image);
        inner.pts_100ns = pts_100ns;
        inner.stats.frames = inner.stats.frames.saturating_add(1);
    }

    fn finish(&self) {
        if self.is_stopped() {
            return;
        }
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.finished = true;
    }

    fn fail(&self, error: String) {
        if self.is_stopped() {
            return;
        }
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inner.error = Some(error);
        inner.finished = true;
    }

    fn snapshot(&self) -> Snapshot {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Snapshot {
            image: inner.image.clone(),
            pts_100ns: inner.pts_100ns,
            finished: inner.finished,
            error: inner.error.clone(),
            stats: inner.stats,
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    image: Option<Arc<RenderImage>>,
    pts_100ns: i64,
    finished: bool,
    error: Option<String>,
    stats: PlaybackStats,
}

pub(super) struct PlaybackSession {
    shared: Arc<Shared>,
}

impl PlaybackSession {
    fn start(source: PlaybackSource) -> Result<Self, String> {
        if !platform::AVAILABLE {
            return Err(tr("当前平台尚未接入动态照片播放后端").to_owned());
        }
        let shared = Arc::new(Shared::new());
        let worker_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("still-motion-playback".to_owned())
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let (media, _temporary) = source.resolve()?;
                    if worker_shared.is_stopped() {
                        return Ok(());
                    }
                    platform::run(&media, Arc::clone(&worker_shared))
                }));
                platform::interrupt_audio();
                match outcome {
                    Ok(Ok(())) => worker_shared.finish(),
                    Ok(Err(error)) => worker_shared.fail(error),
                    // A panic in the platform decoder must still finish the
                    // shared session; otherwise the 16 ms ticker would poll
                    // forever without ever seeing a frame or an error.
                    Err(_) => worker_shared.fail(tr("动态照片播放线程异常退出").to_owned()),
                }
            })
            .map_err(|error| tfmt("无法创建动态播放线程：{error}", &[("error", &error)]))?;
        Ok(Self { shared })
    }

    fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Release);
        platform::interrupt_audio();
    }

    fn snapshot(&self) -> Snapshot {
        self.shared.snapshot()
    }
}

impl Drop for PlaybackSession {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The single active playback owned by the viewer. The static cover remains
/// visible until the first decoded frame arrives and again after completion.
pub(super) struct ActivePlayback {
    pub index: usize,
    session: PlaybackSession,
    pub image: Option<Arc<RenderImage>>,
    last_pts_100ns: i64,
    pub begun: Instant,
    pub first_frame_logged: bool,
    pub ended: bool,
}

impl StillApp {
    pub(super) fn start_motion_playback(&mut self, index: usize, cx: &mut gpui::Context<Self>) {
        self.stop_motion_playback("replaced", cx);
        let Some(facts) = self.motion_facts.get(index).and_then(Option::as_ref) else {
            return;
        };
        let source = if let Some(paired) = facts.paired_video.clone() {
            PlaybackSource::File(paired)
        } else if facts.kind == still_core::MotionPhotoKind::LivePhotoVideo {
            PlaybackSource::File(self.paths[index].clone())
        } else if facts.kind == still_core::MotionPhotoKind::EmbeddedVideo {
            self.motion_playback_generation = self.motion_playback_generation.wrapping_add(1);
            let temporary_output = std::env::temp_dir().join(format!(
                "still-motion-play-{}-{}.mp4",
                std::process::id(),
                self.motion_playback_generation
            ));
            PlaybackSource::Embedded {
                input: self.paths[index].clone(),
                temporary_output,
            }
        } else {
            return;
        };
        let source_label = match &source {
            PlaybackSource::File(path) => path.display().to_string(),
            PlaybackSource::Embedded { input, .. } => input.display().to_string(),
        };
        match PlaybackSession::start(source) {
            Ok(session) => {
                self.motion_playback = Some(ActivePlayback {
                    index,
                    session,
                    image: None,
                    last_pts_100ns: i64::MIN,
                    begun: Instant::now(),
                    first_frame_logged: false,
                    ended: false,
                });
                trace(&format!(
                    "motion_playback_begin index={index} source={source_label} once=true"
                ));
                self.ensure_motion_playback_ticker(cx);
                cx.notify();
            }
            Err(error) => {
                trace(&format!(
                    "motion_playback_unavailable index={index} {error}"
                ));
            }
        }
    }

    pub(super) fn stop_motion_playback(&mut self, reason: &str, cx: &mut gpui::Context<Self>) {
        if let Some(playback) = self.motion_playback.take() {
            let index = playback.index;
            playback.session.stop();
            if let Some(image) = playback.image.clone() {
                cx.drop_image(image, None);
            }
            trace(&format!(
                "motion_playback_stopped index={index} reason={reason} elapsed_ms={:.3}",
                playback.begun.elapsed().as_secs_f64() * 1000.0
            ));
            cx.notify();
        }
    }

    pub(super) fn current_playback_image(&self) -> Option<Arc<RenderImage>> {
        self.motion_playback
            .as_ref()
            .filter(|playback| playback.index == self.index && !playback.ended)
            .and_then(|playback| playback.image.clone())
    }

    fn ensure_motion_playback_ticker(&mut self, cx: &mut gpui::Context<Self>) {
        if self.motion_playback_ticker_running || self.motion_playback.is_none() {
            return;
        }
        self.motion_playback_ticker_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        let Some(active) = this.motion_playback.as_mut() else {
                            this.motion_playback_ticker_running = false;
                            return false;
                        };
                        let index = active.index;
                        let started = active.begun;
                        let snapshot = active.session.snapshot();
                        let mut changed = false;
                        if snapshot.pts_100ns != active.last_pts_100ns
                            && let Some(image) = snapshot.image.clone()
                        {
                            active.last_pts_100ns = snapshot.pts_100ns;
                            let replaced = active.image.replace(image);
                            if let Some(replaced) = replaced {
                                cx.drop_image(replaced, None);
                            }
                            changed = true;
                            if !active.first_frame_logged {
                                active.first_frame_logged = true;
                                trace(&format!(
                                    "motion_playback_first_frame index={index} width={} height={} stride={} rotation={} audio={} elapsed_ms={:.3}",
                                    snapshot.stats.width,
                                    snapshot.stats.height,
                                    snapshot.stats.stride,
                                    snapshot.stats.rotation,
                                    snapshot.stats.has_audio,
                                    started.elapsed().as_secs_f64() * 1000.0
                                ));
                            }
                        }
                        if snapshot.finished || snapshot.error.is_some() {
                            active.ended = true;
                            let frames = snapshot.stats.frames;
                            let error = snapshot.error.clone();
                            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                            let playback = this.motion_playback.take();
                            if let Some(playback) = playback {
                                playback.session.stop();
                                if let Some(image) = playback.image {
                                    cx.drop_image(image, None);
                                }
                            }
                            this.motion_playback_ticker_running = false;
                            if let Some(error) = error {
                                trace(&format!(
                                    "motion_playback_unavailable index={index} {error}"
                                ));
                            } else {
                                trace(&format!(
                                    "motion_playback_finished index={index} frames={frames} elapsed_ms={elapsed_ms:.3} once=true"
                                ));
                            }
                            cx.notify();
                            return false;
                        }
                        if changed {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }
}

pub(super) fn create_bgra_image(
    width: u32,
    height: u32,
    mut bgra: Vec<u8>,
) -> Result<Arc<RenderImage>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| tr("视频帧尺寸溢出").to_owned())?;
    if width == 0 || height == 0 || bgra.len() != expected {
        return Err(tfmt(
            "视频帧缓冲尺寸不符：{}×{} / {} bytes",
            &[("", &(width)), ("", &(height)), ("", &(bgra.len()))],
        ));
    }
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let buffer = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(width, height, bgra)
        .ok_or_else(|| tr("无法创建视频 RenderImage").to_owned())?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}
