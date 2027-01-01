#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod album;
mod album_frame;
mod app;
mod clipboard;
mod context_menu;
mod controls;
mod empty_state;
mod exhibition;
mod export;
mod file_association;
mod gallery_layout;
mod histogram;
mod http_client;
mod i18n;
mod info_panel;
mod layout;
mod library;
mod minimal;
mod mode_nav;
mod model;
mod motion;
mod motion_playback;
mod orientation;
mod platform;
mod qiniu;
mod qiniu_catalog;
mod qiniu_desktop_catalog;
mod session;
mod settings;
mod shell;
mod sibling_images;
mod slideshow;
mod theme;
mod thumbnail_hover;
mod wall;
mod wallpaper;
mod zoom;
/// 界面文案取词：`tr("中文原文")` / `tfmt("模板 {name}", &[("name", &v)])`。
pub(crate) use i18n::{tfmt, tr};
use wall::*;

use std::ffi::{CString, OsString};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use app::{StartupPhoto, StartupSeed, StillApp, decode_local_photo};
use controls::{ControlIcons, Glyph, round_button, titlebar_button};
use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, FocusHandle, KeyBinding, MouseButton,
    PathPromptOptions, RenderImage, ScrollEvent, SharedString, Subscription, Window,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowOptions, actions, div, img,
    point, prelude::*, px, rgb, size,
};
use model::{PHOTOS, PhotoSpec, local_photo};
#[cfg(target_os = "windows")]
use platform::{begin_windows_window_drag, remove_windows_caption_frame, restore_windows_window};
use settings::SettingsUi;
use still_core::{StillCoreRaster, still_core_raster_free, still_core_render_fit_rgba};

static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static TRACE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
static TRACE_FILE: std::sync::OnceLock<std::sync::Mutex<Option<std::fs::File>>> =
    std::sync::OnceLock::new();
static FIRST_RENDER: AtomicBool = AtomicBool::new(false);

actions!(
    still_viewer,
    [
        Previous,
        Next,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        ToggleFavorite,
        CloseSettings,
        ToggleHdrOriginal,
        ToggleActualSize,
        RotateClockwise,
        FlipHorizontal,
        FlipVertical,
        ResetOrientation,
        ToggleSlideshow,
        ToggleFavoritesOnly
    ]
);

fn trace(message: &str) {
    let Some(Some(path)) = TRACE.get() else {
        return;
    };
    let file_mutex = TRACE_FILE.get_or_init(|| {
        std::sync::Mutex::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok(),
        )
    });
    let mut guard = file_mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(file) = guard.as_mut() {
        use std::io::Write;
        let _ = writeln!(
            file,
            "{:.3} {message}",
            STARTED
                .get()
                .map_or(0.0, |start| start.elapsed().as_secs_f64() * 1000.0)
        );
    }
}

/// 分段计时仅在 `STILL_GPUI_TRACE` 打开时格式化，正常运行零分配开销。
pub(crate) fn trace_enabled() -> bool {
    matches!(TRACE.get(), Some(Some(_)))
}

/// GPUI 0.3.0's Windows `zoom_window()` only issues SW_MAXIMIZE. Restore via
/// the raw HWND that GPUI already exposes rather than reaching into its
/// private platform implementation.
/// Packaged builds resolve mutable/runtime resources beside the executable;
/// development builds fall back to the workspace assets directory.
pub(crate) fn assets_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(root) = exe.parent()
    {
        let packaged = root.join("assets");
        if packaged.is_dir() {
            return packaged;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
}

fn photo_path(file: &str) -> PathBuf {
    assets_dir().join("photos").join(file)
}

/// Windows passes a file selected through “打开方式”, a file association or
/// drag-onto-EXE as the first positional command-line argument. Keep the
/// parser path-native so Unicode and spaces need no shell-style decoding.
fn startup_path_from_args(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter();
    args.next()?;
    let path = args
        .map(PathBuf::from)
        .find(|path| !path.as_os_str().is_empty() && !path.to_string_lossy().starts_with('-'))?;
    if path.is_absolute() {
        Some(path)
    } else {
        std::env::current_dir()
            .ok()
            .map(|cwd| cwd.join(&path))
            .or(Some(path))
    }
}

/// Scales a logical decode target to physical pixels for crisp 1x viewing.
/// At 100% DPI this is exactly the previous 882×588 / 208×136 target.
pub(crate) fn scaled_target(base_w: u32, base_h: u32, scale: f32) -> (u32, u32) {
    let scale = scale.clamp(1.0, 2.0);
    (
        (base_w as f32 * scale).round().max(1.0) as u32,
        (base_h as f32 * scale).round().max(1.0) as u32,
    )
}

#[cfg(target_os = "windows")]
fn startup_dpi_scale() -> f32 {
    platform::system_dpi_scale()
}

#[cfg(not(target_os = "windows"))]
fn startup_dpi_scale() -> f32 {
    1.0
}

impl Render for StillApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Wall colour transitions use the same frame clock as photo
        // crossfades, so no second 16 ms background timer is needed.
        self.advance_wall_transition();
        if self.wall_transition_started.is_some() {
            window.request_animation_frame();
        }
        let first_render = !FIRST_RENDER.swap(true, Ordering::Relaxed);
        if first_render {
            trace("first_render_entered");
            // Album entry should feel immediate without putting a large wall
            // decode in front of the first photo frame. GPUI runs this callback
            // directly after the first frame has rendered, so ordinary viewing
            // becomes visible first and the album assets are then prepared on
            // the background executor while the window sits idle.
            cx.on_next_frame(window, |this, _, cx| {
                trace("first_frame_presented");
                this.warm_wallpaper_frames(cx);
            });
        }
        #[cfg(target_os = "windows")]
        self.sync_presentation_shape(window);
        #[cfg(target_os = "windows")]
        self.sync_presentation_material(window);
        let content: gpui::AnyElement = if self.image_only.is_some() {
            exhibition::render_image_only(self, window, cx).into_any_element()
        } else if self.settings_open {
            self.render_settings(window, cx).into_any_element()
        } else if self.album_open {
            album::render_album(self, window, cx)
        } else if self.wallpaper_open {
            wallpaper::render_wallpaper(self, window, cx)
        } else if self.photos.is_empty() {
            empty_state::render_empty_state(self, window, cx)
        } else if self.settings.committed.appearance == settings::AppearanceMode::Minimal {
            minimal::render_minimal(self, window, cx)
        } else {
            self.render_exhibition(window, cx).into_any_element()
        };
        div()
            .id("still-file-drop-zone")
            .relative()
            .size_full()
            .on_drop::<gpui::ExternalPaths>(cx.listener(Self::on_files_dropped))
            .child(content)
    }
}
fn main() {
    let started = Instant::now();
    let _ = STARTED.set(started);
    let trace_path = std::env::var_os("STILL_GPUI_TRACE").map(PathBuf::from);
    if let Some(path) = trace_path.as_ref() {
        let _ = std::fs::write(path, b"");
    }
    let _ = TRACE.set(trace_path);
    trace("process_main_enter");
    let startup_path = startup_path_from_args(std::env::args_os());
    let saved_session = session::load_session();
    trace(&format!(
        "session_loaded recent={} collection={} window_saved={} album_open={}",
        saved_session.recent.len(),
        saved_session.viewer_paths.len(),
        saved_session.window.is_some(),
        saved_session.album_open
    ));
    // First launch with no saved viewer collection and no explicit file starts
    // in the flat empty state instead of the old built-in sample collection.
    // Built-in artwork still lives in assets for curated albums.
    let fresh_empty = startup_path.is_none()
        && saved_session.viewer_paths.is_empty()
        && !saved_session.album_open;
    if let Some(path) = startup_path.as_ref() {
        trace(&format!("startup_path_detected {}", path.display()));
    }
    let fit_scale = startup_dpi_scale();
    let (fit_w, fit_h) = scaled_target(882, 588, fit_scale);
    let (thumb_w, thumb_h) = scaled_target(208, 136, fit_scale);
    trace(&format!(
        "fit_scale dpi_scale={fit_scale:.3} fit={fit_w}x{fit_h} thumb={thumb_w}x{thumb_h}"
    ));
    let startup_brightness = settings::load_committed_brightness();
    trace(&format!(
        "startup_wall_brightness brightness={startup_brightness:.3}"
    ));

    let explicit_startup = startup_path.is_some();
    let explicit_decode_path = startup_path.clone();
    let main_thread = std::thread::spawn(move || {
        trace("decode_thread_enter");
        if fresh_empty {
            trace("decode_thread_empty");
            let (image, environment, recipe) = fallback_main_photo();
            return StartupSeed::Empty(Box::new(StartupPhoto {
                image,
                environment,
                recipe,
                environment_brightness: DEFAULT_WALL_BRIGHTNESS,
            }));
        }
        if let Some(path) = explicit_decode_path {
            trace(&format!("decode_thread_explicit_begin {}", path.display()));
            match decode_local_photo(path.clone(), fit_scale, startup_brightness) {
                Ok(local) => {
                    trace(&format!(
                        "decode_thread_explicit_ready file={}",
                        path.display()
                    ));
                    return StartupSeed::Local(Box::new(local));
                }
                Err(error) => {
                    trace(&format!("decode_thread_explicit_fallback {error}"));
                }
            }
        }
        let builtin = match decode_photo(
            &photo_path(PHOTOS[0].file.as_ref()),
            fit_w,
            fit_h,
            Some(startup_brightness),
        ) {
            Ok((image, Some(environment), Some(recipe))) => {
                trace("decode_thread_ready");
                StartupPhoto {
                    image,
                    environment,
                    recipe,
                    environment_brightness: startup_brightness,
                }
            }
            Ok(_) => {
                trace("decode_thread_missing_palette_fallback");
                let (image, environment, recipe) = fallback_main_photo();
                StartupPhoto {
                    image,
                    environment,
                    recipe,
                    environment_brightness: DEFAULT_WALL_BRIGHTNESS,
                }
            }
            Err(error) => {
                trace(&format!("decode_thread_error_fallback {error}"));
                let (image, environment, recipe) = fallback_main_photo();
                StartupPhoto {
                    image,
                    environment,
                    recipe,
                    environment_brightness: DEFAULT_WALL_BRIGHTNESS,
                }
            }
        };
        StartupSeed::Builtin(Box::new(builtin))
    });
    // `Iterator::map` is lazy; collect so all thumbnails actually start in
    // parallel with GPUI initialization instead of spawning during `join`.
    // An explicit startup keeps all six built-in thumbs for later curated
    // albums while its own first frame is built from the decoded target.
    let thumbnail_start = if explicit_startup || fresh_empty {
        0
    } else {
        1
    };
    let thumbnails: Vec<_> = PHOTOS[thumbnail_start..]
        .iter()
        .map(|spec| {
            let path = photo_path(spec.file.as_ref());
            std::thread::spawn(move || decode_photo(&path, thumb_w, thumb_h, None))
        })
        .collect();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::base::init(cx);
            trace("gpui_kit_base_initialized");
            cx.bind_keys([
                KeyBinding::new("left", Previous, None),
                KeyBinding::new("up", Previous, None),
                KeyBinding::new("right", Next, None),
                KeyBinding::new("down", Next, None),
                KeyBinding::new("=", ZoomIn, None),
                KeyBinding::new("+", ZoomIn, None),
                KeyBinding::new("-", ZoomOut, None),
                KeyBinding::new("0", ResetZoom, None),
                KeyBinding::new("f", ToggleFavorite, None),
                KeyBinding::new("h", ToggleHdrOriginal, None),
                KeyBinding::new("1", ToggleActualSize, None),
                KeyBinding::new("r", RotateClockwise, None),
                KeyBinding::new("x", FlipHorizontal, None),
                KeyBinding::new("y", FlipVertical, None),
                KeyBinding::new("f5", ToggleSlideshow, None),
                KeyBinding::new("ctrl-f", ToggleFavoritesOnly, None),
                KeyBinding::new("escape", CloseSettings, None),
            ]);
            trace("application_callback");
            let displays: Vec<session::WindowRect> = cx
                .displays()
                .iter()
                .map(|display| {
                    let bounds = display.visible_bounds();
                    session::WindowRect {
                        x: bounds.origin.x.as_f32(),
                        y: bounds.origin.y.as_f32(),
                        width: bounds.size.width.as_f32(),
                        height: bounds.size.height.as_f32(),
                    }
                })
                .collect();
            let restored_window = saved_session
                .window
                .and_then(|saved| saved.restore_bounds(&displays));
            let bounds = restored_window
                .map(|(rect, maximized)| {
                    let bounds = Bounds::new(
                        point(px(rect.x), px(rect.y)),
                        size(px(rect.width), px(rect.height)),
                    );
                    if maximized {
                        WindowBounds::Maximized(bounds)
                    } else {
                        WindowBounds::Windowed(bounds)
                    }
                })
                .unwrap_or_else(|| WindowBounds::centered(None, size(px(1600.0), px(1000.0)), cx));
            trace(&format!(
                "window_bounds_plan restored={} displays={}",
                restored_window.is_some(),
                displays.len()
            ));
            let startup_seed = main_thread.join().unwrap_or_else(|_| {
                trace("decode_thread_panic_fallback");
                let (image, environment, recipe) = fallback_main_photo();
                StartupSeed::Builtin(Box::new(StartupPhoto {
                    image,
                    environment,
                    recipe,
                    environment_brightness: DEFAULT_WALL_BRIGHTNESS,
                }))
            });
            trace("decode_main_joined");
            let mut builtin_thumbs = Vec::with_capacity(PHOTOS.len());
            for thumbnail in thumbnails {
                builtin_thumbs.push(
                    thumbnail
                        .join()
                        .ok()
                        .and_then(Result::ok)
                        .map(|decoded| decoded.0)
                        .unwrap_or_else(|| {
                            trace("thumbnail_decode_fallback");
                            fallback_thumbnail()
                        }),
                );
            }
            trace("decode_all_six_joined");
            let startup_was_local = matches!(&startup_seed, StartupSeed::Local(_));
            let startup_is_empty = matches!(&startup_seed, StartupSeed::Empty(_));
            let thumb_sources = if startup_was_local || startup_is_empty {
                builtin_thumbs
            } else {
                let StartupSeed::Builtin(photo) = &startup_seed else {
                    unreachable!();
                };
                let mut thumbs = vec![photo.image.clone()];
                if explicit_startup {
                    // Index 0 of `builtin_thumbs` is a duplicate ocean
                    // thumbnail; the main image already supplies slot 0.
                    thumbs.extend(builtin_thumbs.into_iter().skip(1));
                } else {
                    thumbs.extend(builtin_thumbs);
                }
                thumbs
            };
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(SharedString::from(tr("静帧 STILL"))),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    app_owns_titlebar_drag: true,
                    window_background: WindowBackgroundAppearance::Transparent,
                    show: false,
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    window.on_next_frame(|_, _| trace("next_frame_callback"));
                    cx.new(|cx| {
                        StillApp::new(window, cx, startup_seed, thumb_sources, startup_path)
                    })
                },
            )
            .detach_and_log_err(cx);
            trace("open_window_returned");
            cx.activate(true);
            trace("activate_returned");
        });
    trace("application_run_returned");
}

#[cfg(test)]
mod wall_tests;
