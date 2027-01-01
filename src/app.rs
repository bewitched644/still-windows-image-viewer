use super::*;
use crate::controls::{Notice, NoticeTone};
use crate::histogram::HistogramData;
use crate::motion::{PHOTO_CROSSFADE, WALL_CROSSFADE};
use crate::orientation::ViewOrientation;
use crate::slideshow::{SlideStep, SlideshowRun};
use crate::thumbnail_hover::{ThumbnailHoverState, ThumbnailSurface};
use gpui::prelude::*;
use rayon::prelude::*;
use still_core::{MotionPhotoFacts, StillCoreExifFacts};
#[cfg(target_os = "windows")]
use still_presentation::{PresentationShape, set_presentation_shape, set_wall_material};

mod album_actions;
mod settings_actions;
mod wallpaper_actions;

#[derive(Clone, Copy)]
pub(super) struct DragState {
    pub(super) origin_x: f32,
    pub(super) origin_y: f32,
    pub(super) pan_x: f32,
    pub(super) pan_y: f32,
}

const WALLPAPER_DOWNLOAD_FEEDBACK_DURATION: Duration = Duration::from_millis(900);
/// 非默认内置图（本地图、相册内浏览）保留最近若干张完整缓存，使来回切图不再冷解码。
const RECENT_PHOTO_CACHE_LIMIT: usize = 4;

/// The GPU exhibition Surface is live in exhibition, on the attached minimal
/// rail, and behind the wallpaper gallery. Album and pure-photo views do not
/// draw it, so their ticker must stop. The settings page keeps its existing
/// preview lifecycle while a draft is edited.
fn ambient_material_flow_active(
    enabled: bool,
    settings_open: bool,
    appearance: settings::AppearanceMode,
    album_open: bool,
    wallpaper_open: bool,
    image_only: bool,
) -> bool {
    enabled
        && !image_only
        && (settings_open
            || (wallpaper_open && !album_open)
            || (!album_open
                && !wallpaper_open
                && matches!(
                    appearance,
                    settings::AppearanceMode::Exhibition | settings::AppearanceMode::Minimal
                )))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AmbientTickDecision {
    Stop,
    SleepMinimized,
    Notify,
}

/// Whether one presentation-material tick should ask GPUI to paint again.
/// Window activation is deliberately absent: an unfocused window still owns
/// its visible Surface, so disabling the flow merely because another app has
/// focus contradicts the persisted "flow on" preference. Minimizing is a
/// visibility change and may pause painting; disabling or leaving a material
/// view still tears the ticker down through `Stop`.
fn ambient_tick_decision(configured: bool, minimized: bool) -> AmbientTickDecision {
    if !configured {
        AmbientTickDecision::Stop
    } else if minimized {
        AmbientTickDecision::SleepMinimized
    } else {
        AmbientTickDecision::Notify
    }
}

/// Moves a visible thumbnail page by one complete viewport, clamped to the
/// last window that still fits. The first tile of the destination page is
/// returned as the new active position so both rails can keep that exact
/// window through their existing previous-window history rule.
fn tray_page_turn(
    current_start: usize,
    total_count: usize,
    visible_count: usize,
    direction: album::AlbumPageTurn,
) -> Option<(usize, usize)> {
    if visible_count == 0 || total_count <= visible_count {
        return None;
    }
    let max_start = total_count - visible_count;
    let from = current_start.min(max_start);
    let to = match direction {
        album::AlbumPageTurn::Previous => from.saturating_sub(visible_count),
        album::AlbumPageTurn::Next => from.saturating_add(visible_count).min(max_start),
    };
    (to != from).then_some((from, to))
}

/// A tray worker may finish after the user opened another batch, switched an
/// album, or replaced the collection. Its compact image is only allowed into
/// the exact request, collection generation and path slot that scheduled it.
fn restored_thumbnail_result_is_current(
    result_request: u64,
    live_request: u64,
    result_epoch: u64,
    live_epoch: u64,
    live_paths: &[PathBuf],
    index: usize,
    path: &Path,
) -> bool {
    result_request == live_request
        && result_epoch == live_epoch
        && live_paths.get(index).is_some_and(|live| live == path)
}

fn touch_recent_index(recent: &mut Vec<usize>, index: usize) {
    recent.retain(|&entry| entry != index);
    recent.insert(0, index);
    recent.truncate(RECENT_PHOTO_CACHE_LIMIT);
}

fn recent_cache_keeps(album_browse: bool, current: usize, index: usize, recent: &[usize]) -> bool {
    if !album_browse && index < model::PHOTOS.len() {
        return true;
    }
    current == index || recent.contains(&index)
}

fn capture_window_geometry(window: &Window) -> Option<session::SavedWindow> {
    let bounds = window.window_bounds();
    let rect = bounds.get_bounds();
    let saved = session::SavedWindow {
        rect: session::WindowRect {
            x: rect.origin.x.as_f32(),
            y: rect.origin.y.as_f32(),
            width: rect.size.width.as_f32(),
            height: rect.size.height.as_f32(),
        },
        maximized: matches!(bounds, gpui::WindowBounds::Maximized(_)),
    };
    saved.rect.is_valid().then_some(saved)
}

static HDR_AVAILABILITY_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, bool>>,
> = std::sync::OnceLock::new();

#[derive(Clone)]
pub(super) struct PhotoTransition {
    pub(super) index: usize,
    pub(super) image: Arc<RenderImage>,
    pub(super) started: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct ImageOnlyReturn {
    pub(super) index: usize,
    pub(super) zoom: f32,
    pub(super) pan_x: f32,
    pub(super) pan_y: f32,
    pub(super) was_maximized: bool,
    pub(super) orientation: ViewOrientation,
    pub(super) zoom_100_active: bool,
    pub(super) zoom_before_100: Option<(f32, f32, f32)>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct StageMetrics {
    pub(super) logical_width: f32,
    pub(super) dpi_scale: f32,
}

#[derive(Clone, Copy)]
pub(super) struct ContextMenuState {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) target: ContextMenuTarget,
}

#[derive(Clone, Copy)]
pub(super) enum ContextMenuTarget {
    Photo { index: usize },
    Album(album::AlbumSelection),
}

#[derive(Clone, Copy)]
pub(super) enum ContextAction {
    ToggleFullscreen,
    ResetView,
    OriginalHdr,
    CopyImage,
    CopyFile,
    CopyPath,
    RevealFile,
    OpenAlbum,
    DeleteAlbum,
    SaveCopy,
    ActualSize,
    RotateClockwise,
    FlipHorizontal,
    FlipVertical,
    ResetOrientation,
    ToggleFavorite,
    ToggleSlideshow,
    ToggleFavoritesOnly,
}

/// Applies a mouse-move sample to the current pan drag. A released button
/// always clears the drag state, even if the matching mouse-up was delivered
/// outside the photo stage (or never arrived because a window lost focus).
fn drag_update(
    drag: Option<DragState>,
    dragging: bool,
    x: f32,
    y: f32,
) -> (Option<DragState>, Option<(f32, f32)>) {
    if !dragging {
        return (None, None);
    }
    match drag {
        Some(state) => {
            let pan = (
                state.pan_x + x - state.origin_x,
                state.pan_y + y - state.origin_y,
            );
            (Some(state), Some(pan))
        }
        None => (None, None),
    }
}

pub(super) fn zoom_notice_text(zoom: f32) -> String {
    format!("{:.2}×", zoom.max(0.001))
}

/// Magnification at which one oriented image pixel is painted on exactly one
/// physical display pixel. GPUI layout is logical, so the fitted stage must be
/// multiplied by the window's DPI scale before it is divided into the source
/// pixel width. High-resolution originals may legitimately exceed the 8×
/// manual slider ceiling; very small images may need a factor below unity.
pub(super) fn native_zoom_for_physical(
    oriented_pixel_width: u32,
    fitted_logical_width: f32,
    dpi_scale: f32,
) -> Option<f32> {
    if oriented_pixel_width == 0
        || !fitted_logical_width.is_finite()
        || !dpi_scale.is_finite()
        || fitted_logical_width <= 0.0
        || dpi_scale <= 0.0
    {
        return None;
    }
    let physical_fit = fitted_logical_width * dpi_scale;
    let zoom = oriented_pixel_width as f32 / physical_fit;
    (zoom.is_finite() && zoom > 0.0).then_some(zoom)
}

pub(super) struct LocalPhotoData {
    path: PathBuf,
    spec: PhotoSpec,
    image: Arc<RenderImage>,
    recipe: WallRecipe,
    environment: WallLayer,
    wall_brightness: f32,
    exif: Option<StillCoreExifFacts>,
    motion: Option<MotionPhotoFacts>,
    histogram: HistogramData,
}

struct RestoredPhotoSeed {
    path: PathBuf,
    spec: PhotoSpec,
}

struct RestoredThumbnailData {
    source: Arc<RenderImage>,
    display: Arc<RenderImage>,
}

struct RestoredProbeResult {
    seeds: Vec<RestoredPhotoSeed>,
    failed: usize,
    last_error: Option<String>,
    elapsed_ms: f64,
}

pub(super) struct StartupPhoto {
    pub(super) image: Arc<RenderImage>,
    pub(super) environment: WallLayer,
    pub(super) recipe: WallRecipe,
    pub(super) environment_brightness: f32,
}

/// Initial viewer payload chosen before the first window frame.
pub(super) enum StartupSeed {
    /// No explicit file: decode the built-in six-photo sample collection.
    Builtin(Box<StartupPhoto>),
    /// First launch with no saved viewer session: the wall/theme seed stays
    /// available for wallpaper and settings, while the viewer starts empty
    /// so the first frame is the flat empty state instead of sample photos.
    Empty(Box<StartupPhoto>),
    /// Explicit file already decoded on the startup thread so the first
    /// frame can show it without waiting for another background pass.
    Local(Box<LocalPhotoData>),
}

#[derive(Clone, Copy)]
struct OpenBatchOptions {
    replace_collection: bool,
    record_recent: bool,
    restoring_session: bool,
}

/// Shared by the in-app picker and the startup file argument (Windows “打开方式”
/// / dragging a file onto the EXE). The expensive work stays on the GPUI worker.
pub(super) fn decode_local_photo(
    decode_path: PathBuf,
    fit_scale: f32,
    wall_brightness: f32,
) -> Result<LocalPhotoData, String> {
    let spec = local_photo(&decode_path)?;
    let (fit_w, fit_h) = scaled_target(882, 588, fit_scale);
    let (image, environment, recipe) =
        decode_photo(&decode_path, fit_w, fit_h, Some(wall_brightness))?;
    let environment = environment.ok_or_else(|| tr("无法生成环境背景").to_owned())?;
    let recipe = recipe.ok_or_else(|| tr("无法缓存环境配方").to_owned())?;
    let exif = decode_path.to_str().and_then(still_core::read_exif_path);
    // Container inspection runs on the same worker as the still decode and
    // never changes pixels. A failed or unsupported motion probe must not stop
    // an otherwise valid still image from opening.
    let motion = still_core::probe_motion_photo_path(&decode_path);
    let histogram = HistogramData::analyze(&image);
    Ok(LocalPhotoData {
        path: decode_path,
        spec,
        image,
        recipe,
        environment,
        wall_brightness,
        exif,
        motion,
        histogram,
    })
}

fn restore_worker_count(candidates: usize, parallelism: usize, cap: usize) -> usize {
    if candidates == 0 {
        return 0;
    }
    if parallelism <= 1 {
        return 1;
    }
    if cap <= 1 {
        return 1;
    }
    (parallelism / 2).clamp(2, cap.max(2)).min(candidates)
}

fn probe_restored_photo(path: PathBuf) -> Result<RestoredPhotoSeed, String> {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        local_photo(&path).map(|spec| RestoredPhotoSeed { path, spec })
    }));
    outcome.unwrap_or_else(|_| Err(tr("解析图片元数据时发生内部错误").to_owned()))
}

/// Reads only format/size facts for every saved path. No image pixels or wall
/// textures are retained here. Indexed collection preserves the saved order
/// even when Rayon probes several files concurrently.
fn probe_restored_photo_seeds(paths: Vec<PathBuf>, workers: usize) -> RestoredProbeResult {
    let started = Instant::now();
    let probe = |path: PathBuf| probe_restored_photo(path);
    let outcomes: Vec<Result<RestoredPhotoSeed, String>> = if workers > 1 {
        match rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .thread_name(|index| format!("still-restore-meta-{index}"))
            .build()
        {
            Ok(pool) => pool.install(|| paths.into_par_iter().map(probe).collect()),
            Err(error) => {
                trace(&format!(
                    "session_restore_worker_pool_fallback stage=metadata error={error}"
                ));
                paths.into_iter().map(probe).collect()
            }
        }
    } else {
        paths.into_iter().map(probe).collect()
    };
    let mut seeds = Vec::with_capacity(outcomes.len());
    let mut failed = 0usize;
    let mut last_error = None;
    for outcome in outcomes {
        match outcome {
            Ok(seed) => seeds.push(seed),
            Err(error) => {
                failed += 1;
                trace(&format!("session_restore_metadata_error {error}"));
                last_error = Some(error);
            }
        }
    }
    RestoredProbeResult {
        seeds,
        failed,
        last_error,
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    }
}

/// Restores one tray tile without decoding the 882×588 main frame or building
/// a wall. The compact source is retained so applying a different subject
/// crop later can re-derive the decorated 142×96 display texture.
fn decode_restored_thumbnail(
    path: &Path,
    max_width: u32,
    max_height: u32,
    subject_aware_crop: bool,
) -> Result<RestoredThumbnailData, String> {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (source, _, _) = decode_photo(path, max_width, max_height, None)?;
        let display = thumbnail_display_image_with_crop(&source, subject_aware_crop);
        Ok(RestoredThumbnailData { source, display })
    }));
    outcome.unwrap_or_else(|_| Err(tr("生成恢复缩略图时发生内部错误").to_owned()))
}

pub(super) struct StillApp {
    pub(super) focus_handle: FocusHandle,
    pub(super) index: usize,
    pub(super) fit_scale: f32,
    pub(super) photos: Vec<PhotoSpec>,
    pub(super) paths: Vec<PathBuf>,
    /// Startup only prepares the ocean full frame. The other entries begin as
    /// real 208×136 thumbnails and are replaced after on-demand full decoding.
    pub(super) full_frames: Vec<Option<Arc<RenderImage>>>,
    /// Real container EXIF read by still_core; None means the file carries no
    /// usable exposure metadata and the card must show file facts instead.
    pub(super) exif_facts: Vec<Option<StillCoreExifFacts>>,
    /// Real Motion Photo / Live Photo container facts. Ordinary still images
    /// and the six built-in samples carry None.
    pub(super) motion_facts: Vec<Option<MotionPhotoFacts>>,
    pub(super) histograms: Vec<Option<HistogramData>>,
    pub(super) environments: Vec<Option<WallLayer>>,
    /// Compact blurred source retained after full decode so applying a new
    /// brightness only rebuilds the tiny wall textures.
    pub(super) wall_recipes: Vec<Option<WallRecipe>>,
    /// Neutral forest wall used only when photo colour following is off.
    /// Built lazily so the default dynamic-colour startup never pays for a
    /// 480×288 CPU material frame it will not display.
    pub(super) base_wall: Option<WallLayer>,
    pub(super) wall_current: WallLayer,
    pub(super) wall_previous: Option<WallLayer>,
    pub(super) wall_transition_started: Option<Instant>,
    pub(super) thumbs: Vec<Arc<RenderImage>>,
    /// Undecorated decoded thumbnail sources retained so the subject-aware
    /// crop preference can be reapplied without reopening any user file.
    pub(super) thumb_sources: Vec<Arc<RenderImage>>,
    /// Immutable startup thumbnail sources used to rebuild the six-photo
    /// collection when an album becomes the active browsing collection.
    pub(super) builtin_thumbs: Vec<Arc<RenderImage>>,
    /// Shared placeholder for metadata-only seeds; identity comparison tells
    /// the visibility-driven tray hydrator which entries still need decoding.
    pub(super) thumbnail_placeholder: Arc<RenderImage>,
    /// Distinct sentinel assigned after a thumbnail decode failure so the
    /// visibility-driven hydrator does not retry a bad seed on every repaint.
    pub(super) thumbnail_failed: Arc<RenderImage>,
    /// (collection epoch, index) tiles currently being decoded on demand.
    pub(super) thumb_hydration_pending: std::collections::HashSet<(u64, usize)>,
    /// True while photos/paths/thumbs describe one opened album rather than
    /// the original six-photo library plus manually appended local files.
    pub(super) album_browse_active: bool,
    /// Cached exhibition-only variant of the current fit frame with the
    /// photo stage's rounded alpha mask baked in.
    pub(super) exhibition_frame: Option<(usize, usize, u32, Arc<RenderImage>)>,
    pub(super) loading: Vec<bool>,
    /// Most-recently selected non-builtin photo indices retained in memory.
    recent_photo_cache: Vec<usize>,
    /// Monotonic epoch of the photo collection arrays. In-flight decodes and
    /// wall rebuilds capture it and discard results after the collection is
    /// replaced (opening a work from another album).
    photo_collection_epoch: u64,
    /// Monotonic epoch of committed-brightness wall rebuilds.
    wall_rebuild_epoch: u64,
    /// HDR headroom probes already running on the background executor.
    hdr_probe_pending: std::collections::HashSet<PathBuf>,
    pub(super) favorites: Vec<bool>,
    pub(super) favorites_store: session::FavoritesStore,
    pub(super) favorites_only: bool,
    pub(super) session: session::SessionData,
    session_ready: bool,
    session_save_generation: u64,
    _window_bounds_subscription: Option<Subscription>,
    pub(super) view_orientation: ViewOrientation,
    pub(super) zoom_before_100: Option<(f32, f32, f32)>,
    pub(super) zoom_100_active: bool,
    pub(super) stage_metrics: Option<StageMetrics>,
    pub(super) slideshow: SlideshowRun,
    slideshow_advancing: bool,
    pending_restore_salon_page: Option<usize>,
    pub(super) export: export::ExportUi,
    pub(super) zoom: f32,
    pub(super) pan_x: f32,
    pub(super) pan_y: f32,
    /// 当前照片的原始分辨率细节源与视口纹理。只保存一份，避免六张照片
    /// 或本地大图在后台长期堆积整幅 RGBA；它们只在首次放大时建立。
    pub(super) zoom_detail_source: Option<(usize, Arc<zoom::DetailRaster>)>,
    pub(super) zoom_detail_loading: Option<(usize, u64)>,
    pub(super) zoom_detail_failed: Option<usize>,
    pub(super) zoom_view: Option<zoom::ZoomView>,
    pub(super) zoom_rendering: Option<zoom::ZoomRenderKey>,
    pub(super) zoom_epoch: u64,
    pub(super) drag: Option<DragState>,
    /// Static cross-dissolve when switching the large photograph. Both images
    /// keep their own natural bounds; only opacity changes.
    pub(super) photo_transition: Option<PhotoTransition>,
    /// Shared short-lived hover animation for the exhibition and minimal
    /// thumbnail rails. It changes only transforms/opacity of cached images.
    pub(super) thumbnail_hover: ThumbnailHoverState,
    /// First visible position owned independently by each tray module. Keeping
    /// the window while the selected photo is already visible prevents a
    /// click from moving its tile out from under the pointer.
    pub(super) exhibition_tray_first: Option<usize>,
    pub(super) minimal_tray_first: Option<usize>,
    pub(super) album_detail_hovered: Option<usize>,
    pub(super) album_wall_hovered: Option<String>,
    /// 当前动态照片的一次性播放会话；完成或切图后自动清空回到静帧。
    pub(super) motion_playback: Option<motion_playback::ActivePlayback>,
    pub(super) motion_playback_ticker_running: bool,
    pub(super) motion_playback_generation: u64,
    pub(super) icons: ControlIcons,
    pub(super) settings: SettingsUi,
    pub(super) _brightness_subscription: Subscription,
    _tray_slider_subscriptions: Vec<Subscription>,
    _window_activation_subscription: Option<Subscription>,
    pub(super) window_active: bool,
    pub(super) ambient_started: Option<Instant>,
    pub(super) ambient_ticker_running: bool,
    #[cfg(target_os = "windows")]
    pub(super) presentation_shape: Option<PresentationShape>,
    /// Last wall material sent to the GPU compositor. Static views keep the
    /// identical material across repaints; skipping the duplicate register
    /// call mirrors `presentation_shape`'s equality cache.
    #[cfg(target_os = "windows")]
    pub(super) presentation_material: Option<Option<still_presentation::WallMaterial>>,
    pub(super) settings_open: bool,
    /// Minimal-mode top controls: visible for the configured dwell interval,
    /// immediately restored by pointer movement into the photo's top band.
    pub(super) minimal_top_visible: bool,
    minimal_top_hovered: bool,
    minimal_top_timer_active: bool,
    minimal_top_timer_generation: u64,
    pub(super) album_open: bool,
    /// Curated wallpaper gallery. It is a top-level view like album; the
    /// viewer's persisted appearance remains untouched so the back control can
    /// return to the last exhibition/minimal choice.
    pub(super) wallpaper_open: bool,
    pub(super) wallpaper_detail_open: bool,
    pub(super) wallpaper_detail_index: usize,
    pub(super) wallpaper_hovered: Option<usize>,
    pub(super) wallpaper_download_feedback: Option<(usize, bool)>,
    wallpaper_download_feedback_generation: u64,
    pub(super) wallpaper_download_pending: Option<usize>,
    pub(super) wallpaper_download_hovered: bool,
    pub(super) wallpaper_gallery_page: usize,
    pub(super) wallpaper_device: wallpaper::WallpaperDevice,
    /// Selected Qiniu phone-wallpaper category. Desktop ignores this value.
    pub(super) wallpaper_phone_category: usize,
    pub(super) wallpaper_phone_home: bool,
    pub(super) wallpaper_source: wallpaper::WallpaperSource,
    pub(super) wallpaper_ratio: wallpaper::WallpaperRatio,
    pub(super) wallpaper_page_animation: u64,
    pub(super) wallpaper_page_direction: i8,
    pub(super) wallpaper_detail_animation: u64,
    pub(super) wallpaper_detail_direction: i8,
    pub(super) wallpapers: Vec<wallpaper::WallpaperEntry>,
    wallpaper_library: wallpaper::WallpaperLibrary,
    pub(super) wallpaper_developer_mode: bool,
    pub(super) wallpaper_uploading: bool,
    pub(super) wallpaper_upload_feedback: Option<(String, bool)>,
    /// Dedicated portrait-ready frames for the gallery. They are warmed after
    /// the first ordinary viewer frame and never borrow mutable state from a
    /// user's active local-photo collection.
    pub(super) wallpaper_frames: Vec<Option<wallpaper::WallpaperFrame>>,
    wallpaper_frames_loading: bool,
    /// Reviewed self-hosted Qiniu catalog. Only fitted display textures live
    /// in memory; encoded bytes and the larger detail texture are fetched only
    /// for an explicitly opened original, then reused for its download.
    pub(super) qiniu_items: Vec<qiniu::QiniuItem>,
    pub(super) qiniu_frames: Vec<Option<Arc<RenderImage>>>,
    pub(super) qiniu_loading: bool,
    pub(super) qiniu_error: Option<String>,
    qiniu_query: Option<String>,
    qiniu_generation: u64,
    pub(super) qiniu_detail_image: Option<(usize, Arc<RenderImage>)>,
    pub(super) qiniu_detail_bytes: Option<Arc<Vec<u8>>>,
    pub(super) qiniu_detail_loading: bool,
    pub(super) qiniu_detail_error: Option<String>,
    qiniu_detail_generation: u64,
    qiniu_download_generation: Option<u64>,
    /// Lossless 2K gallery backdrop and dedicated portrait covers. Both are
    /// prepared once after the ordinary viewer has presented its first frame,
    /// then retained so first and later album entries avoid a decode wait.
    /// Only the CPU textures are warmed here; GPU upload stays lazy.
    pub(super) album_wall: Option<Arc<RenderImage>>,
    pub(super) album_covers: Vec<Option<Arc<RenderImage>>>,
    pub(super) album_print_shadow: Option<Arc<RenderImage>>,
    pub(super) album_wall_loading: bool,
    pub(super) album_wall_error: Option<String>,
    /// Generation invalidates in-flight album asset decodes after leaving.
    album_assets_generation: u64,
    /// Imported folders are real albums on later wall pages. Their bounded
    /// preview textures and portrait cover are prepared once by the worker.
    pub(super) imported_albums: Vec<album::ImportedAlbum>,
    pub(super) album_wall_page: usize,
    pub(super) album_salon: Option<album::AlbumSelection>,
    pub(super) salon_page: usize,
    /// Retained only for the current glide: the outgoing page stays visible
    /// beneath the incoming one until the one-shot animation reaches rest.
    pub(super) album_page_transition: Option<album::AlbumPageTransition>,
    album_page_generation: u64,
    album_scroll_input: album::AlbumScrollInput,
    /// Discrete wheel paging for both thumbnail rails. It shares the album's
    /// notch/trackpad gate so one physical gesture cannot skip several pages.
    tray_scroll_input: album::AlbumScrollInput,
    pub(super) album_import_loading: bool,
    queued_folder_imports: std::collections::VecDeque<PathBuf>,
    album_import_seq: u64,
    /// Newest restored-album preview hydration request; stale results are dropped.
    album_hydrate_seq: u64,
    pub(super) components_initialized: bool,
    /// Monotonic id of the newest open request; stale results are discarded.
    pub(super) open_request_seq: u64,
    /// Latest selected-photo decode request; older retry timers become stale.
    select_retry_seq: u64,
    /// Visible status line while a local image is decoding, or the last error.
    pub(super) notice: Option<Notice>,
    notice_generation: u64,
    pub(super) raw_details_open: bool,
    pub(super) motion_details_open: bool,
    #[cfg(target_os = "windows")]
    pub(super) window_hwnd: Option<isize>,
    /// 用户按 H 请求的原始 HDR 预览；最终由 scRGB 浮点表面直接输出。
    pub(super) hdr_original_active: bool,
    pub(super) hdr_original_loading: bool,
    hdr_original_request: u64,
    pub(super) image_only: Option<ImageOnlyReturn>,
    photo_drag_started: bool,
    pub(super) context_menu: Option<ContextMenuState>,
    /// Last result of the explicit per-user Windows default-viewer action.
    pub(super) association_feedback: Option<String>,
    pub(super) association_guard_enabled: bool,
    association_guard_running: bool,
    association_guard_generation: u64,
}

impl StillApp {
    /// 右侧「原始HDR」入口只读取后台探测结果；渲染路径不再解码文件。
    /// 未知路径在探测完成前按“不可用”处理，完成后再通知界面刷新。
    pub(super) fn hdr_original_available(&self, index: usize) -> bool {
        #[cfg(target_os = "windows")]
        {
            let Some(path) = self.paths.get(index) else {
                return false;
            };
            HDR_AVAILABILITY_CACHE
                .get_or_init(|| std::sync::Mutex::new(Default::default()))
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(path)
                .copied()
                .unwrap_or(false)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = index;
            false
        }
    }

    /// 在后台执行真实的 HDR headroom 探测。结果进入全局缓存，避免在
    /// 信息卡或右键菜单的渲染闭包里做全分辨率解码。
    pub(super) fn probe_hdr_availability(&mut self, index: usize, cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        {
            let Some(spec) = self.photos.get(index).cloned() else {
                return;
            };
            if !matches!(spec.format.as_ref(), "AVIF" | "HEIC" | "HDR" | "EXR") {
                return;
            }
            let Some(path) = self.paths.get(index).cloned() else {
                return;
            };
            let cache =
                HDR_AVAILABILITY_CACHE.get_or_init(|| std::sync::Mutex::new(Default::default()));
            if cache
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains_key(&path)
            {
                return;
            }
            if !self.hdr_probe_pending.insert(path.clone()) {
                return;
            }
            let probe_path = path;
            trace(&format!("hdr_probe_begin file={}", probe_path.display()));
            cx.spawn(async move |this, cx| {
                let target = probe_path.clone();
                let available = cx
                    .background_executor()
                    .spawn(async move {
                        target
                            .to_str()
                            .is_some_and(|text| still_core::hdr_preview_headroom(text).is_ok())
                    })
                    .await;
                HDR_AVAILABILITY_CACHE
                    .get_or_init(|| std::sync::Mutex::new(Default::default()))
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(probe_path.clone(), available);
                let _ = this.update(cx, |this, cx| {
                    this.hdr_probe_pending.remove(&probe_path);
                    trace(&format!(
                        "hdr_probe_ready file={} available={available}",
                        probe_path.display()
                    ));
                    if this.paths.get(this.index) == Some(&probe_path) {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (index, cx);
        }
    }

    pub(super) fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        startup: StartupSeed,
        thumb_sources: Vec<Arc<RenderImage>>,
        startup_path: Option<PathBuf>,
    ) -> Self {
        let startup_was_local = matches!(&startup, StartupSeed::Local(_));
        let (builtin_startup, local_startup, start_empty) = match startup {
            StartupSeed::Builtin(photo) => (Some(photo), None, false),
            StartupSeed::Empty(photo) => (Some(photo), None, true),
            StartupSeed::Local(local) => (None, Some(local), false),
        };
        let focus_handle = cx.focus_handle();
        #[cfg(target_os = "windows")]
        let window_hwnd = super::platform::window_hwnd_key(window);
        #[cfg(target_os = "windows")]
        {
            let icon_installed = super::platform::apply_windows_app_icon(window);
            trace(&format!(
                "windows_app_icon_installed accepted={icon_installed}"
            ));
            let caption_frame_removed = remove_windows_caption_frame(window);
            trace(&format!(
                "windows_caption_frame_removed accepted={caption_frame_removed}"
            ));
            let hit_test_installed = window_hwnd.is_some_and(still_presentation::install_hit_test);
            trace(&format!(
                "presentation_hit_test_installed accepted={hit_test_installed}"
            ));
        }
        window.focus(&focus_handle, cx);
        let mut settings = SettingsUi::new(cx);
        let favorites_store = session::load_favorites();
        let tray_subject_aware_crop = settings.committed.tray_subject_aware_crop;
        let (
            photos,
            paths,
            full_frames,
            exif_facts,
            motion_facts,
            histograms,
            mut environments,
            mut wall_recipes,
            thumbs,
            collection_thumb_sources,
            builtin_thumbs,
            favorites,
            startup_environment,
            startup_recipe,
            startup_rendered_brightness,
        ) = if let Some(local) = local_startup {
            let LocalPhotoData {
                path,
                spec,
                image,
                recipe,
                environment,
                wall_brightness,
                exif,
                motion,
                histogram,
            } = *local;
            let display_thumb = thumbnail_display_image_with_crop(&image, tray_subject_aware_crop);
            let favorite = favorites_store.contains(&path);
            (
                vec![spec],
                vec![path],
                vec![Some(image.clone())],
                vec![exif],
                vec![motion],
                vec![Some(histogram)],
                vec![None],
                vec![None],
                vec![display_thumb],
                vec![image],
                thumb_sources,
                vec![favorite],
                environment,
                recipe,
                wall_brightness,
            )
        } else {
            let StartupPhoto {
                image: main,
                environment,
                recipe,
                environment_brightness,
            } = *builtin_startup.expect("builtin startup seed");
            if start_empty {
                // Empty viewer collections keep every parallel array at length
                // zero. `thumb_sources` still carries all six built-in previews
                // for curated album covers, and the fallback wall seed keeps
                // wallpaper/settings alive without exposing a fake first photo.
                (
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    thumb_sources,
                    Vec::new(),
                    environment,
                    recipe,
                    environment_brightness,
                )
            } else {
                let thumbs: Vec<_> = thumb_sources
                    .iter()
                    .map(|source| {
                        thumbnail_display_image_with_crop(source, tray_subject_aware_crop)
                    })
                    .collect();
                let photos = PHOTOS.to_vec();
                let count = photos.len();
                let main_histogram = HistogramData::analyze(&main);
                let mut full_frames = (0..count).map(|_| None).collect::<Vec<_>>();
                full_frames[0] = Some(main);
                // Only the visible photo's histogram is needed for the first frame.
                // The remaining built-ins derive theirs in the background when
                // first selected, like restored and imported photographs.
                let mut histograms = (0..count).map(|_| None).collect::<Vec<_>>();
                histograms[0] = Some(main_histogram);
                let builtin_paths: Vec<PathBuf> =
                    PHOTOS.iter().map(|spec| photo_path(&spec.file)).collect();
                let favorites = builtin_paths
                    .iter()
                    .map(|path| favorites_store.contains(path))
                    .collect();
                (
                    photos,
                    builtin_paths,
                    full_frames,
                    vec![None; count],
                    vec![None; count],
                    histograms,
                    vec![None; count],
                    vec![None; count],
                    thumbs,
                    thumb_sources.clone(),
                    thumb_sources,
                    favorites,
                    environment,
                    recipe,
                    environment_brightness,
                )
            }
        };
        let restored_library = library::load_imported_library();
        let wallpaper_library = wallpaper::load_wallpaper_library();
        let wallpapers = wallpaper_library.entries();
        let wallpaper_developer_mode = wallpaper::developer_mode_enabled();
        trace(&format!(
            "wallpaper_developer_mode enabled={wallpaper_developer_mode} total={}",
            wallpapers.len()
        ));
        let restored_session = session::load_session();
        let export = export::ExportUi::from_preferences(&settings.committed);
        let association_guard_enabled = file_association::guard_enabled();
        let restore_requested =
            !restored_session.viewer_paths.is_empty() || restored_session.album_open;
        let favorites_only = false;
        let restored_import_seq = restored_library.max_id;
        let brightness = settings.committed.wall_brightness;
        let base_wall =
            (!settings.committed.dynamic_color).then(|| build_still_base_wall(brightness));
        let dynamic_environment = if (brightness - startup_rendered_brightness).abs()
            <= f32::EPSILON
        {
            startup_environment
        } else {
            trace(&format!(
                "startup_wall_rebuild committed={brightness:.3} rendered={startup_rendered_brightness:.3}"
            ));
            render_wall_environment(&startup_recipe, brightness)
        };
        if let Some(environment) = environments.first_mut() {
            *environment = Some(dynamic_environment.clone());
        }
        if let Some(recipe) = wall_recipes.first_mut() {
            *recipe = Some(startup_recipe);
        }
        let initial_wall = if settings.committed.dynamic_color {
            dynamic_environment
        } else {
            base_wall.clone().unwrap_or(dynamic_environment)
        };
        let brightness_subscription = settings.subscribe_brightness(cx);
        let tray_slider_subscriptions = settings.subscribe_tray_sliders(cx);
        let icons = ControlIcons::new();
        let count = photos.len();
        let window_active = false;
        let mut app = Self {
            focus_handle,
            index: 0,
            fit_scale: window.scale_factor().clamp(1.0, 2.0),
            photos,
            paths,
            full_frames,
            exif_facts,
            motion_facts,
            histograms,
            environments,
            wall_recipes,
            base_wall,
            wall_current: initial_wall,
            wall_previous: None,
            wall_transition_started: None,
            thumbs,
            thumb_sources: collection_thumb_sources,
            builtin_thumbs,
            thumbnail_placeholder: fallback_thumbnail(),
            thumbnail_failed: fallback_thumbnail(),
            thumb_hydration_pending: std::collections::HashSet::new(),
            album_browse_active: startup_was_local,
            exhibition_frame: None,
            loading: vec![false; count],
            recent_photo_cache: Vec::new(),
            photo_collection_epoch: 0,
            wall_rebuild_epoch: 0,
            hdr_probe_pending: std::collections::HashSet::new(),
            favorites,
            favorites_store,
            favorites_only,
            session: restored_session,
            session_ready: false,
            session_save_generation: 0,
            _window_bounds_subscription: None,
            view_orientation: ViewOrientation::default(),
            zoom_before_100: None,
            zoom_100_active: false,
            stage_metrics: None,
            slideshow: SlideshowRun::default(),
            slideshow_advancing: false,
            pending_restore_salon_page: None,
            export,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom_detail_source: None,
            zoom_detail_loading: None,
            zoom_detail_failed: None,
            zoom_view: None,
            zoom_rendering: None,
            zoom_epoch: 0,
            drag: None,
            photo_transition: None,
            thumbnail_hover: ThumbnailHoverState::new(),
            exhibition_tray_first: None,
            minimal_tray_first: None,
            album_detail_hovered: None,
            album_wall_hovered: None,
            motion_playback: None,
            motion_playback_ticker_running: false,
            motion_playback_generation: 0,
            icons,
            settings,
            _brightness_subscription: brightness_subscription,
            _tray_slider_subscriptions: tray_slider_subscriptions,
            _window_activation_subscription: None,
            window_active,
            ambient_started: Some(Instant::now()),
            ambient_ticker_running: false,
            #[cfg(target_os = "windows")]
            presentation_shape: None,
            #[cfg(target_os = "windows")]
            presentation_material: None,
            settings_open: false,
            minimal_top_visible: false,
            minimal_top_hovered: false,
            minimal_top_timer_active: false,
            minimal_top_timer_generation: 0,
            album_open: false,
            wallpaper_open: false,
            wallpaper_detail_open: false,
            wallpaper_detail_index: 0,
            wallpaper_hovered: None,
            wallpaper_download_feedback: None,
            wallpaper_download_feedback_generation: 0,
            wallpaper_download_pending: None,
            wallpaper_download_hovered: false,
            wallpaper_gallery_page: 0,
            wallpaper_device: wallpaper::WallpaperDevice::Desktop,
            wallpaper_phone_category: 0,
            wallpaper_phone_home: true,
            // The wallpaper tab opens five category covers; each cover enters
            // the reviewed Qiniu phone-wallpaper carousel for that category.
            wallpaper_source: wallpaper::WallpaperSource::Online,
            wallpaper_ratio: wallpaper::WallpaperRatio::Wide16x9,
            wallpaper_page_animation: 0,
            wallpaper_page_direction: 0,
            wallpaper_detail_animation: 0,
            wallpaper_detail_direction: 0,
            wallpaper_frames: (0..wallpapers.len()).map(|_| None).collect(),
            qiniu_items: Vec::new(),
            qiniu_frames: Vec::new(),
            qiniu_loading: false,
            qiniu_error: None,
            qiniu_query: None,
            qiniu_generation: 0,
            qiniu_detail_image: None,
            qiniu_detail_bytes: None,
            qiniu_detail_loading: false,
            qiniu_detail_error: None,
            qiniu_detail_generation: 0,
            qiniu_download_generation: None,
            wallpapers,
            wallpaper_library,
            wallpaper_developer_mode,
            wallpaper_uploading: false,
            wallpaper_upload_feedback: None,
            wallpaper_frames_loading: false,
            album_wall: None,
            album_covers: vec![None; model::PHOTOS.len()],
            album_print_shadow: None,
            album_wall_loading: false,
            album_wall_error: None,
            album_assets_generation: 0,
            imported_albums: restored_library.albums,
            album_wall_page: 0,
            album_salon: None,
            salon_page: 0,
            album_page_transition: None,
            album_page_generation: 0,
            album_scroll_input: album::AlbumScrollInput::default(),
            tray_scroll_input: album::AlbumScrollInput::default(),
            album_import_loading: false,
            queued_folder_imports: std::collections::VecDeque::new(),
            album_import_seq: restored_import_seq,
            album_hydrate_seq: 0,
            components_initialized: false,
            open_request_seq: 0,
            select_retry_seq: 0,
            notice: None,
            notice_generation: 0,
            raw_details_open: false,
            motion_details_open: false,
            #[cfg(target_os = "windows")]
            window_hwnd,
            hdr_original_active: false,
            hdr_original_loading: false,
            hdr_original_request: 0,
            image_only: None,
            photo_drag_started: false,
            context_menu: None,
            association_feedback: None,
            association_guard_enabled,
            association_guard_running: false,
            association_guard_generation: 0,
        };
        app._window_activation_subscription =
            Some(cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                if this.window_active != active {
                    this.window_active = active;
                    if !active {
                        this.clear_thumbnail_hover();
                    }
                    trace(&format!("window_activation_changed active={active}"));
                    if active {
                        this.ensure_ambient_ticker(cx);
                    }
                    cx.notify();
                }
            }));
        if let Some(saved) = capture_window_geometry(window) {
            app.session.window = Some(saved);
        }
        app._window_bounds_subscription =
            Some(cx.observe_window_bounds(window, |this, window, cx| {
                if let Some(saved) = capture_window_geometry(window)
                    && this.session.window != Some(saved)
                {
                    this.session.window = Some(saved);
                    this.schedule_session_save(cx);
                }
            }));
        #[cfg(target_os = "windows")]
        {
            // Reveal only after real backdrop state, settings and observers are
            // ready. Minimal starts without acrylic and therefore never flashes
            // a rectangular DWM surface before becoming a floating window.
            window.activate_window();
            trace("window_activated_after_frame_sanitized");
        }
        app.ensure_ambient_ticker(cx);
        app.ensure_association_guard(cx);
        app.reset_minimal_top_controls(cx);
        #[cfg(target_os = "windows")]
        match file_association::ensure_thumbnail_provider() {
            Ok(true) => trace("thumbnail_provider_registered current=true"),
            Ok(false) => trace("thumbnail_provider_dll_missing"),
            Err(error) => trace(&format!("thumbnail_provider_registration_failed {error}")),
        }
        #[cfg(target_os = "windows")]
        app.sync_presentation_shape(window);
        if let Some(path) = startup_path {
            trace(&format!("startup_path_requested {}", path.display()));
            app.session_ready = true;
            if startup_was_local {
                app.select(0, cx);
                app.finish_predecoded_startup(path, cx);
            } else {
                app.start_explicit_fallback_batch(path, cx);
            }
        } else if restore_requested {
            app.restore_session_async(cx);
        } else {
            app.session_ready = true;
            app.activate_persisted_favorite_filter(cx);
        }
        app
    }

    fn snapshot_session(&mut self) {
        self.session.viewer_paths = self.paths.clone();
        self.session.viewer_selected = self.paths.get(self.index).cloned();
        self.session.viewer_exclusive = self.album_browse_active;
        self.session.album_open = self.album_open;
        self.session.album_wall_page = self.album_wall_page;
        self.session.salon_page = self.salon_page;
        self.session.album_curated = None;
        self.session.album_imported = None;
        match self.album_salon {
            Some(album::AlbumSelection::Curated(index)) => {
                self.session.album_curated = Some(index);
            }
            Some(album::AlbumSelection::Imported(id)) => {
                self.session.album_imported = self
                    .imported_albums
                    .iter()
                    .find(|album| album.id == id)
                    .map(|album| album.root.clone());
            }
            None => {}
        }
        if let Some(saved) = self.session.window
            && !saved.rect.is_valid()
        {
            self.session.window = None;
        }
    }

    pub(super) fn persist_session(&mut self) {
        if !self.session_ready {
            return;
        }
        self.snapshot_session();
        if let Err(error) = session::save_session(&self.session) {
            trace(&format!("session_save_failed {error}"));
        }
    }

    fn schedule_session_save(&mut self, cx: &mut Context<Self>) {
        if !self.session_ready {
            return;
        }
        self.session_save_generation = self.session_save_generation.wrapping_add(1);
        let generation = self.session_save_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(420))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.session_save_generation == generation {
                    this.persist_session();
                }
            });
        })
        .detach();
    }

    fn activate_persisted_favorite_filter(&mut self, cx: &mut Context<Self>) {
        if self.settings.committed.favorites_only && !self.set_favorites_only(true, "startup", cx) {
            self.settings.committed.favorites_only = false;
            self.settings.draft.favorites_only = false;
            if let Err(error) = self.settings.save() {
                trace(&format!("settings_save_failed {error}"));
            }
        }
    }

    fn restore_session_async(&mut self, cx: &mut Context<Self>) {
        let saved = self.session.clone();
        trace(&format!(
            "session_restore_begin collection={} selected={} album_open={} album_page={} salon_page={}",
            saved.viewer_paths.len(),
            saved
                .viewer_selected
                .as_ref()
                .is_some_and(|path| path.is_file()),
            saved.album_open,
            saved.album_wall_page,
            saved.salon_page
        ));
        if saved.album_open {
            self.album_open = true;
            self.album_salon = None;
            self.salon_page = 0;
            self.reset_album_paging();
            self.request_album_wall_assets(cx);
            let total = album::curated_album_count() + self.imported_albums.len();
            let wall_pages = album::wall_page_count(total).max(1);
            self.album_wall_page = saved.album_wall_page.min(wall_pages - 1);
            self.pending_restore_salon_page = Some(saved.salon_page);
            let launch = if let Some(index) = saved.album_curated
                && index < album::curated_album_count()
            {
                Some(album::AlbumLaunch::Curated(index))
            } else {
                saved.album_imported.as_ref().and_then(|root| {
                    let key = session::path_key(root);
                    self.imported_albums
                        .iter()
                        .find(|album| session::path_key(&album.root) == key)
                        .map(|album| album::AlbumLaunch::Imported(album.id))
                })
            };
            self.session_ready = true;
            if let Some(launch) = launch {
                self.open_album_launch(launch, cx);
            } else {
                self.pending_restore_salon_page = None;
                self.activate_persisted_favorite_filter(cx);
            }
            trace(&format!(
                "session_restore_album wall_page={} has_detail={}",
                self.album_wall_page,
                self.album_salon.is_some()
            ));
            cx.notify();
            return;
        }
        let selected = saved.viewer_selected.clone();
        if saved.viewer_exclusive {
            self.restore_viewer_collection_async(saved.viewer_paths.clone(), selected, true, cx);
            return;
        }
        let builtin_keys: std::collections::HashSet<String> = PHOTOS
            .iter()
            .map(|spec| session::path_key(&photo_path(&spec.file)))
            .collect();
        let extras: Vec<PathBuf> = saved
            .viewer_paths
            .iter()
            .filter(|path| !builtin_keys.contains(&session::path_key(path)))
            .cloned()
            .collect();
        if extras.is_empty() {
            self.session_ready = true;
            if let Some(path) = selected.as_ref()
                && let Some(index) = self.paths.iter().position(|existing| existing == path)
            {
                self.select(index, cx);
            }
            self.activate_persisted_favorite_filter(cx);
            self.persist_session();
        } else {
            self.restore_viewer_collection_async(extras, selected, false, cx);
        }
    }

    /// Restores a viewer session in two decoupled stages. Metadata probes
    /// establish the complete ordered collection first, then the ordinary
    /// on-demand `select` path decodes only the chosen main photograph. Tray
    /// frames are filled by a separate bounded worker pool without ever
    /// allocating a full frame or wall environment for every restored file.
    fn restore_viewer_collection_async(
        &mut self,
        paths: Vec<PathBuf>,
        preferred_selection: Option<PathBuf>,
        replace_collection: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            self.finish_async_restore(cx);
            return;
        }
        self.open_request_seq = self.open_request_seq.wrapping_add(1);
        let request = self.open_request_seq;
        let requested = paths.len();
        let loading_notice = self.show_notice(tr("正在恢复上次会话…"), NoticeTone::Info, cx);
        let parallelism = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(4);
        let metadata_workers = restore_worker_count(requested, parallelism, 4);
        let restore_started = Instant::now();
        cx.spawn(async move |this, cx| {
            let probed = cx
                .background_executor()
                .spawn(async move { probe_restored_photo_seeds(paths, metadata_workers) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.open_request_seq != request {
                    return;
                }
                trace(&format!(
                    "session_restore_metadata_ready accepted={} failed={} requested={requested} workers={metadata_workers} metadata_ms={:.3} elapsed_ms={:.3}",
                    probed.seeds.len(),
                    probed.failed,
                    probed.elapsed_ms,
                    restore_started.elapsed().as_secs_f64() * 1000.0
                ));
                if probed.seeds.is_empty() {
                    this.clear_notice_if(loading_notice, "batch_failed", cx);
                    let detail = probed
                        .last_error
                        .unwrap_or_else(|| tr("没有可读取的图片").to_owned());
                    this.show_notice(tfmt("无法恢复图片：{detail}", &[("detail", &detail)]), NoticeTone::Error, cx);
                    this.finish_async_restore(cx);
                    return;
                }
                let accepted = probed.seeds.len();
                this.clear_notice_if(loading_notice, "opened", cx);
                let summary = if probed.failed == 0 {
                    tfmt("已恢复上次会话 · {accepted} 张照片", &[("accepted", &accepted)])
                } else {
                    tfmt(
                        "已恢复上次会话 · {accepted} 张照片，跳过 {} 个无法读取的文件",
                        &[("accepted", &accepted), ("", &probed.failed)],
                    )
                };
                this.show_notice(summary, NoticeTone::Info, cx);
                let targets = this.install_restored_seed_collection(
                    probed.seeds,
                    replace_collection,
                    preferred_selection.as_deref(),
                    cx,
                );
                let selected_index = this.index;
                let collection_epoch = this.photo_collection_epoch;
                this.finish_async_restore(cx);
                trace(&format!(
                    "session_restore_main_requested index={selected_index} elapsed_ms={:.3}",
                    restore_started.elapsed().as_secs_f64() * 1000.0
                ));
                // If the persisted favorites-only filter opened a missing
                // favorite, that newer request owns the collection now.
                if this.open_request_seq != request {
                    return;
                }
                this.select(this.index, cx);
                this.start_restored_thumbnail_hydration(
                    targets,
                    request,
                    collection_epoch,
                    4,
                    cx,
                );
            });
        })
        .detach();
    }

    fn finish_async_restore(&mut self, cx: &mut Context<Self>) {
        self.session_ready = true;
        self.activate_persisted_favorite_filter(cx);
        self.persist_session();
        trace(&format!(
            "session_restore_ready index={} collection={} favorites_only={}",
            self.index,
            self.paths.len(),
            self.favorites_only
        ));
        cx.notify();
    }

    pub(super) fn ambient_flow_enabled(&self) -> bool {
        if self.settings_open {
            self.settings.draft.ambient_flow
        } else {
            self.settings.committed.ambient_flow
        }
    }

    /// 自动流转用于展陈墙面、极简同宽材质底栏和壁纸页全窗 Surface；
    /// 设置页维持既有预览计时。相册与纯图不绘制该材质，因此立即停止 ticker。
    pub(super) fn ambient_flow_configured(&self) -> bool {
        // The flat empty state paints its own solid ink surface and has no
        // photo pigments to flow. Settings, album and wallpaper still keep
        // their existing material/ticker lifecycles when opened from it.
        if self.photos.is_empty() && !self.settings_open && !self.album_open && !self.wallpaper_open
        {
            return false;
        }
        ambient_material_flow_active(
            self.ambient_flow_enabled(),
            self.settings_open,
            self.settings.committed.appearance,
            self.album_open,
            self.wallpaper_open,
            self.image_only.is_some(),
        )
    }

    /// GPU 材质流转只需约 20fps 的轻量场景提交：每次 tick 只递进 Paper
    /// MeshGradient 的时间并让最终合成层重算，不在 CPU 重建或上传壁纸。
    /// 窗口保持可见但失焦时继续通知绘制，让“流转开启”始终生效。只有
    /// 最小化时跳过本次通知；相册、纯图与关闭流转时停止 ticker。
    pub(super) fn ensure_ambient_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ambient_ticker_running || !self.ambient_flow_configured() {
            return;
        }
        self.ambient_ticker_running = true;
        if self.ambient_started.is_none() {
            self.ambient_started = Some(Instant::now());
        }
        trace(&format!(
            "ambient_flow_started interval_ms={AMBIENT_INTERVAL_MS} mode=presentation_mesh"
        ));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(AMBIENT_INTERVAL_MS))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        #[cfg(target_os = "windows")]
                        let minimized = this
                            .window_hwnd
                            .is_some_and(super::platform::is_window_minimized);
                        #[cfg(not(target_os = "windows"))]
                        let minimized = false;
                        match ambient_tick_decision(this.ambient_flow_configured(), minimized) {
                            AmbientTickDecision::Stop => {
                                this.ambient_ticker_running = false;
                                this.ambient_started = None;
                                trace("ambient_flow_stopped reason=hidden_or_disabled");
                                cx.notify();
                                return false;
                            }
                            AmbientTickDecision::SleepMinimized => return true,
                            AmbientTickDecision::Notify => {}
                        }
                        if this.ambient_started.is_none() {
                            this.ambient_started = Some(Instant::now());
                        }
                        cx.notify();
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

    /// Seconds accumulated by the live GPU colour flow. Unlike the legacy
    /// normalized 24-second preview turn this is intentionally not wrapped:
    /// Paper's spot trajectories have their own longer period, so a modulo
    /// here would create a visible jump. State changes still reset it through
    /// the existing ticker lifecycle.
    pub(super) fn ambient_elapsed_secs(&self) -> f32 {
        if !self.ambient_flow_configured() {
            return 0.0;
        }
        self.ambient_started
            .map(|started| started.elapsed().as_secs_f64() as f32)
            .unwrap_or(0.0)
    }

    fn wall_transition_mix(&self) -> f32 {
        let Some(started) = self.wall_transition_started else {
            return 1.0;
        };
        let t = (started.elapsed().as_secs_f32() / WALL_CROSSFADE.as_secs_f32()).clamp(0.0, 1.0);
        if t < 0.5 {
            4.0 * t * t * t
        } else {
            1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
        }
    }

    /// Registers the material evaluated under transparent GPUI pixels by the
    /// final D3D11 pass. Exhibition maps the mesh across the window; minimal
    /// projects the same organic mesh into its phase-stabilised light ribbon. Settings, album,
    /// pure-photo and HDR views leave the ordinary opaque compositor in charge.
    #[cfg(target_os = "windows")]
    pub(super) fn sync_presentation_material(&mut self, window: &Window) {
        let Some(hwnd) = super::platform::window_hwnd_key(window) else {
            return;
        };
        let viewport = window.viewport_size();
        let logical_w = viewport.width.as_f32().max(1.0);
        let logical_h = viewport.height.as_f32().max(1.0);
        let scale = window.scale_factor().max(0.01);
        let material = if self.image_only.is_some() || self.album_open {
            None
        } else {
            let tune = |mut material: still_presentation::WallMaterial| {
                let prefs = &self.settings.committed;
                let noise_scale = wall_noise_gain(prefs.wall_noise);
                material.grain_mixer = MATERIAL_GRAIN_MIXER * noise_scale;
                material.grain_overlay = MATERIAL_GRAIN_OVERLAY * noise_scale;
                material.saturation = prefs.wall_saturation;
                material.glass = prefs.wall_glass;
                material
            };
            if self.settings_open {
                let mut material = still_presentation::WallMaterial::empty();
                material.layout = still_presentation::WallMaterialLayout::Settings;
                material.bounds = [0.0, 0.0, logical_w * scale, logical_h * scale];
                material.exposure = (self.settings.committed.wall_brightness
                    / DEFAULT_WALL_BRIGHTNESS)
                    .clamp(0.45, 1.5);
                Some(tune(material))
            } else if self.wallpaper_open {
                // The gallery deliberately reuses exhibition's full-window
                // Surface, including its live Paper trajectories and the same
                // brightness/noise/glass controls. Its current placeholder
                // backdrop is the viewer's active wall recipe; no separate
                // colour is invented for the page chrome.
                let time = MATERIAL_TIME_ORIGIN + self.ambient_elapsed_secs() * MATERIAL_FLOW_SPEED;
                let transition = self.wall_transition_mix();
                let previous = if transition < 1.0 {
                    self.wall_previous.as_ref()
                } else {
                    None
                };
                Some(tune(self.wall_current.presentation_material(
                    previous,
                    time,
                    transition,
                    [0.0, 0.0, logical_w * scale, logical_h * scale],
                )))
            } else if self.photos.is_empty() {
                None
            } else {
                match self.settings.committed.appearance {
                    settings::AppearanceMode::Exhibition => {
                        let time = MATERIAL_TIME_ORIGIN
                            + self.ambient_elapsed_secs() * MATERIAL_FLOW_SPEED;
                        let transition = self.wall_transition_mix();
                        let previous = if transition < 1.0 {
                            self.wall_previous.as_ref()
                        } else {
                            None
                        };
                        Some(tune(self.wall_current.presentation_material(
                            previous,
                            time,
                            transition,
                            [0.0, 0.0, logical_w * scale, logical_h * scale],
                        )))
                    }
                    settings::AppearanceMode::Minimal => {
                        let time = MATERIAL_TIME_ORIGIN
                            + self.ambient_elapsed_secs() * MATERIAL_FLOW_SPEED;
                        let spec = &self.photos[self.index];
                        let layout = layout::minimal(
                            logical_w as f64,
                            logical_h as f64,
                            self.view_orientation.oriented_aspect(spec.aspect()),
                        );
                        let dock = layout.dock;
                        Some(tune(self.wall_current.presentation_rail_material(
                            time,
                            [
                                dock.left as f32 * scale,
                                dock.top as f32 * scale,
                                dock.right() as f32 * scale,
                                (dock.top + dock.height) as f32 * scale,
                            ],
                        )))
                    }
                }
            }
        };
        if self.presentation_material.as_ref() != Some(&material) {
            set_wall_material(hwnd, material.clone());
            self.presentation_material = Some(material);
        }
    }

    /// Publishes the logical silhouette for the final GPU presentation pass.
    /// Layout geometry and radius are scaled together to physical pixels; the
    /// fragment shader turns them into continuous coverage. This replaces the
    /// old GPUI-rounded + SetWindowRgn double shaping entirely.
    #[cfg(target_os = "windows")]
    pub(super) fn sync_presentation_shape(&mut self, window: &Window) {
        let viewport = window.viewport_size();
        let width = viewport.width.as_f32() as f64;
        let height = viewport.height.as_f32() as f64;
        let maximized = window.is_maximized();
        let minimal_mode = !self.settings_open
            && !self.album_open
            && !self.wallpaper_open
            && !self.photos.is_empty()
            && self.settings.committed.appearance == settings::AppearanceMode::Minimal;
        let physical = if self.image_only.is_some() {
            PresentationShape::Full
        } else if minimal_mode {
            let spec = &self.photos[self.index];
            let layout = layout::minimal(
                width,
                height,
                self.view_orientation.oriented_aspect(spec.aspect()),
            );
            super::shell::WindowShape::minimal(layout.photo, layout.dock, maximized)
                .presentation(window.scale_factor())
        } else {
            let layout = layout::soft(width, height, false, false, 1.5);
            super::shell::WindowShape::exhibition(layout.panel, maximized)
                .presentation(window.scale_factor())
        };
        if self.presentation_shape.as_ref() == Some(&physical) {
            return;
        }
        let Some(hwnd) = super::platform::window_hwnd_key(window) else {
            trace(&format!(
                "presentation_shape_failed mode={} maximized={maximized} reason=no_hwnd",
                if minimal_mode { "minimal" } else { "panel" }
            ));
            return;
        };
        set_presentation_shape(hwnd, physical.clone());
        self.presentation_shape = Some(physical);
        trace(&format!(
            "presentation_shape_committed mode={} maximized={maximized} dpi_scale={:.3}",
            if minimal_mode { "minimal" } else { "panel" },
            window.scale_factor()
        ));
    }

    pub(super) fn begin_wall_transition(&mut self, environment: WallLayer, cx: &mut Context<Self>) {
        self.wall_previous = Some(self.wall_current.clone());
        self.wall_current = environment;
        self.wall_transition_started = Some(Instant::now());
        trace("wall_transition_begin");
        cx.notify();
    }

    /// Retires the previous wall once the shared 520 ms transition elapsed.
    /// Called at the top of every render; `request_animation_frame` keeps
    /// frames coming only while a transition is actually in flight.
    pub(super) fn advance_wall_transition(&mut self) {
        if self
            .wall_transition_started
            .is_some_and(|started| started.elapsed() >= WALL_CROSSFADE)
        {
            self.wall_previous = None;
            self.wall_transition_started = None;
            trace("wall_transition_complete");
        }
    }

    pub(super) fn photo_transition_mix(&self) -> f32 {
        let Some(transition) = self.photo_transition.as_ref() else {
            return 1.0;
        };
        let t = (transition.started.elapsed().as_secs_f32() / PHOTO_CROSSFADE.as_secs_f32())
            .clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    pub(super) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(spec) = self.photos.get(index).cloned() else {
            return;
        };
        self.select_retry_seq = self.select_retry_seq.wrapping_add(1);
        if self.favorites_only && !self.favorites.get(index).copied().unwrap_or(false) {
            return;
        }
        self.ensure_visible_thumbnails(&[index], cx);
        if self.slideshow.active && !self.slideshow_advancing {
            self.stop_slideshow("manual_select", cx);
        }
        let select_started = Instant::now();
        self.note_recent_photo(index);
        if self.index != index {
            self.cancel_hdr_original_preview("photo_switch");
            let previous_image = self.current_playback_image().unwrap_or_else(|| {
                self.full_frames[self.index]
                    .as_ref()
                    .unwrap_or(&self.thumbs[self.index])
                    .clone()
            });
            self.photo_transition =
                self.view_orientation
                    .is_identity()
                    .then_some(PhotoTransition {
                        index: self.index,
                        image: previous_image,
                        started: Instant::now(),
                    });
            self.clear_zoom_for_new_photo();
            self.raw_details_open = false;
            self.motion_details_open = false;
            self.index = index;
            self.evict_photo_caches_outside_recent(index);
            self.zoom = 1.0;
            self.pan_x = 0.0;
            self.pan_y = 0.0;
            self.view_orientation = ViewOrientation::default();
            self.zoom_before_100 = None;
            self.zoom_100_active = false;
            self.drag = None;
            if self.settings.committed.dynamic_color
                && let Some(environment) = self.environments[index].clone()
            {
                self.begin_wall_transition(environment, cx);
            }
            trace(&format!("select index={index} file={}", spec.file));
        }
        self.probe_hdr_availability(index, cx);
        if self.full_frames[index].is_some() && crate::trace_enabled() {
            trace(&format!(
                "full_frame_cached index={index} since_select_ms={:.3}",
                select_started.elapsed().as_secs_f64() * 1000.0
            ));
        }
        if self.full_frames[index].is_none() && !self.loading[index] {
            let active_other = self
                .loading
                .iter()
                .enumerate()
                .any(|(other, &loading)| loading && other != index);
            if active_other {
                let retry_seq = self.select_retry_seq;
                let epoch = self.photo_collection_epoch;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(25))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.select_retry_seq != retry_seq
                            || this.photo_collection_epoch != epoch
                            || this.index != index
                            || this.full_frames.get(index).is_some()
                            || this.loading.get(index).copied().unwrap_or(false)
                        {
                            return;
                        }
                        this.select(index, cx);
                    });
                })
                .detach();
            } else {
                self.loading[index] = true;
                let path = self.paths[index].clone();
                let path_guard = path.clone();
                let collection_epoch = self.photo_collection_epoch;
                let wall_brightness = self.settings.committed.wall_brightness;
                let read_local_facts = spec.badge == "LOCAL FILE · ORIGINAL";
                let facts_path = path.clone();
                let (fit_w, fit_h) = scaled_target(882, 588, self.fit_scale);
                cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        if crate::trace_enabled() {
                            trace(&format!(
                                "select_bg_begin index={index} since_select_ms={:.3}",
                                select_started.elapsed().as_secs_f64() * 1000.0
                            ));
                        }
                        let decode_started = Instant::now();
                        // The photo frame is decoded alone. Palette, wall
                        // textures and histogram are derived afterwards so the
                        // UI never waits another ~22 ms for the new wall.
                        let decoded = decode_photo(&path, fit_w, fit_h, None);
                        if crate::trace_enabled() {
                            trace(&format!(
                                "select_bg_end index={index} decode_ms={:.3} since_select_ms={:.3}",
                                decode_started.elapsed().as_secs_f64() * 1000.0,
                                select_started.elapsed().as_secs_f64() * 1000.0
                            ));
                        }
                        decoded
                    })
                    .await;
                let after_background_ms = select_started.elapsed().as_secs_f64() * 1000.0;
                let wall_image = match &result {
                    Ok((image, _, _)) => Some(image.clone()),
                    Err(_) => None,
                };
                let photo_ready = this
                    .update(cx, |this, cx| -> bool {
                        let update_started = Instant::now();
                        if crate::trace_enabled() {
                            trace(&format!(
                                "select_update_begin index={index} since_select_ms={:.3} after_bg_ms={:.3}",
                                select_started.elapsed().as_secs_f64() * 1000.0,
                                after_background_ms
                            ));
                        }
                        // Opening a work from another album replaces the whole
                        // collection. Discard results from the previous generation
                        // instead of writing an index into the new arrays.
                        if this.photo_collection_epoch != collection_epoch
                            || this.paths.get(index) != Some(&path_guard)
                        {
                            return false;
                        }
                        this.loading[index] = false;
                        if !this.cache_retained(index) {
                            return false;
                        }
                        let ready = match result {
                            Ok((image, _, _)) => {
                                this.full_frames[index] = Some(image);
                                this.environments[index] = None;
                                this.wall_recipes[index] = None;
                                this.probe_hdr_availability(index, cx);
                                trace(&format!("full_frame_ready index={index}"));
                                true
                            }
                            Err(error) => {
                                trace(&format!("full_frame_error index={index} {error}"));
                                if this.slideshow.active {
                                    this.stop_slideshow("decode_error", cx);
                                }
                                false
                            }
                        };
                        if crate::trace_enabled() {
                            trace(&format!(
                                "select_update_end index={index} update_ms={:.3} since_select_ms={:.3}",
                                update_started.elapsed().as_secs_f64() * 1000.0,
                                select_started.elapsed().as_secs_f64() * 1000.0
                            ));
                        }
                        cx.notify();
                        ready
                    })
                    .unwrap_or(false);
                if !photo_ready {
                    return;
                }
                let Some(wall_image) = wall_image else {
                    return;
                };
                let wall_result = cx
                    .background_executor()
                    .spawn(async move {
                        let derive_started = Instant::now();
                        let derived = derive_wall_from_image(&wall_image, wall_brightness);
                        // The histogram is also kept off the photo-ready path.
                        let histogram = HistogramData::analyze(&wall_image);
                        // Restored and on-demand local frames carry no facts
                        // yet. Read EXIF and motion containers with the wall
                        // derivation so a dynamic photograph can begin its
                        // one-shot playback as soon as this work returns.
                        let (exif, motion) = if read_local_facts {
                            (
                                facts_path.to_str().and_then(still_core::read_exif_path),
                                still_core::probe_motion_photo_path(&facts_path),
                            )
                        } else {
                            (None, None)
                        };
                        if crate::trace_enabled() {
                            trace(&format!(
                                "wall_derive_end index={index} derive_ms={:.3} since_select_ms={:.3}",
                                derive_started.elapsed().as_secs_f64() * 1000.0,
                                select_started.elapsed().as_secs_f64() * 1000.0
                            ));
                        }
                        (derived, histogram, exif, motion)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.photo_collection_epoch != collection_epoch
                        || this.paths.get(index) != Some(&path_guard)
                        || !this.cache_retained(index)
                    {
                        return;
                    }
                    let (derived, histogram, exif, motion) = wall_result;
                    this.histograms[index] = Some(histogram);
                    if read_local_facts {
                        this.exif_facts[index] = exif;
                        this.motion_facts[index] = motion;
                        if this.index == index && this.motion_facts[index].is_some() {
                            this.start_motion_playback(index, cx);
                        }
                    }
                    let mut wall = None;
                    if let Some((mut layer, recipe)) = derived {
                        if (this.settings.committed.wall_brightness - wall_brightness).abs()
                            > f32::EPSILON
                        {
                            // Brightness changed while this photo was decoding.
                            layer = render_wall_environment(
                                &recipe,
                                this.settings.committed.wall_brightness,
                            );
                        }
                        this.wall_recipes[index] = Some(recipe);
                        this.environments[index] = Some(layer.clone());
                        wall = Some(layer);
                    }
                    if this.settings.committed.dynamic_color
                        && this.index == index
                        && let Some(environment) = wall
                    {
                        this.begin_wall_transition(environment, cx);
                    }
                    if crate::trace_enabled() {
                        trace(&format!(
                            "wall_ready index={index} since_select_ms={:.3}",
                            select_started.elapsed().as_secs_f64() * 1000.0
                        ));
                    }
                    cx.notify();
                });
            })
            .detach();
            }
        }
        // 每次真正选中一张动态照片都从静帧封面开始自动播放一次；普通图片
        // 会在这里停止上一段播放并保持原静帧路径。
        self.start_motion_playback(index, cx);
        if self.session_ready && !self.slideshow_advancing {
            self.persist_session();
        }
        // The first photo opened from the flat empty state starts the wall
        // flow again; once running this is a cheap no-op.
        self.ensure_ambient_ticker(cx);
        cx.notify();
    }

    /// Default built-in browsing keeps all six warm as before. Album browsing
    /// and local photos keep only the current photo plus a small recent LRU,
    /// so back-and-forth switching reuses the decoded frame and wall.
    fn note_recent_photo(&mut self, index: usize) {
        if !self.album_browse_active && index < model::PHOTOS.len() {
            return;
        }
        touch_recent_index(&mut self.recent_photo_cache, index);
    }

    fn cache_retained(&self, index: usize) -> bool {
        recent_cache_keeps(
            self.album_browse_active,
            self.index,
            index,
            &self.recent_photo_cache,
        )
    }

    fn evict_photo_caches_outside_recent(&mut self, current: usize) {
        let keep_builtin = !self.album_browse_active;
        let recent = self.recent_photo_cache.clone();
        for index in 0..self.photos.len() {
            if index == current || (keep_builtin && index < model::PHOTOS.len()) {
                continue;
            }
            if recent.contains(&index) {
                continue;
            }
            self.full_frames[index] = None;
            self.environments[index] = None;
            self.wall_recipes[index] = None;
            self.histograms[index] = None;
        }
    }

    pub(super) fn previous(&mut self, _: &Previous, _window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        if let Some(index) = self.adjacent_view_index(false) {
            self.select(index, cx);
        }
    }

    pub(super) fn next(&mut self, _: &Next, _window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        if let Some(index) = self.adjacent_view_index(true) {
            self.select(index, cx);
        }
    }

    pub(super) fn next_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.adjacent_view_index(true) {
            self.select(index, cx);
        }
    }

    pub(super) fn previous_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.adjacent_view_index(false) {
            self.select(index, cx);
        }
    }

    /// Next/previous within the visible collection. Favorites-only traverses
    /// only starred paths and wraps within that smaller set.
    pub(super) fn adjacent_view_index(&self, forward: bool) -> Option<usize> {
        let len = self.photos.len();
        if len == 0 {
            return None;
        }
        if !self.favorites_only {
            return Some(if forward {
                (self.index + 1) % len
            } else {
                (self.index + len - 1) % len
            });
        }
        for step in 1..=len {
            let index = if forward {
                (self.index + step) % len
            } else {
                (self.index + len - step % len) % len
            };
            if self.favorites.get(index).copied().unwrap_or(false) {
                return Some(index);
            }
        }
        None
    }

    pub(super) fn open_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_open_dialog(cx);
    }

    /// Enter on the first-launch flat empty state opens the same native picker
    /// as the centre button. The listener lives only on the empty-state root,
    /// so normal viewer/settings/dialog key handling is never touched.
    pub(super) fn empty_state_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "enter" || event.keystroke.modifiers.modified() || event.is_held {
            return;
        }
        if !self.photos.is_empty()
            || self.settings_open
            || self.album_open
            || self.wallpaper_open
            || self.image_only.is_some()
        {
            return;
        }
        self.begin_open_dialog(cx);
    }

    fn begin_open_dialog(&mut self, cx: &mut Context<Self>) {
        trace("open_dialog_requested");
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(tr("打开图片"))),
        });
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => {
                    trace("open_dialog_cancelled");
                    Vec::new()
                }
                _ => {
                    trace("open_dialog_failed");
                    Vec::new()
                }
            };
            if paths.is_empty() {
                return;
            }
            trace(&format!(
                "open_dialog_selected count={} first={}",
                paths.len(),
                paths[0].display()
            ));
            let _ = this.update(cx, |this, cx| this.open_paths_async(paths, cx));
        })
        .detach();
    }

    pub(super) fn on_files_dropped(
        &mut self,
        dropped: &gpui::ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut files = Vec::new();
        let mut directories = Vec::new();
        for path in dropped.paths() {
            if path.is_dir() {
                directories.push(path.clone());
            } else if path.is_file() {
                files.push(path.clone());
            }
        }
        if !files.is_empty() && !directories.is_empty() {
            self.show_notice(
                tr("请分开拖入：多张图片作为查看列表，一个或多个文件夹作为相册导入"),
                NoticeTone::Error,
                cx,
            );
            return;
        }
        if !files.is_empty() {
            if self.settings_open {
                self.settings.cancel(window, cx);
                self.settings_open = false;
            }
            if self.image_only.is_some() {
                self.exit_image_only(window, cx, "file_drop");
            }
            self.wallpaper_open = false;
            self.wallpaper_detail_open = false;
            self.wallpaper_hovered = None;
            self.album_open = false;
            self.release_album_assets("leave_album");
            self.album_salon = None;
            self.salon_page = 0;
            self.reset_album_paging();
            trace(&format!(
                "file_drop_open count={} first={}",
                files.len(),
                files[0].display()
            ));
            self.open_paths_async(files, cx);
        } else if !directories.is_empty() {
            if self.settings_open {
                self.settings.cancel(window, cx);
                self.settings_open = false;
            }
            if self.image_only.is_some() {
                self.exit_image_only(window, cx, "folder_drop");
            }
            self.wallpaper_open = false;
            self.wallpaper_detail_open = false;
            self.wallpaper_hovered = None;
            self.album_open = true;
            self.album_salon = None;
            self.salon_page = 0;
            self.reset_album_paging();
            self.request_album_wall_assets(cx);
            trace(&format!(
                "file_drop_import_folders count={} first={}",
                directories.len(),
                directories[0].display()
            ));
            self.queued_folder_imports.extend(directories);
            self.start_next_folder_import(cx);
            self.persist_session();
        }
    }

    fn start_next_folder_import(&mut self, cx: &mut Context<Self>) {
        if self.album_import_loading {
            return;
        }
        if let Some(path) = self.queued_folder_imports.pop_front() {
            self.start_folder_import(path, cx);
        }
    }

    /// Show one transient notice centred over the photo for two seconds.
    /// The generation token makes newer notices win over older timeout timers.
    pub(super) fn show_notice(
        &mut self,
        text: impl Into<String>,
        tone: NoticeTone,
        cx: &mut Context<Self>,
    ) -> u64 {
        const NOTICE_DURATION: Duration = Duration::from_secs(2);
        self.notice_generation = self.notice_generation.wrapping_add(1);
        let generation = self.notice_generation;
        let text = text.into();
        trace(&format!(
            "notice_show generation={generation} tone={tone:?} text={text}"
        ));
        self.notice = Some(Notice {
            text,
            tone,
            generation,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .notice
                    .as_ref()
                    .is_some_and(|notice| notice.generation == generation)
                {
                    this.notice = None;
                    trace(&format!(
                        "notice_hide generation={generation} reason=timeout"
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
        generation
    }

    fn clear_notice_if(&mut self, generation: u64, reason: &str, cx: &mut Context<Self>) {
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| notice.generation == generation)
        {
            self.notice = None;
            trace(&format!(
                "notice_hide generation={generation} reason={reason}"
            ));
            cx.notify();
        }
    }

    pub(super) fn show_zoom_notice(&mut self, cx: &mut Context<Self>) {
        let text = zoom_notice_text(self.zoom);
        self.show_notice(text, NoticeTone::Zoom, cx);
    }

    pub(super) fn open_raw_details(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = self.photos.get(self.index).cloned() else {
            return;
        };
        if spec.format.as_ref() != "RAW" {
            return;
        }
        self.raw_details_open = true;
        self.motion_details_open = false;
        trace(&format!(
            "raw_details_opened index={} file={}",
            self.index, spec.file
        ));
        cx.notify();
    }

    pub(super) fn close_raw_details_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_raw_details("button", cx);
    }

    fn close_raw_details(&mut self, source: &str, cx: &mut Context<Self>) {
        if self.raw_details_open {
            self.raw_details_open = false;
            trace(&format!("raw_details_closed source={source}"));
            cx.notify();
        }
    }

    pub(super) fn open_motion_details(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(spec) = self.photos.get(self.index).cloned() else {
            return;
        };
        let Some(facts) = self.motion_facts.get(self.index).and_then(Option::as_ref) else {
            return;
        };
        self.motion_details_open = true;
        self.raw_details_open = false;
        trace(&format!(
            "motion_details_opened index={} file={} kind={:?} container={}",
            self.index, spec.file, facts.kind, facts.container
        ));
        cx.notify();
    }

    pub(super) fn close_motion_details_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_motion_details("button", cx);
    }

    fn close_motion_details(&mut self, source: &str, cx: &mut Context<Self>) {
        if self.motion_details_open {
            self.motion_details_open = false;
            trace(&format!("motion_details_closed source={source}"));
            cx.notify();
        }
    }

    /// Open a file from Explorer / “Open with”. Its containing directory is
    /// inspected once and direct sibling images join the observation list;
    /// the explicitly opened file stays first and becomes current as soon as
    /// its own background decode finishes.
    pub(super) fn open_path_async(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (paths, discovered) = crate::sibling_images::discover(&path);
        trace(&format!(
            "directory_images_discovered directory={} opened={} discovered={} selected={}",
            path.parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default(),
            paths.len(),
            discovered,
            path.display()
        ));
        // An explicit open starts a fresh viewing collection. It must never
        // append to a restored previous session or to the built-in samples.
        self.open_paths_impl(
            paths,
            Some(path),
            OpenBatchOptions {
                replace_collection: true,
                record_recent: true,
                restoring_session: false,
            },
            cx,
        );
    }

    /// The explicit startup file was already decoded before the window opened
    /// and installed as the initial collection. Append its direct sibling
    /// images without decoding the requested file a second time.
    fn finish_predecoded_startup(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (paths, discovered) = crate::sibling_images::discover(&path);
        trace(&format!(
            "directory_images_discovered directory={} opened={} discovered={} selected={}",
            path.parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default(),
            paths.len(),
            discovered,
            path.display()
        ));
        self.session.record_recent(&path);
        self.persist_session();
        let siblings: Vec<PathBuf> = paths
            .into_iter()
            .filter(|candidate| candidate != &path)
            .collect();
        if siblings.is_empty() {
            self.show_notice(tr("已打开 1 张图片"), NoticeTone::Info, cx);
            return;
        }
        // Siblings only need metadata and a compact tray tile to become
        // selectable. Their 882×588 main frame and wall environment are decoded
        // on demand by the normal `select` path, so a directory of six photos
        // does not pin six full frames plus six wall textures in memory.
        self.open_request_seq = self.open_request_seq.wrapping_add(1);
        let request = self.open_request_seq;
        let requested = siblings.len();
        let loading_notice = self.show_notice(
            tfmt(
                "正在读取 {requested} 张同目录图片…",
                &[("requested", &requested)],
            ),
            NoticeTone::Info,
            cx,
        );
        let parallelism = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(4);
        let metadata_workers = restore_worker_count(requested, parallelism, 4);
        let started = Instant::now();
        let preferred = path.clone();
        cx.spawn(async move |this, cx| {
            let probed = cx
                .background_executor()
                .spawn(async move { probe_restored_photo_seeds(siblings, metadata_workers) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.open_request_seq != request {
                    return;
                }
                this.clear_notice_if(loading_notice, "siblings", cx);
                if probed.seeds.is_empty() {
                    this.show_notice(
                        if probed.failed > 0 {
                            tfmt("已打开 1 张图片，跳过 {} 个无法读取的文件", &[("", &(probed.failed))])
                        } else {
                            tr("已打开 1 张图片").to_owned()
                        },
                        NoticeTone::Info,
                        cx,
                    );
                    this.persist_session();
                    return;
                }
                let accepted = probed.seeds.len();
                for seed in &probed.seeds {
                    this.session.record_recent(&seed.path);
                }
                let _ = this.install_restored_seed_collection(
                    probed.seeds,
                    false,
                    Some(&preferred),
                    cx,
                );
                this.persist_session();
                let summary = if probed.failed == 0 {
                    tfmt("已打开 {} 张图片", &[("", &(accepted + 1))])
                } else {
                    tfmt("已打开 {} 张图片，跳过 {} 个无法读取的文件", &[("", &(accepted + 1)), ("", &(probed.failed))])
                };
                this.show_notice(summary, NoticeTone::Info, cx);
                trace(&format!(
                    "predecoded_startup_siblings_installed opened={} failed={} requested={} collection={} metadata_ms={:.3} elapsed_ms={:.3}",
                    accepted + 1,
                    probed.failed,
                    requested,
                    this.paths.len(),
                    probed.elapsed_ms,
                    started.elapsed().as_secs_f64() * 1000.0
                ));
                cx.notify();
            });
        })
        .detach();
    }

    /// When the explicit startup target itself is unreadable, keep the built-in
    /// samples on screen while probing only its direct siblings. The first
    /// usable sibling replaces that fallback collection through the same
    /// metadata-seed + on-demand-decode path as a normal explicit open, instead
    /// of eagerly full-decoding every sibling.
    fn start_explicit_fallback_batch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (paths, discovered) = crate::sibling_images::discover(&path);
        trace(&format!(
            "directory_images_discovered directory={} opened={} discovered={} selected={} fallback=true",
            path.parent()
                .map(|parent| parent.display().to_string())
                .unwrap_or_default(),
            paths.len(),
            discovered,
            path.display()
        ));
        let siblings: Vec<PathBuf> = paths
            .into_iter()
            .filter(|candidate| candidate != &path)
            .collect();
        if siblings.is_empty() {
            self.show_notice(tr("无法打开图片：没有可读取的图片"), NoticeTone::Error, cx);
            return;
        }
        self.open_request_seq = self.open_request_seq.wrapping_add(1);
        let request = self.open_request_seq;
        let requested = siblings.len();
        let loading_notice = self.show_notice(
            tfmt(
                "正在读取 {requested} 张同目录图片…",
                &[("requested", &requested)],
            ),
            NoticeTone::Info,
            cx,
        );
        let parallelism = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(4);
        let metadata_workers = restore_worker_count(requested, parallelism, 4);
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            let probed = cx
                .background_executor()
                .spawn(async move { probe_restored_photo_seeds(siblings, metadata_workers) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.open_request_seq != request {
                    return;
                }
                this.clear_notice_if(loading_notice, "fallback_batch", cx);
                if probed.seeds.is_empty() {
                    this.show_notice(tr("无法打开图片：没有可读取的图片"), NoticeTone::Error, cx);
                    return;
                }
                let accepted = probed.seeds.len();
                for seed in &probed.seeds {
                    this.session.record_recent(&seed.path);
                }
                let _ = this.install_restored_seed_collection(
                    probed.seeds,
                    true,
                    None,
                    cx,
                );
                let selected = this.index;
                this.persist_session();
                let summary = if probed.failed == 0 {
                    tfmt("已打开 {accepted} 张图片", &[("accepted", &accepted)])
                } else {
                    tfmt(
                        "已打开 {accepted} 张图片，跳过 {} 个无法读取的文件",
                        &[("accepted", &accepted), ("", &(probed.failed + 1))],
                    )
                };
                this.show_notice(summary, NoticeTone::Info, cx);
                trace(&format!(
                    "explicit_fallback_batch_installed opened={} rejected={} requested={} collection={} metadata_ms={:.3} elapsed_ms={:.3}",
                    accepted,
                    probed.failed + 1,
                    requested,
                    this.paths.len(),
                    probed.elapsed_ms,
                    started.elapsed().as_secs_f64() * 1000.0
                ));
                this.select(selected, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens a persisted recent or favorite entry chosen from the settings
    /// deck. Unsaved draft changes are cancelled exactly like the Cancel button.
    pub(super) fn open_saved_path_from_settings(
        &mut self,
        path: PathBuf,
        keep_favorite_filter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.is_file() {
            self.show_notice(
                tr("该路径已失效，源文件已移动或删除"),
                NoticeTone::Error,
                cx,
            );
            return;
        }
        if self.settings_open {
            self.settings.cancel(window, cx);
            self.settings_open = false;
        }
        if self.image_only.is_some() {
            self.exit_image_only(window, cx, "open_saved_path");
        }
        if !keep_favorite_filter && (self.favorites_only || self.settings.committed.favorites_only)
        {
            self.favorites_only = false;
            self.settings.committed.favorites_only = false;
            self.settings.draft.favorites_only = false;
            if let Err(error) = self.settings.save() {
                trace(&format!("settings_save_failed {error}"));
            }
        }
        self.wallpaper_open = false;
        self.wallpaper_detail_open = false;
        self.wallpaper_hovered = None;
        self.reset_qiniu_detail_state();
        self.album_open = false;
        self.release_album_assets("leave_album");
        self.album_salon = None;
        self.salon_page = 0;
        self.reset_album_paging();
        self.photo_transition = None;
        self.clear_thumbnail_hover();
        self.raw_details_open = false;
        self.motion_details_open = false;
        trace(&format!("saved_path_open path={}", path.display()));
        self.open_path_async(path, cx);
    }

    /// Opens a batch in the native dialog's order. Images are decoded one at a
    /// time so a multi-selection cannot create an unbounded decode-memory
    /// spike; failures are isolated, the first successfully opened image
    /// replaces the current collection, and its batch companions then extend
    /// that fresh collection.
    pub(super) fn open_paths_async(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        // Native multi-select and drag/drop are also an explicit new list.
        self.open_paths_impl(
            paths,
            None,
            OpenBatchOptions {
                replace_collection: true,
                record_recent: true,
                restoring_session: false,
            },
            cx,
        );
    }

    fn open_paths_impl(
        &mut self,
        paths: Vec<PathBuf>,
        preferred_selection: Option<PathBuf>,
        options: OpenBatchOptions,
        cx: &mut Context<Self>,
    ) {
        let OpenBatchOptions {
            replace_collection,
            record_recent,
            restoring_session,
        } = options;
        if paths.is_empty() {
            if restoring_session {
                self.finish_async_restore(cx);
            }
            return;
        }
        self.open_request_seq = self.open_request_seq.wrapping_add(1);
        let request = self.open_request_seq;
        let total = paths.len();
        let requested = paths.clone();
        let loading_text = if restoring_session {
            tr("正在恢复上次会话…").to_owned()
        } else if total == 1 {
            tr("正在打开图片…").to_owned()
        } else {
            tfmt("正在打开 {total} 张图片…", &[("total", &total)])
        };
        let loading_notice = self.show_notice(loading_text, NoticeTone::Info, cx);
        let fit_scale = self.fit_scale;
        let wall_brightness = self.settings.committed.wall_brightness;
        cx.spawn(async move |this, cx| {
            let mut opened = 0usize;
            let mut failed = 0usize;
            let mut last_error = None;
            let mut replaced_with_explicit = false;
            for decode_path in paths {
                let path_for_log = decode_path.clone();
                let decoded = cx
                    .background_executor()
                    .spawn(
                        async move { decode_local_photo(decode_path, fit_scale, wall_brightness) },
                    )
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.open_request_seq != request {
                            return false;
                        }
                        match decoded {
                            Ok(local) => {
                                let opened_path = local.path.clone();
                                let added_index = if replace_collection {
                                    // The first decoded image replaces any
                                    // startup collection immediately. Later
                                    // siblings extend that fresh collection;
                                    // they must never be appended to the old
                                    // session or to the built-in samples.
                                    if replaced_with_explicit {
                                        this.add_local_inner(local, false, cx)
                                    } else {
                                        replaced_with_explicit = true;
                                        let selected = this.replace_with_local_collection(
                                            vec![local],
                                            preferred_selection.as_deref(),
                                            cx,
                                        );
                                        if let Some(index) = selected {
                                            this.select(index, cx);
                                        }
                                        None
                                    }
                                } else {
                                    this.add_local_inner(local, false, cx)
                                };
                                if record_recent {
                                    this.session.record_recent(&opened_path);
                                }
                                if !replace_collection
                                    && let (Some(index), Some(preferred)) =
                                        (added_index, preferred_selection.as_ref())
                                    && (preferred == &opened_path
                                        || session::path_key(preferred)
                                            == session::path_key(&opened_path))
                                {
                                    // Directory companions continue decoding
                                    // in the background after the requested
                                    // photo is already visible and selected.
                                    this.select(index, cx);
                                }
                                opened += 1;
                            }
                            Err(error) => {
                                failed += 1;
                                last_error = Some(error.clone());
                                trace(&format!(
                                    "local_decode_error file={} {error}",
                                    path_for_log.display()
                                ));
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if this.open_request_seq != request {
                    return;
                }
                if opened > 0 {
                    this.clear_notice_if(loading_notice, "opened", cx);
                    let selected = if !replace_collection {
                        preferred_selection
                            .as_ref()
                            .and_then(|preferred| {
                                this.paths.iter().position(|existing| {
                                    existing == preferred
                                        || session::path_key(existing)
                                            == session::path_key(preferred)
                                })
                            })
                            .or_else(|| {
                                requested.iter().find_map(|path| {
                                    this.paths.iter().position(|existing| existing == path)
                                })
                            })
                    } else {
                        None
                    };
                    if let Some(index) = selected {
                        this.select(index, cx);
                    }
                    let summary = if failed == 0 {
                        if restoring_session {
                            tfmt("已恢复上次会话 · {opened} 张照片", &[("opened", &opened)])
                        } else if opened == 1 {
                            tr("已打开 1 张图片").to_owned()
                        } else {
                            tfmt("已打开 {opened} 张图片", &[("opened", &opened)])
                        }
                    } else {
                        tfmt(
                            "已打开 {opened} 张图片，跳过 {failed} 个无法读取的文件",
                            &[("opened", &opened), ("failed", &failed)],
                        )
                    };
                    trace(&format!(
                        "local_batch_open_ready opened={opened} failed={failed} requested={total}"
                    ));
                    this.show_notice(summary, NoticeTone::Info, cx);
                    if restoring_session {
                        this.finish_async_restore(cx);
                    } else if record_recent {
                        this.persist_session();
                    }
                } else {
                    this.clear_notice_if(loading_notice, "batch_failed", cx);
                    let detail = last_error.unwrap_or_else(|| tr("没有可读取的图片").to_owned());
                    this.show_notice(
                        tfmt("无法打开图片：{detail}", &[("detail", &detail)]),
                        NoticeTone::Error,
                        cx,
                    );
                    if restoring_session {
                        this.finish_async_restore(cx);
                    } else if this.favorites_only {
                        // None of the saved favorites could actually be decoded;
                        // restore the full collection instead of an empty filter.
                        this.favorites_only = false;
                        this.disable_favorites_filter_preference("favorite_decode_failed");
                    }
                }
            });
        })
        .detach();
    }

    /// Rebuilds the collection from metadata-only seeds. The selected item is
    /// kept in place, every other slot starts with the same compact neutral
    /// placeholder, and only the six built-in slots may already own full
    /// frames when this is an append-style restore.
    fn install_restored_seed_collection(
        &mut self,
        seeds: Vec<RestoredPhotoSeed>,
        replace_collection: bool,
        preferred_selection: Option<&Path>,
        cx: &mut Context<Self>,
    ) -> Vec<(usize, PathBuf)> {
        if seeds.is_empty() {
            return Vec::new();
        }
        if replace_collection {
            self.cancel_hdr_original_preview("session_restore");
            self.stop_motion_playback("session_restore", cx);
            self.reset_tray_windows();
            self.wall_rebuild_epoch = self.wall_rebuild_epoch.wrapping_add(1);
            self.recent_photo_cache.clear();
            let count = seeds.len();
            self.photos = Vec::with_capacity(count);
            self.paths = Vec::with_capacity(count);
            self.thumbs = Vec::with_capacity(count);
            self.thumb_sources = Vec::with_capacity(count);
            self.full_frames = Vec::with_capacity(count);
            self.exif_facts = Vec::with_capacity(count);
            self.motion_facts = Vec::with_capacity(count);
            self.histograms = Vec::with_capacity(count);
            self.environments = Vec::with_capacity(count);
            self.wall_recipes = Vec::with_capacity(count);
            self.favorites = Vec::with_capacity(count);
            self.loading = Vec::with_capacity(count);
            self.thumb_hydration_pending.clear();
            self.album_browse_active = true;
            self.wallpaper_open = false;
            self.wallpaper_detail_open = false;
            self.wallpaper_hovered = None;
            self.exhibition_frame = None;
            self.album_open = false;
            self.release_album_assets("leave_album");
            self.album_salon = None;
            self.salon_page = 0;
            self.clear_zoom_for_new_photo();
            self.photo_transition = None;
        }
        // Invalidate decodes started before the metadata list existed, and
        // give the hydration task a generation that later collection changes
        // can supersede.
        self.photo_collection_epoch = self.photo_collection_epoch.wrapping_add(1);
        let placeholder = self.thumbnail_placeholder.clone();
        let mut targets = Vec::with_capacity(seeds.len());
        for seed in seeds {
            let index = self.paths.len();
            self.favorites
                .push(self.favorites_store.contains(&seed.path));
            self.thumb_sources.push(placeholder.clone());
            self.thumbs.push(placeholder.clone());
            self.photos.push(seed.spec);
            targets.push((index, seed.path.clone()));
            self.paths.push(seed.path);
            self.full_frames.push(None);
            self.exif_facts.push(None);
            self.motion_facts.push(None);
            self.histograms.push(None);
            self.environments.push(None);
            self.wall_recipes.push(None);
            self.loading.push(false);
        }
        let selected = preferred_selection
            .and_then(|preferred| {
                self.paths
                    .iter()
                    .position(|existing| existing == preferred)
                    .or_else(|| {
                        let key = session::path_key(preferred);
                        self.paths
                            .iter()
                            .position(|existing| session::path_key(existing) == key)
                    })
            })
            .unwrap_or_else(|| {
                if replace_collection {
                    0
                } else {
                    targets.first().map_or(self.index, |(index, _)| *index)
                }
            });
        self.index = selected;
        trace(&format!(
            "session_restore_collection_installed replaced={} added={} collection={} selected={} full_frames={}",
            replace_collection,
            targets.len(),
            self.paths.len(),
            selected,
            self.full_frames.iter().flatten().count()
        ));
        targets
    }

    /// Hydrates only the metadata-seed tiles currently visible in a tray (plus
    /// anything explicitly selected). Large directories therefore keep a single
    /// shared placeholder for off-screen entries instead of allocating two
    /// textures for every image before the user ever reaches that page.
    pub(super) fn ensure_visible_thumbnails(&mut self, indices: &[usize], cx: &mut Context<Self>) {
        if indices.is_empty() {
            return;
        }
        let epoch = self.photo_collection_epoch;
        let crop = self.settings.committed.tray_subject_aware_crop;
        let (thumb_w, thumb_h) = scaled_target(208, 136, self.fit_scale);
        let mut jobs = Vec::new();
        for &index in indices {
            if index >= self.paths.len() || index >= self.thumb_sources.len() {
                continue;
            }
            if !Arc::ptr_eq(&self.thumb_sources[index], &self.thumbnail_placeholder) {
                continue;
            }
            if !self.thumb_hydration_pending.insert((epoch, index)) {
                continue;
            }
            jobs.push((index, self.paths[index].clone()));
        }
        if jobs.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let results: Vec<(usize, PathBuf, Result<RestoredThumbnailData, String>)> = cx
                .background_executor()
                .spawn(async move {
                    let run = |(index, path): (usize, std::path::PathBuf)| {
                        let result = decode_restored_thumbnail(&path, thumb_w, thumb_h, crop);
                        (index, path, result)
                    };
                    // Sequential on the background worker: the visible set is
                    // small and this keeps a directory scan from creating a
                    // parallel decode memory spike in the 150–200MB range.
                    jobs.into_iter().map(run).collect()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let mut changed = false;
                for (index, path, result) in results {
                    this.thumb_hydration_pending.remove(&(epoch, index));
                    if this.photo_collection_epoch != epoch || this.paths.get(index) != Some(&path)
                    {
                        continue;
                    }
                    match result {
                        Ok(data) => {
                            let current_crop = this.settings.committed.tray_subject_aware_crop;
                            let display = if current_crop == crop {
                                data.display
                            } else {
                                thumbnail_display_image_with_crop(&data.source, current_crop)
                            };
                            this.thumb_sources[index] = data.source;
                            this.thumbs[index] = display;
                            changed = true;
                        }
                        Err(error) => {
                            this.thumb_sources[index] = this.thumbnail_failed.clone();
                            trace(&format!(
                                "visible_thumbnail_error file={} {error}",
                                path.display()
                            ));
                        }
                    }
                }
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Lazily hydrates tray-only copies of restored local photographs. A
    /// bounded Rayon pool emits completed tiles as they finish; the foreground
    /// task drains them in one repaint batch, so the list becomes usable from
    /// metadata alone and never waits for all 100+ decoders before showing
    /// the selected main image.
    fn start_restored_thumbnail_hydration(
        &mut self,
        mut targets: Vec<(usize, PathBuf)>,
        request: u64,
        collection_epoch: u64,
        worker_cap: usize,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            return;
        }
        let current = self.index;
        if let Some(position) = targets.iter().position(|(index, _)| *index == current) {
            let selected = targets.remove(position);
            targets.insert(0, selected);
        }
        let total = targets.len();
        for (index, _) in &targets {
            self.thumb_hydration_pending
                .insert((collection_epoch, *index));
        }
        let parallelism = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(4);
        let workers = restore_worker_count(total, parallelism, worker_cap.max(1));
        let subject_aware_crop = self.settings.committed.tray_subject_aware_crop;
        let (thumb_w, thumb_h) = scaled_target(208, 136, self.fit_scale);
        let started = Instant::now();
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let (sender, receiver) =
            std::sync::mpsc::channel::<(usize, PathBuf, Result<RestoredThumbnailData, String>)>();
        trace(&format!(
            "session_restore_thumbnail_begin total={total} workers={workers} target={thumb_w}x{thumb_h} subject_aware_crop={subject_aware_crop}"
        ));
        cx.background_executor()
            .spawn(async move {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if workers > 1 {
                        match rayon::ThreadPoolBuilder::new()
                            .num_threads(workers)
                            .thread_name(|index| format!("still-restore-thumb-{index}"))
                            .build()
                        {
                            Ok(pool) => pool.install(|| {
                                targets.into_par_iter().for_each_with(sender, |sender, job| {
                                    if worker_cancel
                                        .load(std::sync::atomic::Ordering::Relaxed)
                                    {
                                        return;
                                    }
                                    let (index, path) = job;
                                    let result = decode_restored_thumbnail(
                                        &path,
                                        thumb_w,
                                        thumb_h,
                                        subject_aware_crop,
                                    );
                                    let _ = sender.send((index, path, result));
                                });
                            }),
                            Err(error) => {
                                trace(&format!(
                                    "session_restore_worker_pool_fallback stage=thumbnail error={error}"
                                ));
                                for (index, path) in targets {
                                    if worker_cancel
                                        .load(std::sync::atomic::Ordering::Relaxed)
                                    {
                                        break;
                                    }
                                    let result = decode_restored_thumbnail(
                                        &path,
                                        thumb_w,
                                        thumb_h,
                                        subject_aware_crop,
                                    );
                                    let _ = sender.send((index, path, result));
                                }
                            }
                        }
                    } else {
                        for (index, path) in targets {
                            if worker_cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                break;
                            }
                            let result = decode_restored_thumbnail(
                                &path,
                                thumb_w,
                                thumb_h,
                                subject_aware_crop,
                            );
                            let _ = sender.send((index, path, result));
                        }
                    }
                }));
                if outcome.is_err() {
                    trace("session_restore_thumbnail_worker_panic");
                }
            })
            .detach();
        cx.spawn(async move |this, cx| {
            let mut ready = 0usize;
            let mut failed = 0usize;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(18))
                    .await;
                let mut batch = Vec::new();
                let mut disconnected = false;
                loop {
                    match receiver.try_recv() {
                        Ok(item) => batch.push(item),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if !batch.is_empty() {
                    let still_current = this
                        .update(cx, |this, cx| {
                            if this.open_request_seq != request
                                || this.photo_collection_epoch != collection_epoch
                            {
                                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                                return false;
                            }
                            let current_crop =
                                this.settings.committed.tray_subject_aware_crop;
                            let mut changed = false;
                            for (index, path, result) in batch {
                                if !restored_thumbnail_result_is_current(
                                    request,
                                    this.open_request_seq,
                                    collection_epoch,
                                    this.photo_collection_epoch,
                                    &this.paths,
                                    index,
                                    &path,
                                ) {
                                    continue;
                                }
                                this.thumb_hydration_pending.remove(&(collection_epoch, index));
                                match result {
                                    Ok(data) => {
                                        let display = if current_crop == subject_aware_crop {
                                            data.display
                                        } else {
                                            thumbnail_display_image_with_crop(
                                                &data.source,
                                                current_crop,
                                            )
                                        };
                                        this.thumb_sources[index] = data.source;
                                        this.thumbs[index] = display;
                                        ready += 1;
                                        changed = true;
                                    }
                                    Err(error) => {
                                        failed += 1;
                                        this.thumb_sources[index] =
                                            this.thumbnail_failed.clone();
                                        trace(&format!(
                                            "session_restore_thumbnail_error file={} {error}",
                                            path.display()
                                        ));
                                    }
                                }
                            }
                            trace(&format!(
                                "session_restore_thumbnail_progress ready={ready} failed={failed} total={total} elapsed_ms={:.3}",
                                started.elapsed().as_secs_f64() * 1000.0
                            ));
                            if changed {
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !still_current {
                        trace(&format!(
                            "session_restore_thumbnail_cancelled ready={ready} failed={failed} total={total} elapsed_ms={:.3}",
                            started.elapsed().as_secs_f64() * 1000.0
                        ));
                        break;
                    }
                }
                if disconnected {
                    trace(&format!(
                        "session_restore_thumbnail_ready ready={ready} failed={failed} total={total} elapsed_ms={:.3}",
                        started.elapsed().as_secs_f64() * 1000.0
                    ));
                    break;
                }
            }
        })
        .detach();
    }

    fn reset_tray_windows(&mut self) {
        self.exhibition_tray_first = None;
        self.minimal_tray_first = None;
        self.tray_scroll_input = album::AlbumScrollInput::default();
    }

    fn replace_with_local_collection(
        &mut self,
        locals: Vec<LocalPhotoData>,
        preferred_selection: Option<&Path>,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if locals.is_empty() {
            return None;
        }
        self.cancel_hdr_original_preview("collection_restore");
        self.stop_motion_playback("collection_restore", cx);
        self.photo_collection_epoch = self.photo_collection_epoch.wrapping_add(1);
        self.reset_tray_windows();
        self.wall_rebuild_epoch = self.wall_rebuild_epoch.wrapping_add(1);
        self.recent_photo_cache.clear();
        let count = locals.len();
        self.photos = Vec::with_capacity(count);
        self.paths = Vec::with_capacity(count);
        self.thumbs = Vec::with_capacity(count);
        self.thumb_sources = Vec::with_capacity(count);
        self.full_frames = Vec::with_capacity(count);
        self.exif_facts = Vec::with_capacity(count);
        self.motion_facts = Vec::with_capacity(count);
        self.histograms = Vec::with_capacity(count);
        self.environments = Vec::with_capacity(count);
        self.wall_recipes = Vec::with_capacity(count);
        self.loading = vec![false; count];
        self.favorites = Vec::with_capacity(count);
        let subject_aware_crop = self.settings.committed.tray_subject_aware_crop;
        for local in locals {
            self.favorites
                .push(self.favorites_store.contains(&local.path));
            self.thumb_sources.push(local.image.clone());
            self.thumbs.push(thumbnail_display_image_with_crop(
                &local.image,
                subject_aware_crop,
            ));
            self.photos.push(local.spec);
            self.paths.push(local.path);
            self.full_frames.push(Some(local.image));
            self.exif_facts.push(local.exif);
            self.motion_facts.push(local.motion);
            self.histograms.push(Some(local.histogram));
            self.environments.push(Some(local.environment));
            self.wall_recipes.push(Some(local.recipe));
        }
        self.wallpaper_open = false;
        self.wallpaper_detail_open = false;
        self.wallpaper_hovered = None;
        self.album_browse_active = true;
        self.exhibition_frame = None;
        self.album_open = false;
        self.release_album_assets("leave_album");
        self.album_salon = None;
        self.salon_page = 0;
        self.clear_zoom_for_new_photo();
        self.photo_transition = None;
        let selected = preferred_selection
            .and_then(|preferred| {
                let key = session::path_key(preferred);
                self.paths
                    .iter()
                    .position(|existing| session::path_key(existing) == key)
            })
            .unwrap_or(0);
        self.index = selected;
        Some(selected)
    }

    fn add_local_inner(
        &mut self,
        local: LocalPhotoData,
        select_new: bool,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let LocalPhotoData {
            path,
            spec,
            image,
            recipe,
            environment,
            wall_brightness,
            exif,
            motion,
            histogram,
        } = local;
        if let Some(index) = self.paths.iter().position(|existing| existing == &path) {
            if select_new {
                self.select(index, cx);
            }
            return Some(index);
        }
        let spec_file = spec.file.clone();
        self.photos.push(spec);
        self.paths.push(path);
        let subject_aware_crop = self.settings.committed.tray_subject_aware_crop;
        self.thumbs.push(thumbnail_display_image_with_crop(
            &image,
            subject_aware_crop,
        ));
        self.thumb_sources.push(image.clone());
        self.full_frames.push(Some(image));
        self.exif_facts.push(exif);
        if let Some(facts) = motion.as_ref() {
            let paired = facts
                .paired_video
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "-".to_owned());
            trace(&format!(
                "motion_photo_detected file={} kind={:?} version={} duration_ms={} offset={:?} length={:?} paired={}",
                spec_file,
                facts.kind,
                facts.version_code.unwrap_or("pair"),
                facts.video_duration_ms.unwrap_or(0),
                facts.video_offset,
                facts.video_length,
                paired
            ));
        }
        self.motion_facts.push(motion);
        self.histograms.push(Some(histogram));
        // If the user changed brightness while this photo was decoding, the
        // returned environment was built for the old exposure. Rebuild once
        // with the committed value; the common path uses the background result.
        let environment =
            if (wall_brightness - self.settings.committed.wall_brightness).abs() <= f32::EPSILON {
                environment
            } else {
                render_wall_environment(&recipe, self.settings.committed.wall_brightness)
            };
        self.environments.push(Some(environment));
        self.wall_recipes.push(Some(recipe));
        self.loading.push(false);
        self.favorites.push(
            self.favorites_store
                .contains(self.paths.last().expect("path pushed")),
        );
        let index = self.photos.len() - 1;
        trace(&format!(
            "local_photo_added index={index} file={}",
            spec_file
        ));
        if select_new {
            self.select(index, cx);
        }
        Some(index)
    }

    fn switch_viewer_appearance(
        &mut self,
        target: settings::AppearanceMode,
        source: &str,
        cx: &mut Context<Self>,
    ) {
        let leaving_album = self.album_open;
        let leaving_salon = self.album_salon.is_some();
        let leaving_wallpaper = self.wallpaper_open;
        let changing = self.settings.committed.appearance != target;
        if !leaving_album && !leaving_salon && !leaving_wallpaper && !changing {
            return;
        }
        self.wallpaper_open = false;
        self.wallpaper_detail_open = false;
        self.wallpaper_hovered = None;
        self.album_open = false;
        self.release_album_assets("leave_album");
        self.album_salon = None;
        self.salon_page = 0;
        self.reset_album_paging();
        self.photo_transition = None;
        self.clear_thumbnail_hover();
        self.cancel_hdr_original_preview(source);
        self.stop_motion_playback(source, cx);
        self.clear_zoom_for_new_photo();
        self.raw_details_open = false;
        self.motion_details_open = false;
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        if changing {
            self.settings.committed.appearance = target;
            self.settings.draft.appearance = target;
            if let Err(error) = self.settings.save() {
                trace(&format!("settings_save_failed {error}"));
            }
            trace(&format!("nav_appearance_applied mode={}", target.key()));
        }
        self.reset_minimal_top_controls(cx);
        self.ensure_ambient_ticker(cx);
        trace(&format!(
            "nav_view_committed mode={} source={source}",
            target.key()
        ));
        self.persist_session();
        cx.notify();
    }

    pub(super) fn nav_exhibition_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_viewer_appearance(settings::AppearanceMode::Exhibition, "nav_exhibition", cx);
    }

    pub(super) fn nav_minimal_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_viewer_appearance(settings::AppearanceMode::Minimal, "nav_minimal", cx);
    }

    pub(super) fn nav_album_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.album_open {
            return;
        }
        self.wallpaper_open = false;
        self.wallpaper_detail_open = false;
        self.wallpaper_hovered = None;
        self.album_open = true;
        self.photo_transition = None;
        self.clear_thumbnail_hover();
        self.cancel_hdr_original_preview("album_entry");
        self.stop_motion_playback("album", cx);
        self.clear_zoom_for_new_photo();
        self.raw_details_open = false;
        self.motion_details_open = false;
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        self.request_album_wall_assets(cx);
        if let Some(selection) = self.album_salon {
            trace(&format!("album_salon_restored kind={selection:?}"));
        }
        trace("nav_album_opened");
        self.persist_session();
        cx.notify();
    }

    pub(super) fn minimize_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        window.minimize_window();
        trace("window_minimize_requested");
    }

    pub(super) fn maximize_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_maximize(window, cx);
    }

    pub(super) fn toggle_maximize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "windows")]
        if window.is_maximized() {
            let restored = restore_windows_window(window);
            trace(&format!("window_restore_requested accepted={restored}"));
            cx.notify();
            return;
        }
        window.zoom_window();
        trace("window_maximize_requested");
        cx.notify();
    }

    pub(super) fn close_window_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        trace("window_close_requested");
        window.remove_window();
    }

    pub(super) fn titlebar_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.toggle_maximize(window, cx);
        } else {
            #[cfg(target_os = "windows")]
            let started = begin_windows_window_drag(window);
            #[cfg(not(target_os = "windows"))]
            let started = {
                window.start_window_move();
                true
            };
            trace(&format!("titlebar_drag_started accepted={started}"));
        }
    }

    pub(super) fn clamp_pan(&mut self, photo_width: f32, photo_height: f32) {
        let max_x = (photo_width * (self.zoom - 1.0) * 0.5).max(0.0);
        let max_y = (photo_height * (self.zoom - 1.0) * 0.5).max(0.0);
        self.pan_x = self.pan_x.clamp(-max_x, max_x);
        self.pan_y = self.pan_y.clamp(-max_y, max_y);
        if self.zoom <= 1.0001 {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
    }

    fn clear_zoom_for_new_photo(&mut self) {
        self.zoom_epoch = self.zoom_epoch.wrapping_add(1);
        self.zoom_detail_source = None;
        self.zoom_detail_loading = None;
        self.zoom_detail_failed = None;
        self.zoom_view = None;
        self.zoom_rendering = None;
    }

    fn invalidate_zoom_view(&mut self) {
        self.zoom_epoch = self.zoom_epoch.wrapping_add(1);
        self.zoom_view = None;
        self.zoom_rendering = None;
    }

    /// 渲染器在 `zoom>1` 时询问当前物理像素视口。首次调用异步建立细节
    /// 源；此后缩放／拖动只重采样可见裁切，且始终只有一个后台任务，完成
    /// 后自动触发下一帧；拖动期间保留旧的低分辨率即时画面，避免冻结。
    pub(super) fn ensure_zoom_view(
        &mut self,
        stage_width: f32,
        stage_height: f32,
        dpi_scale: f32,
        corner_radius: f32,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        // 默认适配尺寸也必须从完整原图直接重采样到舞台物理像素。旧的
        // 882×588 适配帧只作为细节源就绪前的即时预览；否则默认画面会比
        // 轻微放大后的视口柔软，产生“放大一下才突然清晰”的观感。
        if self.index >= self.photos.len() {
            return None;
        }
        // Below unity the fitted texture is already at least as large as the
        // requested physical raster (small icons at true 100%). The regular
        // image layer places it at its exact native pixel size.
        if self.zoom < 1.0 {
            return None;
        }
        let index = self.index;
        let key = zoom::ZoomRenderKey::new(
            index,
            stage_width,
            stage_height,
            self.zoom,
            self.pan_x,
            self.pan_y,
            dpi_scale,
        )
        .with_orientation(self.view_orientation);
        if let Some(view) = self.zoom_view.as_ref()
            && view.key == key
        {
            return Some(view.image.clone());
        }

        if let Some((source_index, _)) = self.zoom_detail_source.as_ref() {
            if *source_index != index {
                self.clear_zoom_for_new_photo();
            }
        } else if self.zoom_detail_failed != Some(index)
            && self
                .zoom_detail_loading
                .is_none_or(|(loading_index, epoch)| {
                    loading_index != index || epoch != self.zoom_epoch
                })
        {
            let epoch = self.zoom_epoch;
            let path = self.paths[index].clone();
            let spec = self.photos[index].clone();
            self.zoom_detail_loading = Some((index, epoch));
            trace(&format!("zoom_detail_decode_begin index={index}"));
            let started = Instant::now();
            let default_view = key.zoom() <= 1.0;
            let proxy_width = key.output_width().saturating_mul(2).clamp(1, 8192);
            let proxy_height = key.output_height().saturating_mul(2).clamp(1, 8192);
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        if default_view {
                            zoom::decode_default_raster(&path, proxy_width, proxy_height)
                        } else {
                            zoom::decode_detail_raster(&path, &spec)
                        }
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.zoom_epoch != epoch || this.index != index {
                        return;
                    }
                    this.zoom_detail_loading = None;
                    match result {
                        Ok(source) => {
                            trace(&format!(
                                "zoom_detail_decode_ready index={index} width={} height={} elapsed_ms={:.3}",
                                source.width,
                                source.height,
                                started.elapsed().as_secs_f64() * 1000.0
                            ));
                            this.zoom_detail_source = Some((index, source));
                        }
                        Err(error) => {
                            trace(&format!("zoom_detail_decode_error index={index} {error}"));
                            this.zoom_detail_failed = Some(index);
                            if error == tr(zoom::DETAIL_SOURCE_MISSING) {
                                this.show_notice(error, NoticeTone::Info, cx);
                            } else {
                                this.show_notice(
                                    tfmt("无法加载完整原图：{error}", &[("error", &error)]),
                                    NoticeTone::Error,
                                    cx,
                                );
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            // Keep the previous viewport visible while the full source is
            // decoded again after a default-view release; only a first decode
            // with no existing viewport falls back to the instant preview.
            return self.zoom_view.as_ref().map(|view| view.image.clone());
        }

        let Some((source_index, source)) = self.zoom_detail_source.as_ref() else {
            // 细节源尚未就绪。首帧 1× 视口建立后会释放代理源，所以第一次放大
            // 必然还要重新解码完整原像素。整个解码期间都必须保持已有视口；
            // 否则会退回低清适配图按目标倍率拉大绘制，视口就绪后又缩回旧倍率，
            // 形成“先放大再缩小”的闪动。只有解码失败才允许低清即时缩放兜底。
            if self.zoom_detail_failed == Some(index) {
                return None;
            }
            return self.zoom_view.as_ref().map(|view| view.image.clone());
        };
        if *source_index != index {
            return None;
        }
        if self.zoom_rendering.is_some() {
            // 新倍率的完整视口尚未完成时继续显示上一张细节视口，不能退回
            // 低清适配图再用不同的放大几何绘制；全屏下那会让照片左右的
            // 区域在数十毫秒内先扩张再缩回，形成边缘闪烁。
            return self.zoom_view.as_ref().map(|view| view.image.clone());
        }
        let source = Arc::clone(source);
        let epoch = self.zoom_epoch;
        let radius_px = corner_radius * dpi_scale.max(0.5);
        self.zoom_rendering = Some(key);
        let started = Instant::now();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { zoom::render_viewport(source.as_ref(), key) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.zoom_epoch != epoch || this.index != index {
                    return;
                }
                this.zoom_rendering = None;
                match result {
                    Ok(pixels) => {
                        let image = zoom::viewport_render_image(
                            pixels,
                            key.output_width(),
                            key.output_height(),
                        );
                        let image = if radius_px > 0.0 {
                            rounded_display_image(&image, radius_px)
                        } else {
                            image
                        };
                        this.zoom_view = Some(zoom::ZoomView { key, image });
                        // At the default fit view the rendered viewport is
                        // already the crisp physical-pixel texture. Retaining
                        // the full RGBA detail source would pin ~15MB of memory
                        // for the whole session; drop it and re-decode lazily
                        // when the user actually zooms or pans.
                        if key.zoom() <= 1.0 {
                            this.zoom_detail_source = None;
                            trace(&format!(
                                "zoom_detail_source_released index={index} zoom={:.3}",
                                key.zoom()
                            ));
                        }
                        trace(&format!(
                            "zoom_view_ready index={index} zoom={:.3} pan=({:.1},{:.1}) output={}x{} elapsed_ms={:.3}",
                            key.zoom(),
                            key.pan_x(),
                            key.pan_y(),
                            key.output_width(),
                            key.output_height(),
                            started.elapsed().as_secs_f64() * 1000.0
                        ));
                    }
                    Err(error) => {
                        trace(&format!("zoom_view_error index={index} {error}"));
                        this.show_notice(
                            tfmt("无法生成放大视图：{error}", &[("error", &error)]),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        // 首次切换期间保持已有视口；仅首次细节解码尚无旧视口时使用即时回退。
        self.zoom_view.as_ref().map(|view| view.image.clone())
    }

    /// Current fit frame for exhibition mode, with the photo stage's rounded
    /// corner alpha mask baked in (cached per source image and stage width).
    pub(super) fn exhibition_main_image(&mut self, photo_w: f32) -> Arc<RenderImage> {
        let index = self.index;
        let base = self.full_frames[index]
            .as_ref()
            .unwrap_or(&self.thumbs[index])
            .clone();
        let ptr = Arc::as_ptr(&base) as *const () as usize;
        let width_bits = photo_w.max(1.0).to_bits();
        if let Some((cached_index, cached_ptr, cached_width, image)) = &self.exhibition_frame
            && *cached_index == index
            && *cached_ptr == ptr
            && *cached_width == width_bits
        {
            return image.clone();
        }
        let tex_w = base.size(0).width.0.max(1) as f32;
        let radius_px = super::exhibition::PHOTO_CORNER_RADIUS * (tex_w / photo_w.max(1.0));
        let rounded = rounded_display_image(&base, radius_px);
        self.exhibition_frame = Some((index, ptr, width_bits, rounded.clone()));
        rounded
    }

    pub(super) fn zoom_in(&mut self, _: &ZoomIn, _window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        self.stop_motion_playback("zoom", cx);
        self.zoom_100_active = false;
        self.zoom_before_100 = None;
        self.zoom = (self.zoom * 1.12).clamp(zoom::MIN_ZOOM, zoom::MAX_ZOOM);
        trace(&format!("zoom value={:.3}", self.zoom));
        self.show_zoom_notice(cx);
    }

    pub(super) fn zoom_out(&mut self, _: &ZoomOut, _window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        self.stop_motion_playback("zoom", cx);
        self.zoom_100_active = false;
        self.zoom_before_100 = None;
        self.zoom = (self.zoom / 1.12).clamp(zoom::MIN_ZOOM, zoom::MAX_ZOOM);
        trace(&format!("zoom value={:.3}", self.zoom));
        self.show_zoom_notice(cx);
    }

    pub(super) fn reset_zoom(
        &mut self,
        _: &ResetZoom,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open {
            return;
        }
        self.stop_motion_playback("zoom_reset", cx);
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        self.zoom_100_active = false;
        self.zoom_before_100 = None;
        self.invalidate_zoom_view();
        trace("zoom reset");
        self.show_zoom_notice(cx);
    }

    pub(super) fn toggle_actual_size_action(
        &mut self,
        _: &ToggleActualSize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open || self.album_open || self.wallpaper_open {
            return;
        }
        self.stop_slideshow("actual_size", cx);
        self.stop_motion_playback("actual_size", cx);
        if self.zoom_100_active {
            if let Some((zoom, pan_x, pan_y)) = self.zoom_before_100.take() {
                self.zoom = zoom;
                self.pan_x = pan_x;
                self.pan_y = pan_y;
            } else {
                self.zoom = 1.0;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
            }
            self.zoom_100_active = false;
            self.drag = None;
            self.invalidate_zoom_view();
            trace("zoom_100_toggled_off restored_previous_view=true");
            self.show_zoom_notice(cx);
            return;
        }
        let Some(stage) = self.stage_metrics else {
            self.show_notice(tr("当前视口尚未准备好"), NoticeTone::Info, cx);
            return;
        };
        let spec = self.photos[self.index].clone();
        let (pixel_width, _) = self
            .view_orientation
            .oriented_dimensions(spec.width, spec.height);
        let fitted_physical_width = stage.logical_width * stage.dpi_scale;
        let Some(target) =
            native_zoom_for_physical(pixel_width, stage.logical_width, stage.dpi_scale)
        else {
            return;
        };
        self.zoom_before_100 = Some((self.zoom, self.pan_x, self.pan_y));
        self.zoom = target;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        self.zoom_100_active = true;
        self.invalidate_zoom_view();
        trace(&format!(
            "zoom_100 value={target:.5} image_px_width={pixel_width} physical_fit_width={fitted_physical_width:.2} dpi_scale={:.3}",
            stage.dpi_scale
        ));
        self.show_notice(
            tr("100% · 一个图像像素对应一个物理显示像素"),
            NoticeTone::Zoom,
            cx,
        );
    }

    fn orientation_changed(&mut self, source: &'static str, cx: &mut Context<Self>) {
        if self.settings_open || self.album_open || self.wallpaper_open {
            return;
        }
        self.stop_slideshow(source, cx);
        self.zoom_100_active = false;
        self.zoom_before_100 = None;
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        self.invalidate_zoom_view();
        let summary = self.view_orientation.summary();
        trace(&format!(
            "view_orientation source={source} quarter={} flip_h={} flip_v={}",
            self.view_orientation.quarter,
            self.view_orientation.flip_horizontal,
            self.view_orientation.flip_vertical
        ));
        self.show_notice(
            tfmt("仅本次查看 · {summary}", &[("summary", &summary)]),
            NoticeTone::Info,
            cx,
        );
    }

    pub(super) fn rotate_clockwise_action(
        &mut self,
        _: &RotateClockwise,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_orientation.rotate_clockwise();
        self.orientation_changed("shortcut", cx);
    }

    pub(super) fn flip_horizontal_action(
        &mut self,
        _: &FlipHorizontal,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_orientation.flip_horizontal();
        self.orientation_changed("shortcut", cx);
    }

    pub(super) fn flip_vertical_action(
        &mut self,
        _: &FlipVertical,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_orientation.flip_vertical();
        self.orientation_changed("shortcut", cx);
    }

    pub(super) fn reset_orientation_action(
        &mut self,
        _: &ResetOrientation,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_orientation = ViewOrientation::default();
        self.orientation_changed("reset", cx);
    }

    fn toggle_favorite_core(&mut self, cx: &mut Context<Self>) {
        if self.settings_open
            || self.album_open
            || self.wallpaper_open
            || self.index >= self.favorites.len()
        {
            return;
        }
        let index = self.index;
        let path = self.paths[index].clone();
        let next = !self.favorites[index];
        self.favorites[index] = next;
        self.favorites_store.set(&path, next);
        let save_error = session::save_favorites(&self.favorites_store).err();
        trace(&format!(
            "favorite index={index} value={next} available={} missing={}",
            self.favorites_store.available_count(),
            self.favorites_store.missing_count()
        ));
        if let Some(error) = save_error {
            self.show_notice(
                tfmt(
                    "收藏已在本次生效，但保存失败：{error}",
                    &[("error", &error)],
                ),
                NoticeTone::Error,
                cx,
            );
        }
        if self.favorites_only && !next {
            if let Some(next_index) = self.adjacent_view_index(true)
                && next_index != index
            {
                self.select(next_index, cx);
            } else {
                self.favorites_only = false;
                self.settings.committed.favorites_only = false;
                self.settings.draft.favorites_only = false;
                if let Err(error) = self.settings.save() {
                    trace(&format!("settings_save_failed {error}"));
                }
                self.show_notice(tr("收藏列表已空，已回到全部照片"), NoticeTone::Info, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_favorite(
        &mut self,
        _: &ToggleFavorite,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_favorite_core(cx);
    }

    pub(super) fn toggle_favorite_click(
        &mut self,
        _: &gpui::ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_favorite_core(cx);
    }

    fn disable_favorites_filter_preference(&mut self, reason: &'static str) {
        self.favorites_only = false;
        self.settings.committed.favorites_only = false;
        self.settings.draft.favorites_only = false;
        if let Err(error) = self.settings.save() {
            trace(&format!("settings_save_failed {error}"));
        }
        trace(&format!("favorites_only disabled reason={reason}"));
    }

    /// Enables or disables the persistent favorites-only collection. When a
    /// saved favorite is not part of the active collection it is opened through
    /// the same ordered background pipeline as normal files.
    pub(super) fn set_favorites_only(
        &mut self,
        enabled: bool,
        source: &'static str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !enabled {
            if self.favorites_only {
                self.reset_tray_windows();
            }
            self.favorites_only = false;
            trace(&format!("favorites_only disabled source={source}"));
            cx.notify();
            return true;
        }
        if self.favorites_store.available_count() == 0 {
            if self.favorites_only {
                self.reset_tray_windows();
            }
            self.favorites_only = false;
            let missing = self.favorites_store.missing_count();
            self.show_notice(
                if missing > 0 {
                    tfmt(
                        "收藏中有 {missing} 个文件已失效，没有可查看的照片",
                        &[("missing", &missing)],
                    )
                } else {
                    tr("还没有收藏；按 F 或点击心形收藏当前照片").to_owned()
                },
                NoticeTone::Info,
                cx,
            );
            cx.notify();
            return false;
        }
        if !self.favorites_only {
            self.reset_tray_windows();
        }
        self.favorites_only = true;
        if !self.favorites.get(self.index).copied().unwrap_or(false) {
            if let Some(index) = self.favorites.iter().position(|favorite| *favorite) {
                self.select(index, cx);
            } else {
                let keys: std::collections::HashSet<String> = self
                    .paths
                    .iter()
                    .map(|path| session::path_key(path))
                    .collect();
                let missing_here: Vec<PathBuf> = self
                    .favorites_store
                    .entries()
                    .iter()
                    .filter(|path| path.is_file() && !keys.contains(&session::path_key(path)))
                    .cloned()
                    .collect();
                if missing_here.is_empty() {
                    self.reset_tray_windows();
                    self.favorites_only = false;
                    return false;
                }
                self.open_paths_impl(
                    missing_here,
                    None,
                    OpenBatchOptions {
                        replace_collection: false,
                        record_recent: false,
                        restoring_session: false,
                    },
                    cx,
                );
            }
        }
        trace(&format!(
            "favorites_only enabled source={source} available={} missing={}",
            self.favorites_store.available_count(),
            self.favorites_store.missing_count()
        ));
        cx.notify();
        true
    }

    pub(super) fn toggle_favorites_only_action(
        &mut self,
        _: &ToggleFavoritesOnly,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open || self.album_open || self.wallpaper_open {
            return;
        }
        let requested = !self.favorites_only;
        let effective = self.set_favorites_only(requested, "shortcut", cx);
        if requested && effective {
            self.settings.committed.favorites_only = true;
            self.settings.draft.favorites_only = true;
            self.show_notice(
                tfmt(
                    "只看收藏 · {} 张可用",
                    &[("", &(self.favorites_store.available_count()))],
                ),
                NoticeTone::Info,
                cx,
            );
        } else if !requested {
            self.settings.committed.favorites_only = false;
            self.settings.draft.favorites_only = false;
        }
        if let Err(error) = self.settings.save() {
            trace(&format!("settings_save_failed {error}"));
        }
        cx.notify();
    }

    pub(super) fn stop_slideshow(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        if self.slideshow.active {
            self.slideshow.stop();
            trace(&format!("slideshow_stopped reason={reason}"));
        }
        let _ = cx;
    }

    pub(super) fn start_slideshow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open || self.album_open || self.wallpaper_open || self.photos.is_empty() {
            return;
        }
        if self.image_only.is_none() {
            self.enter_image_only(window, cx);
        }
        let interval =
            slideshow::normalize_interval(self.settings.committed.slideshow_interval_secs);
        let looped = self.settings.committed.slideshow_loop;
        let generation = self.slideshow.start(looped);
        trace(&format!(
            "slideshow_started generation={generation} interval_s={interval} looped={looped} count={} index={}",
            self.photos.len(),
            self.index
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(u64::from(interval)))
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !this.slideshow.is_current(generation) {
                            return false;
                        }
                        if this.settings_open
                            || this.album_open
                            || this.wallpaper_open
                            || this.image_only.is_none()
                            || this.drag.is_some()
                            || this.export.open
                        {
                            this.stop_slideshow("blocked_surface", cx);
                            return false;
                        }
                        #[cfg(target_os = "windows")]
                        if this
                            .window_hwnd
                            .is_some_and(super::platform::is_window_minimized)
                        {
                            this.stop_slideshow("minimized", cx);
                            return false;
                        }
                        if !this.window_active {
                            return true;
                        }
                        match slideshow::next_slide(this.index, this.photos.len(), looped) {
                            SlideStep::Advance(next) => {
                                this.slideshow_advancing = true;
                                this.select(next, cx);
                                this.slideshow_advancing = false;
                                trace(&format!(
                                    "slideshow_advanced generation={generation} index={} ",
                                    this.index
                                ));
                                this.slideshow.is_current(generation)
                            }
                            SlideStep::Completed => {
                                this.stop_slideshow("last_photo_once", cx);
                                trace(&format!(
                                    "slideshow_completed generation={generation} mode={} final_index={}",
                                    if looped { "loop" } else { "once" },
                                    this.index
                                ));
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn toggle_slideshow_action(
        &mut self,
        _: &ToggleSlideshow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slideshow.active {
            self.exit_image_only(window, cx, "slideshow_toggle");
        } else {
            self.start_slideshow(window, cx);
        }
    }

    pub(super) fn toggle_slideshow_click(
        &mut self,
        _: &gpui::ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_slideshow_action(&ToggleSlideshow, window, cx);
    }

    pub(super) fn on_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_motion_playback("zoom_wheel", cx);
        self.zoom_100_active = false;
        self.zoom_before_100 = None;
        let delta = event.delta.pixel_delta(px(18.0));
        let factor = 1.12f32.powf(delta.y.as_f32() / 120.0);
        self.zoom = (self.zoom * factor).clamp(zoom::MIN_ZOOM, zoom::MAX_ZOOM);
        trace(&format!("zoom wheel value={:.3}", self.zoom));
        self.show_zoom_notice(cx);
    }

    /// Wheel paging owns only the thumbnail viewport. The first tile of the
    /// destination page becomes active, and the published history anchor keeps
    /// that page stationary even when auto-centering is enabled. Stopping the
    /// bubble phase here also prevents the photograph wheel zoom from firing.
    pub(super) fn on_tray_scroll(
        &mut self,
        surface: ThumbnailSurface,
        displayed_start: usize,
        displayed_count: usize,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let Some(direction) =
            self.tray_scroll_input
                .accept(event.delta, event.touch_phase, Instant::now())
        else {
            return;
        };
        let surface_name = match surface {
            ThumbnailSurface::Exhibition => "exhibition",
            ThumbnailSurface::Minimal => "minimal",
        };
        let visible_indices: Vec<usize> = (0..self.photos.len())
            .filter(|index| {
                !self.favorites_only || self.favorites.get(*index).copied().unwrap_or(false)
            })
            .collect();
        let total_count = visible_indices.len();
        let Some((from, to)) =
            tray_page_turn(displayed_start, total_count, displayed_count, direction)
        else {
            self.tray_scroll_input.release_boundary_notch();
            trace(&format!(
                "tray_wheel_boundary surface={surface_name} direction={} first={} total={} visible={}",
                direction.key(),
                displayed_start,
                total_count,
                displayed_count
            ));
            return;
        };
        let Some(position) = visible_indices.get(to).copied() else {
            return;
        };
        match surface {
            ThumbnailSurface::Exhibition => self.exhibition_tray_first = Some(to),
            ThumbnailSurface::Minimal => self.minimal_tray_first = Some(to),
        }
        trace(&format!(
            "tray_wheel_page surface={surface_name} direction={} from={} to={} selected_position={} total={} visible={}",
            direction.key(),
            from,
            to,
            to,
            total_count,
            displayed_count
        ));
        self.select(position, cx);
    }

    /// Direct logarithmic zoom requested by dragging or clicking the Dock
    /// slider. The slider sends absolute positions, so fast pointer moves can
    /// never accumulate rounding drift or outrun the thumb.
    pub(super) fn set_zoom_from_slider(&mut self, fraction: f32, cx: &mut Context<Self>) {
        if self.settings_open {
            return;
        }
        let fraction = fraction.clamp(0.0, 1.0);
        let next = zoom::zoom_slider_value(fraction);
        if (next - self.zoom).abs() < 0.0005 {
            return;
        }
        self.stop_motion_playback("zoom_slider", cx);
        self.zoom_100_active = false;
        self.zoom_before_100 = None;
        self.zoom = next;
        trace(&format!(
            "zoom slider value={:.3} fraction={:.3}",
            self.zoom, fraction
        ));
        self.show_zoom_notice(cx);
    }

    pub(super) fn on_photo_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.enter_image_only(window, cx);
        } else if self.zoom > 1.0001 {
            if self.slideshow.active {
                self.stop_slideshow("drag", cx);
            }
            self.drag = Some(DragState {
                origin_x: event.position.x.as_f32(),
                origin_y: event.position.y.as_f32(),
                pan_x: self.pan_x,
                pan_y: self.pan_y,
            });
            trace(&format!("zoom drag begin zoom={:.3}", self.zoom));
        } else {
            // 不在这里立刻进入原生标题栏循环：第一下按下必须留给系统识别
            // 第二下双击。只有按住后真正移动时才启动拖窗。
            self.photo_drag_started = false;
        }
        cx.notify();
    }

    pub(super) fn on_photo_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.zoom <= 1.0001 && event.dragging() && !self.photo_drag_started {
            self.photo_drag_started = true;
            if self.slideshow.active {
                self.stop_slideshow("drag", cx);
            }
            #[cfg(target_os = "windows")]
            let _ = begin_windows_window_drag(window);
            #[cfg(not(target_os = "windows"))]
            window.start_window_move();
            return;
        }
        let had_drag = self.drag.is_some();
        if had_drag {
            trace(&format!(
                "zoom drag move dragging={} pos=({:.1},{:.1})",
                event.dragging(),
                event.position.x.as_f32(),
                event.position.y.as_f32()
            ));
        }
        let (drag, pan) = drag_update(
            self.drag,
            event.dragging(),
            event.position.x.as_f32(),
            event.position.y.as_f32(),
        );
        self.drag = drag;
        if let Some((pan_x, pan_y)) = pan {
            self.pan_x = pan_x;
            self.pan_y = pan_y;
        }
        if had_drag && self.drag.is_none() {
            trace("zoom drag cleared_without_button");
        }
        if pan.is_some() || (had_drag && self.drag.is_none()) {
            cx.notify();
        }
    }

    /// Establish the minimal-mode disclosure state. With auto-hide enabled,
    /// entering minimal (or returning from settings) starts completely hidden:
    /// no initial dwell countdown and no first flash. Pointer entry into the
    /// upper reveal band is the only action that shows the controls. Disabling
    /// auto-hide keeps them visible continuously.
    pub(super) fn reset_minimal_top_controls(&mut self, _cx: &mut Context<Self>) {
        self.minimal_top_timer_generation = self.minimal_top_timer_generation.wrapping_add(1);
        self.minimal_top_timer_active = false;
        self.minimal_top_hovered = false;
        if self.settings.committed.appearance != settings::AppearanceMode::Minimal {
            self.minimal_top_visible = true;
            return;
        }
        if self.settings.committed.minimal_auto_hide_top {
            self.minimal_top_visible = false;
            trace(&format!(
                "minimal_top_controls_initial_hidden delay_secs={}",
                self.settings.committed.minimal_top_hide_delay_secs
            ));
        } else {
            self.minimal_top_visible = true;
            trace("minimal_top_controls_dwell auto_hide=false");
        }
    }

    pub(super) fn ensure_minimal_top_timer(&mut self, cx: &mut Context<Self>) {
        if self.settings.committed.minimal_auto_hide_top
            && self.minimal_top_visible
            && !self.minimal_top_hovered
            && !self.minimal_top_timer_active
            && !self.settings_open
            && self.settings.committed.appearance == settings::AppearanceMode::Minimal
        {
            self.arm_minimal_top_hide(cx);
        }
    }

    fn arm_minimal_top_hide(&mut self, cx: &mut Context<Self>) {
        self.minimal_top_timer_generation = self.minimal_top_timer_generation.wrapping_add(1);
        let generation = self.minimal_top_timer_generation;
        let delay_secs = self.settings.committed.minimal_top_hide_delay_secs;
        self.minimal_top_timer_active = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(u64::from(delay_secs)))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.minimal_top_timer_generation != generation {
                    return;
                }
                this.minimal_top_timer_active = false;
                if this.settings_open
                    || this.wallpaper_open
                    || this.settings.committed.appearance != settings::AppearanceMode::Minimal
                    || !this.settings.committed.minimal_auto_hide_top
                    || this.minimal_top_hovered
                {
                    return;
                }
                if this.minimal_top_visible {
                    this.minimal_top_visible = false;
                    trace(&format!(
                        "minimal_top_controls_hidden delay_secs={delay_secs}"
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Root mouse movement in minimal mode. The upper band behaves like an
    /// auto-hide toolbar: entering it reveals controls immediately and keeps
    /// them while the pointer stays there; leaving restarts the dwell timer.
    pub(super) fn on_minimal_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        stage_left: f32,
        stage_top: f32,
        photo_w: f32,
        cx: &mut Context<Self>,
    ) {
        if self.settings_open
            || self.settings.committed.appearance != settings::AppearanceMode::Minimal
            || !self.settings.committed.minimal_auto_hide_top
        {
            return;
        }
        let inside = super::minimal::minimal_top_band_contains(
            stage_left,
            stage_top,
            photo_w,
            event.position.x.as_f32(),
            event.position.y.as_f32(),
        );
        if inside {
            if !self.minimal_top_hovered || !self.minimal_top_visible {
                self.minimal_top_hovered = true;
                self.minimal_top_visible = true;
                self.minimal_top_timer_generation =
                    self.minimal_top_timer_generation.wrapping_add(1);
                self.minimal_top_timer_active = false;
                trace(&format!(
                    "minimal_top_controls_shown trigger=pointer_top x={:.1} y={:.1}",
                    event.position.x.as_f32(),
                    event.position.y.as_f32()
                ));
                cx.notify();
            }
        } else if self.minimal_top_hovered {
            self.minimal_top_hovered = false;
            trace("minimal_top_controls_pointer_left");
            if self.minimal_top_visible {
                self.arm_minimal_top_hide(cx);
            }
        }
    }

    pub(super) fn stop_drag(
        &mut self,
        _event: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drag = None;
        self.photo_drag_started = false;
        cx.notify();
    }
}

impl Drop for StillApp {
    fn drop(&mut self) {
        if self.session_ready {
            self.snapshot_session();
            if let Err(error) = session::save_session(&self.session) {
                trace(&format!("session_save_failed stage=drop {error}"));
            }
        }
    }
}

#[cfg(test)]
mod drag_tests {
    use super::*;

    #[test]
    fn released_button_clears_pan_state_and_ignores_motion() {
        let state = DragState {
            origin_x: 100.0,
            origin_y: 100.0,
            pan_x: 10.0,
            pan_y: -5.0,
        };
        let (drag, pan) = drag_update(Some(state), false, 140.0, 130.0);
        assert!(drag.is_none());
        assert!(pan.is_none());

        let (drag, pan) = drag_update(Some(state), true, 140.0, 130.0);
        assert!(drag.is_some());
        assert_eq!(pan, Some((50.0, 25.0)));

        let (drag, pan) = drag_update(None, true, 140.0, 130.0);
        assert!(drag.is_none());
        assert!(pan.is_none());
    }

    #[test]
    fn zoom_notice_formats_the_magnification_multiplier() {
        assert_eq!(zoom_notice_text(1.0), "1.00×");
        assert_eq!(zoom_notice_text(1.25), "1.25×");
        assert_eq!(zoom_notice_text(8.0), "8.00×");
        // Native 100% may exceed the slider's 8× range on high-resolution
        // photographs; the live readout must report the real magnitude.
        assert_eq!(zoom_notice_text(20.0), "20.00×");
        assert_eq!(zoom_notice_text(0.25), "0.25×");
    }

    #[test]
    fn native_zoom_uses_physical_pixels_across_dpi_and_image_sizes() {
        // 2400px fitted into 800 logical px: 800 physical at 100% DPI is 3×,
        // at 150% it paints into 1200 physical px so 2× is native.
        assert_eq!(native_zoom_for_physical(2400, 800.0, 1.0), Some(3.0));
        assert_eq!(native_zoom_for_physical(2400, 800.0, 1.5), Some(2.0));
        // Rotating swaps the oriented pixel width used by this calculation.
        assert_eq!(native_zoom_for_physical(1600, 800.0, 1.0), Some(2.0));
        // Small images need below-unity magnification for one-to-one pixels.
        assert_eq!(native_zoom_for_physical(64, 200.0, 2.0), Some(0.16));
        // Large originals may exceed the manual 8× slider maximum.
        assert_eq!(native_zoom_for_physical(12000, 800.0, 1.0), Some(15.0));
        assert_eq!(native_zoom_for_physical(0, 800.0, 1.0), None);
        assert_eq!(native_zoom_for_physical(100, 0.0, 1.0), None);
        assert_eq!(native_zoom_for_physical(100, 100.0, f32::NAN), None);
    }

    #[test]
    fn recent_photo_cache_keeps_four_non_builtin_entries_and_promotes_revisit() {
        let mut recent = Vec::new();
        for index in [6, 7, 8, 9, 10] {
            touch_recent_index(&mut recent, index);
        }
        assert_eq!(recent, vec![10, 9, 8, 7]);
        touch_recent_index(&mut recent, 8);
        assert_eq!(recent, vec![8, 10, 9, 7]);
        assert!(recent_cache_keeps(false, 0, 2, &recent));
        assert!(recent_cache_keeps(false, 12, 12, &recent));
        assert!(recent_cache_keeps(false, 0, 8, &recent));
        assert!(!recent_cache_keeps(false, 0, 6, &recent));
        assert!(recent_cache_keeps(true, 30, 30, &recent));
        assert!(recent_cache_keeps(true, 30, 9, &recent));
        assert!(!recent_cache_keeps(true, 30, 2, &recent));
    }

    #[test]
    fn restored_metadata_probe_is_parallel_bounded_and_preserves_saved_order() {
        assert_eq!(restore_worker_count(0, 16, 4), 0);
        assert_eq!(restore_worker_count(120, 1, 4), 1);
        assert_eq!(restore_worker_count(120, 2, 4), 2);
        assert_eq!(restore_worker_count(120, 32, 4), 4);
        assert_eq!(restore_worker_count(1, 32, 4), 1);

        let portrait = photo_path(PHOTOS[1].file.as_ref());
        let forest = photo_path(PHOTOS[2].file.as_ref());
        let missing = std::env::temp_dir().join(format!(
            "still-restore-missing-{}-{}.jpg",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let result = probe_restored_photo_seeds(vec![portrait.clone(), missing, forest.clone()], 3);
        assert_eq!(result.failed, 1);
        assert!(result.last_error.is_some());
        assert!(result.elapsed_ms.is_finite());
        assert_eq!(result.seeds.len(), 2);
        assert_eq!(result.seeds[0].path, portrait);
        assert_eq!(result.seeds[1].path, forest);
        assert_eq!(result.seeds[0].spec.width, PHOTOS[1].width);
        assert_eq!(result.seeds[1].spec.width, PHOTOS[2].width);
    }

    #[test]
    fn restored_tray_decode_is_compact_and_uses_the_decoration_invariant() {
        let path = photo_path(PHOTOS[0].file.as_ref());
        let decoded = decode_restored_thumbnail(&path, 208, 136, false)
            .expect("built-in fixture must decode");
        let source = decoded.source.size(0);
        let display = decoded.display.size(0);
        assert!(source.width.0 > 0 && source.width.0 <= 208);
        assert!(source.height.0 > 0 && source.height.0 <= 136);
        assert_eq!(display.width.0, 142);
        assert_eq!(display.height.0, 96);
        // The retained source is already thumbnail-sized: it cannot pin the
        // 882×588 fit frame or any wall texture for a restored file.
        assert!(
            decoded
                .source
                .as_bytes(0)
                .is_some_and(|bytes| bytes.len() <= 208 * 136 * 4)
        );
    }

    #[test]
    fn stale_restored_thumbnail_cannot_cross_request_epoch_or_path_slot() {
        let first = PathBuf::from("C:/photos/first.jpg");
        let second = PathBuf::from("C:/photos/second.jpg");
        let paths = [first.clone(), second.clone()];
        assert!(restored_thumbnail_result_is_current(
            7, 7, 3, 3, &paths, 1, &second
        ));
        assert!(!restored_thumbnail_result_is_current(
            7, 8, 3, 3, &paths, 1, &second
        ));
        assert!(!restored_thumbnail_result_is_current(
            7, 7, 3, 4, &paths, 1, &second
        ));
        assert!(!restored_thumbnail_result_is_current(
            7, 7, 3, 3, &paths, 0, &second
        ));
        assert!(!restored_thumbnail_result_is_current(
            7, 7, 3, 3, &paths, 2, &second
        ));
    }

    #[test]
    fn visible_ambient_ticker_keeps_notifying_without_focus_and_sleeps_when_minimized() {
        assert_eq!(
            ambient_tick_decision(true, false),
            AmbientTickDecision::Notify
        );
        assert_eq!(
            ambient_tick_decision(true, true),
            AmbientTickDecision::SleepMinimized
        );
        assert_eq!(
            ambient_tick_decision(false, false),
            AmbientTickDecision::Stop
        );
        assert_eq!(
            ambient_tick_decision(false, true),
            AmbientTickDecision::Stop
        );
    }

    #[test]
    fn presentation_material_ticker_runs_for_exhibition_minimal_and_wallpaper_only_when_visible() {
        use settings::AppearanceMode::{Exhibition, Minimal};

        for appearance in [Exhibition, Minimal] {
            assert!(ambient_material_flow_active(
                true, false, appearance, false, false, false
            ));
            assert!(!ambient_material_flow_active(
                false, false, appearance, false, false, false
            ));
            assert!(!ambient_material_flow_active(
                true, false, appearance, true, false, false
            ));
            assert!(!ambient_material_flow_active(
                true, false, appearance, false, false, true
            ));
            // The gallery deliberately evaluates exhibition's full Surface
            // even when the persisted viewer choice is minimal.
            assert!(ambient_material_flow_active(
                true, false, appearance, false, true, false
            ));
            assert!(!ambient_material_flow_active(
                true, false, appearance, true, true, false
            ));
        }
        // Draft editing may keep the existing settings preview timer alive.
        assert!(ambient_material_flow_active(
            true, true, Exhibition, false, false, false
        ));
        assert!(!ambient_material_flow_active(
            false, true, Minimal, false, false, false
        ));
    }

    #[test]
    fn tray_wheel_pages_by_a_visible_viewport_and_stops_at_both_ends() {
        use album::AlbumPageTurn::{Next, Previous};

        assert_eq!(tray_page_turn(0, 20, 6, Next), Some((0, 6)));
        assert_eq!(tray_page_turn(6, 20, 6, Next), Some((6, 12)));
        // The final page is clamped to a complete visible window instead of
        // exposing padding slots beyond the collection.
        assert_eq!(tray_page_turn(12, 20, 6, Next), Some((12, 14)));
        assert_eq!(tray_page_turn(14, 20, 6, Next), None);

        // Reverse paging moves back by one viewport and keeps the same
        // clamped lower boundary.
        assert_eq!(tray_page_turn(14, 20, 6, Previous), Some((14, 8)));
        assert_eq!(tray_page_turn(8, 20, 6, Previous), Some((8, 2)));
        assert_eq!(tray_page_turn(2, 20, 6, Previous), Some((2, 0)));
        assert_eq!(tray_page_turn(0, 20, 6, Previous), None);

        assert_eq!(tray_page_turn(0, 6, 6, Next), None);
        assert_eq!(tray_page_turn(0, 0, 6, Next), None);
        assert_eq!(tray_page_turn(0, 20, 0, Next), None);
    }
}
