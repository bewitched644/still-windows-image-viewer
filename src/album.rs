//! Album wall: photographic collections hung in white gallery frames beneath
//! the five track lights of the original gallery backdrop.
//!
//! The supplied 5504 x 3072 RGB PNG stays untouched as the master. The runtime
//! decodes its exact-half 2752 x 1536 lossless PNG derivative after the
//! ordinary viewer's first frame is presented, cutting the retained wall
//! texture from about 64.5 MiB to 16.1 MiB. Photos, layered shadows and museum
//! labels stay separate high-resolution UI layers instead of being baked into
//! a flattened image.

use super::controls::{
    EXHIBITION_INDICATOR, EXHIBITION_INK, EXHIBITION_MUTED, TITLEBAR_CONTROL_HOVER_FILL,
    TITLEBAR_CONTROL_IDLE_FILL, icon,
};
use super::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, BoxShadow, Div, FontWeight, ObjectFit, ScrollDelta,
    SpringAnimation, SpringConfig, Stateful, TouchPhase, ease_in_out, rgba,
};
use rayon::prelude::*;

/// Runtime texture bounds. The tracked 2K asset stays 2752×1536; decoding to
/// this bounded size keeps the gallery sharp on ordinary 1×/2× displays while
/// avoiding a 16.9MB wall texture plus 19MB of full-size covers.
pub(super) const ALBUM_WALL_WIDTH: u32 = 1920;
pub(super) const ALBUM_WALL_HEIGHT: u32 = 1072;
#[cfg(test)]
const ALBUM_WALL_SOURCE_WIDTH: u32 = 2752;
#[cfg(test)]
const ALBUM_WALL_SOURCE_HEIGHT: u32 = 1536;
#[cfg(test)]
const ALBUM_WALL_MASTER_WIDTH: u32 = 5504;
#[cfg(test)]
const ALBUM_WALL_MASTER_HEIGHT: u32 = 3072;
#[cfg(test)]
const ALBUM_WALL_MASTER_BYTES: usize = 17_046_753;
#[cfg(test)]
const ALBUM_WALL_2K_BYTES: usize = 7_488_491;

const ALBUM_COVER_WIDTH: u32 = 520;
const ALBUM_COVER_HEIGHT: u32 = 650;

/// Dedicated covers for all six built-ins. Five become wall albums; every
/// builtin also has a crisp texture when it appears inside an opened salon.
const COVER_PHOTO_INDICES: [usize; 6] = [0, 1, 2, 3, 4, 5];

/// Imported photos are previewed on salon walls at up to 2x display density.
/// These bounded textures keep a folder of dozens of photos affordable.
const IMPORT_THUMB_WIDTH: u32 = 520;
const IMPORT_THUMB_HEIGHT: u32 = 520;
const WALL_PAGE_SIZE: usize = 5;

/// Warm pools measured in the original PNG, normalised against its width.
/// The middle pool is the permanent horizontal anchor for every page count;
/// cover spacing itself is no longer inherited from these unequal positions.
const LIGHT_CENTRES: [f32; 5] = [
    334.0 / 1600.0,
    579.0 / 1600.0,
    808.0 / 1600.0,
    1047.0 / 1600.0,
    1284.0 / 1600.0,
];

/// One uniform clear-wall gap between adjacent framed covers, independent of
/// how many albums are on the current page. This replaces the old fixed light
/// slots, whose unequal spacing produced a visible hole on two- and four-cover
/// pages even though the whole group was centred correctly.
const WALL_COVER_CLEAR_GAP: f32 = 22.0;

/// Artwork geometry for the default 1600 x 1000 window (panel 1564 x 956).
const ART_WIDTH: f32 = 212.0;
const ART_HEIGHT: f32 = 268.0;
const ART_TOP_FRACTION: f32 = 0.310;
/// Clear wall between adjacent framed photographs at a fit of 1.0. The user
/// asked to add half of the previous 8px gutter, giving 12px.
const DETAIL_PRINT_GUTTER: f32 = 12.0;

// Fast, lightly under-damped response for image focus. With mass 1, natural
// frequency is sqrt(1200) ≈ 34.6 rad/s; 90% of the tiny 1.75% scale arrives
// in roughly 80ms instead of the previous soft spring's ~150ms.
const ARTWORK_SPRING: SpringConfig = SpringConfig::new(1200.0, 62.0, 1.0);
const ARTWORK_SPRING_EPSILON: f32 = 0.01;
/// Framed artwork rises as one unbroken raster; hover never rescales its skin.
const FRAMED_HOVER_LIFT: f32 = 1.2;

/// Album paging uses a short gallery glide rather than swapping a full page in
/// one frame. Both pages traverse the same ease-in-out curve, while the outgoing
/// page sheds opacity faster so labels never linger as a double exposure. The
/// motion settles without overshoot and never rescales the framed artwork.
pub(super) const ALBUM_PAGE_MOTION_DURATION: Duration = crate::motion::PAGE_TURN;
const ALBUM_PAGE_MOTION_TRAVEL: f32 = 48.0;
const ALBUM_WHEEL_COOLDOWN: Duration = crate::motion::WHEEL_COOLDOWN;
const ALBUM_TRACKPAD_TURN_PIXELS: f32 = 64.0;
const ALBUM_TRACKPAD_STREAM_GAP: Duration = Duration::from_millis(180);

// Wall captions are typography only: a short near-white rule, a quiet sans
// title, and a smaller count. They are not controls and never receive a
// container, glass fill, rim, index badge, or hover state.
const LABEL_GAP: f32 = 22.0;
const LABEL_INSET: f32 = 3.0;
const LABEL_RULE_WIDTH: f32 = 22.0;
const LABEL_RULE_TO_TITLE: f32 = 9.0;
const LABEL_TITLE_SIZE: f32 = 13.0;
const LABEL_TITLE_TRACKING: f32 = 0.135;
const LABEL_TITLE_TO_COUNT: f32 = 7.0;
const LABEL_COUNT_SIZE: f32 = 8.5;
const LABEL_COUNT_TRACKING: f32 = 0.115;

// Wall shadow plate. The artwork occupies x=40..252, y=0..268; forty
// transparent pixels on each side and 220 below leave room for the soft cast
// to fade without a hard texture boundary. The wall renderer stretches this
// same plate to the finished outer frame, so the restored shadow stays behind
// the complete moulding and artwork instead of peeking through the ivory.
const PRINT_SHADOW_MARGIN: f32 = 40.0;
const PRINT_SHADOW_TAIL: f32 = 220.0;
const PRINT_SHADOW_WIDTH: f32 = ART_WIDTH + PRINT_SHADOW_MARGIN * 2.0;
const PRINT_SHADOW_HEIGHT: f32 = ART_HEIGHT + PRINT_SHADOW_TAIL;
const PRINT_SHADOW_SCALE: usize = 2;
const PRINT_SHADOW_REACH: f32 = 26.0;
const PRINT_SHADOW_PEAK_ALPHA: f32 = 0.60;

pub(super) struct AlbumWallAssets {
    pub(super) wall: Arc<RenderImage>,
    pub(super) covers: Vec<Option<Arc<RenderImage>>>,
    pub(super) print_shadow: Arc<RenderImage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AlbumPageTurn {
    Previous,
    Next,
}

impl AlbumPageTurn {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Previous => "previous",
            Self::Next => "next",
        }
    }

    fn exit_sign(self) -> f32 {
        match self {
            Self::Next => -1.0,
            Self::Previous => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct AlbumPageTransition {
    pub(super) generation: u64,
    pub(super) scope: PagerScope,
    pub(super) direction: AlbumPageTurn,
    pub(super) from_page: usize,
    pub(super) to_page: usize,
    pub(super) started: Instant,
}

/// Converts continuous Windows/source scroll streams into at most one archive
/// page turn per wheel notch or touch gesture. A trackpad gesture is consumed
/// after one commit so its decaying inertia cannot advance several pages.
#[derive(Debug, Default)]
pub(super) struct AlbumScrollInput {
    last_turn: Option<Instant>,
    precise_active: bool,
    precise_consumed: bool,
    precise_delta_y: f32,
    last_precise_event: Option<Instant>,
}

impl AlbumScrollInput {
    pub(super) fn release_boundary_notch(&mut self) {
        // A wheel notch against the first/last page does not animate. Let an
        // immediate reverse notch cross back into the available range instead
        // of charging the post-turn cooldown for a page that never moved.
        self.last_turn = None;
        self.precise_consumed = false;
    }

    fn reset_precise(&mut self) {
        self.precise_active = false;
        self.precise_consumed = false;
        self.precise_delta_y = 0.0;
        self.last_precise_event = None;
    }

    fn recent_turn(&self, now: Instant) -> bool {
        self.last_turn
            .is_some_and(|last| now.saturating_duration_since(last) < ALBUM_WHEEL_COOLDOWN)
    }

    pub(super) fn accept(
        &mut self,
        delta: ScrollDelta,
        phase: TouchPhase,
        now: Instant,
    ) -> Option<AlbumPageTurn> {
        match delta {
            ScrollDelta::Lines(delta) => {
                self.reset_precise();
                if !delta.y.is_finite() || delta.y.abs() < 0.01 || self.recent_turn(now) {
                    return None;
                }
                self.last_turn = Some(now);
                Some(if delta.y > 0.0 {
                    AlbumPageTurn::Previous
                } else {
                    AlbumPageTurn::Next
                })
            }
            ScrollDelta::Pixels(delta) => match phase {
                TouchPhase::Ended | TouchPhase::Cancelled => {
                    self.reset_precise();
                    None
                }
                TouchPhase::Started => {
                    self.reset_precise();
                    self.precise_active = true;
                    self.precise_consumed = self.recent_turn(now);
                    self.last_precise_event = Some(now);
                    None
                }
                TouchPhase::Moved => {
                    let new_stream = !self.precise_active
                        || self.last_precise_event.is_some_and(|last| {
                            now.saturating_duration_since(last) > ALBUM_TRACKPAD_STREAM_GAP
                        });
                    if new_stream {
                        self.reset_precise();
                        self.precise_active = true;
                        self.precise_consumed = self.recent_turn(now);
                    }
                    self.last_precise_event = Some(now);
                    if self.precise_consumed {
                        return None;
                    }
                    let delta_y = delta.y.as_f32();
                    if !delta_y.is_finite() || delta_y.abs() < 0.01 {
                        return None;
                    }
                    if self.precise_delta_y.signum() != delta_y.signum() {
                        self.precise_delta_y = 0.0;
                    }
                    self.precise_delta_y += delta_y;
                    if self.precise_delta_y.abs() < ALBUM_TRACKPAD_TURN_PIXELS {
                        return None;
                    }
                    self.precise_consumed = true;
                    self.last_turn = Some(now);
                    Some(if self.precise_delta_y > 0.0 {
                        AlbumPageTurn::Previous
                    } else {
                        AlbumPageTurn::Next
                    })
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AlbumSelection {
    Curated(usize),
    Imported(u64),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum AlbumLaunch {
    Curated(usize),
    Imported(u64),
}

#[derive(Clone)]
pub(super) struct ImportedPhoto {
    pub(super) path: PathBuf,
    pub(super) spec: PhotoSpec,
}

#[derive(Clone)]
pub(super) struct ImportedAlbum {
    pub(super) id: u64,
    pub(super) name: String,
    pub(super) root: PathBuf,
    pub(super) photos: Vec<ImportedPhoto>,
    pub(super) thumbs: Vec<Arc<RenderImage>>,
    /// Validated raw BGRA preview records on disk. A restored album keeps its
    /// thumbnails out of memory until its salon is opened; fresh imports also
    /// populate `thumbs` immediately and use this list only as cache metadata.
    pub(super) cached_thumbs: Vec<library::CachedImage>,
    pub(super) cover: Arc<RenderImage>,
    pub(super) skipped: usize,
}

type DetailMember = (Arc<RenderImage>, usize, String);

pub(super) fn curated_album_count() -> usize {
    ALBUMS.len()
}

pub(super) fn wall_page_count(total_albums: usize) -> usize {
    total_albums.div_ceil(WALL_PAGE_SIZE).max(1)
}

pub(super) fn curated_photo_indices(album_index: usize) -> Option<&'static [usize]> {
    ALBUMS.get(album_index).map(|album| album.members)
}

pub(super) fn salon_page_count(total_photos: usize) -> usize {
    gallery_layout::page_count(total_photos)
}

/// Extension prefilter only; still_core remains the authority and probes real
/// bytes before a file is accepted. Includes every still format and RAW dialect.
fn is_candidate_image(path: &Path) -> bool {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "jpg"
            | "jpeg"
            | "jpe"
            | "jfif"
            | "png"
            | "apng"
            | "webp"
            | "gif"
            | "bmp"
            | "dib"
            | "tif"
            | "tiff"
            | "qoi"
            | "avif"
            | "heic"
            | "heif"
            | "jxl"
            | "psd"
            | "svg"
            | "svgz"
            | "jp2"
            | "j2k"
            | "j2c"
            | "cr2"
            | "cr3"
            | "nef"
            | "nrw"
            | "arw"
            | "srf"
            | "sr2"
            | "dng"
            | "raf"
            | "rw2"
            | "orf"
            | "pef"
            | "srw"
            | "iiq"
            | "3fr"
            | "ari"
            | "erf"
            | "mos"
            | "mrw"
            | "x3f"
            | "rwl"
            | "raw"
    )
}

fn collect_folder_images(
    directory: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
    unreadable: &mut usize,
) {
    if depth > 64 {
        *unreadable += 1;
        return;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        *unreadable += 1;
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort_by_key(|path| path.to_string_lossy().to_lowercase());
    for path in paths {
        let Ok(kind) = std::fs::symlink_metadata(&path) else {
            *unreadable += 1;
            continue;
        };
        // Do not follow directory symlinks or junctions: a folder import must
        // terminate even when a directory contains a loop back to an ancestor.
        if kind.file_type().is_dir() {
            collect_folder_images(&path, depth + 1, out, unreadable);
        } else if kind.file_type().is_file() && is_candidate_image(&path) {
            out.push(path);
        }
    }
}

/// Bounded preview-decoder fan-out: leave roughly a quarter of the logical
/// processors for GPUI and cap memory-heavy simultaneous decodes at eight.
fn import_worker_count(candidates: usize, parallelism: usize) -> usize {
    let target = if parallelism <= 1 {
        1
    } else {
        (parallelism * 3 / 4).clamp(2, 8)
    };
    target.min(candidates.max(1))
}

/// Album frames use a portrait aperture. Sorting by filename can make a folder
/// of mixed compositions advertise itself with a panorama or a phone-screenshot
/// strip. Pick the decoded photo whose aspect is closest to the portrait print,
/// preserving filename order as the tie-breaker. A folder containing only wide
/// images still chooses its first photo and the wall renders that cover as a
/// contained poster rather than magnifying a narrow center crop.
fn best_imported_cover_index(photos: &[ImportedPhoto]) -> usize {
    let target_aspect = f64::from(ART_WIDTH) / f64::from(ART_HEIGHT);
    photos
        .iter()
        .enumerate()
        .min_by(|(left_index, left), (right_index, right)| {
            let score = |photo: &ImportedPhoto| {
                let aspect =
                    f64::from(photo.spec.width.max(1)) / f64::from(photo.spec.height.max(1));
                (aspect / target_aspect).ln().abs()
            };
            score(left)
                .total_cmp(&score(right))
                .then_with(|| left_index.cmp(right_index))
        })
        .map_or(0, |(index, _)| index)
}

/// Scans one chosen directory recursively without touching the UI thread.
/// Files that fail probing or preview decoding are skipped and counted; the
/// original files are never modified. The first decodable image is also
/// prepared as the new album's portrait cover on the actual album wall.
pub(super) fn load_imported_folder(root: &Path, id: u64) -> Result<ImportedAlbum, String> {
    let root = std::fs::canonicalize(root)
        .map_err(|error| tfmt("无法访问文件夹：{error}", &[("error", &error)]))?;
    if !root.is_dir() {
        return Err(tr("所选路径不是文件夹").to_owned());
    }
    let mut paths = Vec::new();
    let mut unreadable = 0usize;
    let scan_started = Instant::now();
    collect_folder_images(&root, 0, &mut paths, &mut unreadable);
    if paths.is_empty() {
        return Err(tr("这个文件夹里没有找到可读取的图片").to_owned());
    }
    trace(&format!(
        "folder_import_scan_complete candidates={} unreadable={} elapsed_ms={:.3}",
        paths.len(),
        unreadable,
        scan_started.elapsed().as_secs_f64() * 1000.0
    ));
    // Every candidate is an independent immutable file decode. Stay off the
    // global Rayon pool, leave headroom for the GPUI worker, and cap fan-out so
    // a folder of huge RAW/PNG files cannot allocate an unbounded number of
    // simultaneous decoder buffers. Indexed `collect` preserves filename order.
    let workers = import_worker_count(
        paths.len(),
        std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(4),
    );
    let decode_candidate = |path: PathBuf| -> Option<(ImportedPhoto, Arc<RenderImage>)> {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let spec = local_photo(&path).ok()?;
            let (thumb, _, _) =
                decode_photo(&path, IMPORT_THUMB_WIDTH, IMPORT_THUMB_HEIGHT, None).ok()?;
            Some((ImportedPhoto { path, spec }, thumb))
        }));
        outcome.ok().flatten()
    };
    let decode_started = Instant::now();
    let decoded: Vec<Option<(ImportedPhoto, Arc<RenderImage>)>> = if workers > 1 {
        match rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .thread_name(|index| format!("still-import-{index}"))
            .build()
        {
            Ok(pool) => pool.install(|| paths.into_par_iter().map(decode_candidate).collect()),
            Err(_) => paths.into_iter().map(decode_candidate).collect(),
        }
    } else {
        paths.into_iter().map(decode_candidate).collect()
    };
    let mut photos = Vec::with_capacity(decoded.len());
    let mut thumbs = Vec::with_capacity(decoded.len());
    let mut skipped = unreadable;
    for item in decoded {
        match item {
            Some((photo, thumb)) => {
                photos.push(photo);
                thumbs.push(thumb);
            }
            None => skipped += 1,
        }
    }
    trace(&format!(
        "folder_import_previews_ready workers={} decoded={} skipped={} elapsed_ms={:.3}",
        workers,
        photos.len(),
        skipped,
        decode_started.elapsed().as_secs_f64() * 1000.0
    ));
    if photos.is_empty() {
        return Err(tr("文件夹中的图片都没有成功解码").to_owned());
    }
    let cover_started = Instant::now();
    let cover_index = best_imported_cover_index(&photos);
    let cover_photo = &photos[cover_index];
    trace(&format!(
        "folder_import_cover_selected index={} file={} source={}x{} aspect={:.3}",
        cover_index,
        cover_photo.spec.file,
        cover_photo.spec.width,
        cover_photo.spec.height,
        f64::from(cover_photo.spec.width.max(1)) / f64::from(cover_photo.spec.height.max(1))
    ));
    let (cover, _, _) = decode_photo(
        &cover_photo.path,
        ALBUM_COVER_WIDTH,
        ALBUM_COVER_HEIGHT,
        None,
    )
    .map_err(|error| tfmt("无法制作相册封面：{error}", &[("error", &error)]))?;
    trace(&format!(
        "folder_import_cover_ready elapsed_ms={:.3}",
        cover_started.elapsed().as_secs_f64() * 1000.0
    ));
    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| root.display().to_string());
    Ok(ImportedAlbum {
        id,
        name,
        root,
        photos,
        thumbs,
        cached_thumbs: Vec::new(),
        cover,
        skipped,
    })
}

fn album_wall_path() -> PathBuf {
    crate::assets_dir().join("album/gallery-wall-2k.png")
}

#[cfg(test)]
fn album_wall_master_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/album/gallery-wall.png")
}

/// Decodes the complete wall and the six dedicated portrait cover textures.
/// The wall owns the calling GPUI worker while covers fan out to a small,
/// fixed set of scoped threads, so album preparation takes roughly the wall's
/// decode time instead of adding six sequential image decodes after it.
/// The wall is the tracked 2752 x 1536 derivative, decoded at 1:1 and only
/// resampled for display by the GPU. Covers remain independent native textures.
pub(super) fn decode_album_wall_assets() -> Result<AlbumWallAssets, String> {
    let started = Instant::now();
    std::thread::scope(|scope| -> Result<AlbumWallAssets, String> {
        let mut cover_threads = Vec::with_capacity(COVER_PHOTO_INDICES.len());
        for photo_index in COVER_PHOTO_INDICES {
            let handle = std::thread::Builder::new()
                .name(format!("still-album-cover-{photo_index}"))
                .spawn_scoped(scope, move || -> Result<Arc<RenderImage>, String> {
                    let spec = &model::PHOTOS[photo_index];
                    decode_photo(
                        &photo_path(&spec.file),
                        ALBUM_COVER_WIDTH,
                        ALBUM_COVER_HEIGHT,
                        None,
                    )
                    .map(|(cover, _, _)| cover)
                    .map_err(|error| {
                        tfmt(
                            "无法解码相册封面「{}」：{error}",
                            &[("", &model::photo_title(spec)), ("error", &error)],
                        )
                    })
                })
                .map_err(|error| tfmt("无法启动相册封面解码：{error}", &[("error", &error)]))?;
            cover_threads.push((photo_index, handle));
        }

        let (wall, _, _) = decode_photo(
            &album_wall_path(),
            ALBUM_WALL_WIDTH,
            ALBUM_WALL_HEIGHT,
            None,
        )?;
        let wall_size = wall.size(0);
        if wall_size.width.0 as u32 != ALBUM_WALL_WIDTH
            || wall_size.height.0 as u32 != ALBUM_WALL_HEIGHT
        {
            return Err(tfmt(
                "相册墙纹理尺寸不符：{}×{}，应为 {}×{}",
                &[
                    ("", &(wall_size.width.0)),
                    ("", &(wall_size.height.0)),
                    ("", &(ALBUM_WALL_WIDTH)),
                    ("", &(ALBUM_WALL_HEIGHT)),
                ],
            ));
        }
        trace(&format!(
            "album_wall_native_wall_ready elapsed_ms={:.3}",
            started.elapsed().as_secs_f64() * 1000.0
        ));

        let mut covers: Vec<Option<Arc<RenderImage>>> =
            (0..model::PHOTOS.len()).map(|_| None).collect();
        for (photo_index, handle) in cover_threads {
            let cover = handle.join().map_err(|_| {
                tfmt(
                    "相册封面「{}」解码线程异常退出",
                    &[("", &model::photo_title(&model::PHOTOS[photo_index]))],
                )
            })??;
            covers[photo_index] = Some(cover);
        }
        let print_shadow = raster_vertical_print_shadow();
        trace(&format!(
            "album_wall_assets_assembled elapsed_ms={:.3}",
            started.elapsed().as_secs_f64() * 1000.0
        ));
        Ok(AlbumWallAssets {
            wall,
            covers,
            print_shadow,
        })
    })
}

/// Each album is a real grouping of built-in photographs. Counts are therefore
/// the lengths of these lists rather than decorative numbers. A group may
/// overlap another, just like an editorial collection on a gallery wall.
struct AlbumSpec {
    id: &'static str,
    title: &'static str,
    cover_photo: usize,
    members: &'static [usize],
}

const ALBUMS: [AlbumSpec; 5] = [
    AlbumSpec {
        id: "woodland",
        title: "林间秘境",
        cover_photo: 2,
        members: &[2],
    },
    AlbumSpec {
        id: "nature",
        title: "自然之美",
        cover_photo: 3,
        members: &[3, 0],
    },
    AlbumSpec {
        id: "form-colour",
        title: "形色之间",
        cover_photo: 5,
        members: &[5],
    },
    AlbumSpec {
        id: "architecture",
        title: "建筑之诗",
        cover_photo: 1,
        members: &[1],
    },
    AlbumSpec {
        id: "starlight",
        title: "星夜漫游",
        cover_photo: 4,
        members: &[4],
    },
];

/// Result of CSS-like object-fit: cover for the full-resolution wall texture.
/// All artwork coordinates are anchored to this drawn image rectangle, not to
/// the panel edge, so the covers keep their relationship to the painted pools
/// at any size.
#[derive(Clone, Copy, Debug)]
struct CoverRect {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

fn cover_rect(
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    image_w: f32,
    image_h: f32,
) -> CoverRect {
    let scale = (width / image_w).max(height / image_h);
    let drawn_w = image_w * scale;
    let drawn_h = image_h * scale;
    CoverRect {
        left: left + (width - drawn_w) * 0.5,
        top: top + (height - drawn_h) * 0.5,
        width: drawn_w,
        height: drawn_h,
    }
}

fn album_wall_ui_scale(panel_w: f32, panel_h: f32) -> f32 {
    ((panel_w / 1564.0).min(panel_h / 956.0)).clamp(0.68, 2.2)
}

/// Lay out only the covers actually present on this page around the central
/// gallery light. Every adjacent pair uses the same clear-wall gap; changing
/// from one to two, three, four or five albums therefore changes the total
/// group width symmetrically without changing the rhythm between frames.
fn wall_cover_centres(painted: CoverRect, visible: usize, ui_scale: f32) -> Vec<f32> {
    if visible == 0 {
        return Vec::new();
    }
    let art_width = ART_WIDTH * ui_scale;
    let border = crate::album_frame::FRAME_BORDER * ui_scale;
    let outer_width = art_width + border * 2.0;
    let gap = WALL_COVER_CLEAR_GAP * ui_scale;
    let group_width = outer_width * visible as f32 + gap * visible.saturating_sub(1) as f32;
    let group_centre = painted.left + painted.width * LIGHT_CENTRES[2];
    let outer_left = group_centre - group_width * 0.5;
    (0..visible)
        .map(|index| outer_left + outer_width * 0.5 + index as f32 * (outer_width + gap))
        .collect()
}

/// Rasterizes the wall's reusable vertical print-shadow plate. Under the
/// opaque cover its density grows from almost transparent at the top to the
/// darkest value at the bottom edge, then fades for 220 logical pixels below.
/// A smooth horizontal falloff feathers both sides without drawing a contour.
fn raster_vertical_print_shadow() -> Arc<RenderImage> {
    let out_w = PRINT_SHADOW_WIDTH as usize * PRINT_SHADOW_SCALE;
    let out_h = PRINT_SHADOW_HEIGHT as usize * PRINT_SHADOW_SCALE;
    let centre = PRINT_SHADOW_WIDTH * 0.5;
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for y in 0..out_h {
        let ly = (y as f32 + 0.5) / PRINT_SHADOW_SCALE as f32;
        let (vertical, reach_scale) = if ly <= ART_HEIGHT {
            let t = (ly / ART_HEIGHT).clamp(0.0, 1.0);
            (0.045 + 0.955 * t.powf(1.62), 0.78 + 0.22 * t)
        } else {
            let t = ((ly - ART_HEIGHT) / PRINT_SHADOW_TAIL).clamp(0.0, 1.0);
            ((1.0 - t).powf(1.25), 1.0 + 0.50 * t)
        };
        let row_alpha = PRINT_SHADOW_PEAK_ALPHA * vertical;
        let reach = PRINT_SHADOW_REACH * reach_scale;
        for x in 0..out_w {
            let lx = (x as f32 + 0.5) / PRINT_SHADOW_SCALE as f32;
            let outside = (lx - centre).abs() - ART_WIDTH * 0.5;
            let u = ((outside + reach) / (2.0 * reach)).clamp(0.0, 1.0);
            let falloff = 1.0 - u * u * (3.0 - 2.0 * u);
            let alpha = (row_alpha * falloff * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[7, 6, 5, alpha]);
        }
    }
    render_image_from_rgba(out_w, out_h, rgba)
}

/// Framed artwork uses only two broad, downward cast shadows. The old tight
/// ambient layer (0.4px offset, 2.6px blur) drew a dark rim around the ivory
/// moulding and read as a third outline during hover. These soft layers never
/// trace the frame perimeter, and keeping them on both states makes the
/// intrinsic moulding + mat layers visually stable under the pointer.
fn framed_print_shadows(scale: f32, hover_amount: f32) -> Vec<BoxShadow> {
    let lift = 1.0 + 0.06 * hover_amount.clamp(0.0, 1.0);
    vec![
        BoxShadow::new(px(0.0), px(3.8 * scale * lift), rgba(0x0605055c).into())
            .blur_radius(px(11.0 * scale)),
        BoxShadow::new(
            px(0.25 * scale),
            px(9.5 * scale * lift),
            rgba(0x07060533).into(),
        )
        .blur_radius(px(24.0 * scale))
        .spread_radius(px(-1.2 * scale)),
    ]
}

/// Covers keep the two dense wall cast layers from the original frameless
/// presentation, now anchored to the finished outer frame. Their downward
/// travel returns on hover while the frame itself stays at a fixed raster size.
/// The old tight ambient layer stays out: around ivory moulding it read as an
/// extra dark outline rather than as depth.
fn wall_cover_cast_shadows(scale: f32, hover_amount: f32) -> Vec<BoxShadow> {
    let lift = 1.0 + 0.08 * hover_amount.clamp(0.0, 1.0);
    vec![
        BoxShadow::new(
            px(1.4 * scale),
            px(7.0 * scale * lift),
            rgba(0x060505c2).into(),
        )
        .blur_radius(px(10.0 * scale)),
        BoxShadow::new(
            px(2.0 * scale),
            px(15.0 * scale * lift),
            rgba(0x07060587).into(),
        )
        .blur_radius(px(22.0 * scale))
        .spread_radius(px(-scale)),
    ]
}

#[allow(clippy::too_many_arguments)]
fn album_artwork(
    id: String,
    title: String,
    count: usize,
    launch: AlbumLaunch,
    cover: Arc<RenderImage>,
    print_shadow: Arc<RenderImage>,
    centre_x: f32,
    top: f32,
    ui_scale: f32,
    hovered: bool,
    interactive: bool,
    cx: &mut Context<StillApp>,
) -> impl IntoElement {
    let width = ART_WIDTH * ui_scale;
    let height = ART_HEIGHT * ui_scale;
    let frame_border = crate::album_frame::FRAME_BORDER * ui_scale;
    let outer_width = width + frame_border * 2.0;
    let outer_height = height + frame_border * 2.0;
    let outer_left = centre_x - outer_width * 0.5;
    let outer_top = top - frame_border;
    let frame_overlay = crate::album_frame::overlay(width, height, ui_scale);
    let radius = (1.1 * ui_scale).max(0.6);
    let cover_size = cover.size(0);
    let cover_aspect = cover_size.width.0.max(1) as f32 / cover_size.height.0.max(1) as f32;
    // Imported collections may consist entirely of ultrawide frames. Filling
    // a portrait aperture from those files enlarges an arbitrary center slice
    // into an unrecognizable body/cloth detail. Keep the complete frame crisp
    // and contained, with a dimmed cover-coloured surround for visual weight.
    // Curated covers and ordinary portrait/square imports retain the original
    // edge-to-edge cover treatment.
    let imported_poster = matches!(launch, AlbumLaunch::Imported(_)) && cover_aspect > 1.25;
    let aperture_content: AnyElement = if imported_poster {
        div()
            .size_full()
            .child(
                img(cover.clone())
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.34),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .bg(rgba(0x17120f99)),
            )
            .child(
                img(cover)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    } else {
        img(cover)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    };
    // The original shadow plate is authored around the 212×268 photo. Stretch
    // its gradient footprint to the complete outer frame so all of the light
    // moulding stays in front of the shadow and the 220px tail emerges below
    // the bottom rail exactly as it did beneath the former unframed cover.
    let shadow_scale_x = outer_width / width;
    let shadow_scale_y = outer_height / height;
    let shadow_width = PRINT_SHADOW_WIDTH * ui_scale * shadow_scale_x;
    let shadow_height = PRINT_SHADOW_HEIGHT * ui_scale * shadow_scale_y;
    let shadow_left = -PRINT_SHADOW_MARGIN * ui_scale * shadow_scale_x;
    let id_for_hover = id.clone();
    let layer_prefix = if interactive {
        "album-wall"
    } else {
        "album-wall-out"
    };
    let base = div()
        .id(SharedString::from(format!("{layer_prefix}-art-{id}")))
        .when(interactive, |element| {
            element
                .role(gpui::Role::Button)
                .aria_label(tfmt(
                    "打开相册「{title}」，共 {count} 张",
                    &[("title", &title), ("count", &count)],
                ))
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_hover(cx.listener(move |this, is_hovered, _window, cx| {
                    this.on_album_wall_hover(id_for_hover.clone(), is_hovered, cx)
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.open_album_launch(launch, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event, _window, cx| {
                        this.on_album_right_click(launch, event, cx)
                    }),
                )
        })
        .rounded(px(radius))
        .bg(rgb(0xe8e3d8))
        .child(
            div()
                .absolute()
                .left(px(shadow_left))
                .top_0()
                .w(px(shadow_width))
                .h(px(shadow_height))
                .child(img(print_shadow).size_full()),
        )
        .child(
            div()
                .absolute()
                .left(px(frame_border))
                .top(px(frame_border))
                .w(px(width))
                .h(px(height))
                .bg(rgb(0x17120f))
                // GPUI's ObjectFit::Cover can retain an oversized raster and
                // paint beyond the element's height (observed with the
                // 3584×16130 strip cover). The aperture is the clipping mask;
                // the frame skin is drawn above it as a separate layer.
                .overflow_hidden()
                .child(aperture_content),
        )
        .child(img(frame_overlay).absolute().left_0().top_0().size_full());
    let spring = SpringAnimation::new(ARTWORK_SPRING)
        .to(if hovered && interactive {
            1.0_f32
        } else {
            0.0_f32
        })
        .with_epsilon(ARTWORK_SPRING_EPSILON);
    base.with_spring(
        SharedString::from(format!("{layer_prefix}-spring-{id}")),
        spring,
        move |this, amount: f32| {
            let amount = amount.clamp(0.0, 1.0);
            // The complete moulding, mat and artwork rise together. Keeping
            // the raster size fixed avoids resampling the ivory skin on hover.
            this.absolute()
                .left(px(outer_left))
                .top(px(outer_top - FRAMED_HOVER_LIFT * amount))
                .w(px(outer_width))
                .h(px(outer_height))
                .shadow(wall_cover_cast_shadows(ui_scale, amount))
        },
    )
}
fn album_plaque(
    title: &str,
    count: usize,
    centre_x: f32,
    frame_border: f32,
    top: f32,
    ui_scale: f32,
    dimmed: bool,
) -> Div {
    let width = ART_WIDTH * ui_scale;
    let left = centre_x - width * 0.5 - frame_border + LABEL_INSET * ui_scale;
    let rule_width = (LABEL_RULE_WIDTH * ui_scale).clamp(16.0, 34.0);
    let rule_to_title = (LABEL_RULE_TO_TITLE * ui_scale).clamp(6.5, 16.0);
    let title_size = (LABEL_TITLE_SIZE * ui_scale).clamp(10.5, 24.0);
    let title_to_count = (LABEL_TITLE_TO_COUNT * ui_scale).clamp(5.0, 13.0);
    let count_size = (LABEL_COUNT_SIZE * ui_scale).clamp(8.0, 15.0);
    let title_glyphs: Vec<Div> = title
        .chars()
        .map(|glyph| div().child(glyph.to_string()))
        .collect();
    let count_glyphs: Vec<Div> = tfmt("共 {count} 张", &[("count", &count)])
        .chars()
        .map(|glyph| div().child(glyph.to_string()))
        .collect();
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .flex()
        .flex_col()
        .items_start()
        .opacity(if dimmed { 0.58 } else { 1.0 })
        .child(
            div()
                .w(px(rule_width))
                .h(px(ui_scale.max(1.0)))
                .rounded_full()
                .bg(rgba((EXHIBITION_INDICATOR << 8) | 0xc8)),
        )
        .child(
            div()
                .mt(px(rule_to_title))
                .flex()
                .items_center()
                .gap(px(title_size * LABEL_TITLE_TRACKING))
                .font_family("Noto Sans SC")
                .text_size(px(title_size))
                .line_height(px(title_size * 1.12))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba((EXHIBITION_INK << 8) | 0xeb))
                .whitespace_nowrap()
                .children(title_glyphs),
        )
        .child(
            div()
                .mt(px(title_to_count))
                .flex()
                .items_center()
                .gap(px(count_size * LABEL_COUNT_TRACKING))
                .font_family("Noto Sans SC")
                .text_size(px(count_size))
                .line_height(px(count_size * 1.18))
                .font_weight(FontWeight::NORMAL)
                .text_color(rgba((EXHIBITION_MUTED << 8) | 0xb0))
                .whitespace_nowrap()
                .children(count_glyphs),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PagerScope {
    Wall,
    Salon,
}

#[allow(clippy::too_many_arguments)]
fn album_pager(
    app: &StillApp,
    centre_x: f32,
    top: f32,
    ui_scale: f32,
    page: usize,
    pages: usize,
    scope: PagerScope,
    interactive: bool,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let button = 34.0 * ui_scale;
    let icon_size = 15.0 * ui_scale;
    let font_size = (15.0 * ui_scale).clamp(12.0, 20.0);
    let scope_name = if matches!(scope, PagerScope::Wall) {
        "wall"
    } else {
        "salon"
    };
    let layer_suffix = if interactive { "" } else { "-out" };
    let circle = |glyph: Glyph, enabled: bool| {
        let element = div()
            .id(SharedString::from(format!(
                "album-pager-{scope_name}{layer_suffix}-{}",
                if matches!(glyph, Glyph::ChevronLeft) {
                    "prev"
                } else {
                    "next"
                }
            )))
            .size(px(button))
            .rounded_full()
            .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
            .border_1()
            .border_color(rgba(0xffffff21))
            .flex()
            .items_center()
            .justify_center()
            .child(icon(
                &app.icons,
                glyph,
                icon_size,
                if enabled { 0.96 } else { 0.30 },
            ));
        if enabled && interactive {
            let actions = match (scope, glyph) {
                (PagerScope::Wall, Glyph::ChevronLeft) => AlbumPagerButton::WallPrevious,
                (PagerScope::Wall, _) => AlbumPagerButton::WallNext,
                (PagerScope::Salon, Glyph::ChevronLeft) => AlbumPagerButton::SalonPrevious,
                (PagerScope::Salon, _) => AlbumPagerButton::SalonNext,
            };
            let element = element
                .role(gpui::Role::Button)
                .aria_label(match actions {
                    AlbumPagerButton::WallPrevious | AlbumPagerButton::SalonPrevious => {
                        tr("上一页")
                    }
                    AlbumPagerButton::WallNext | AlbumPagerButton::SalonNext => tr("下一页"),
                })
                .block_mouse_except_scroll()
                .cursor_pointer()
                .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)));
            match actions {
                AlbumPagerButton::WallPrevious => {
                    element.on_click(cx.listener(StillApp::album_wall_previous_click))
                }
                AlbumPagerButton::WallNext => {
                    element.on_click(cx.listener(StillApp::album_wall_next_click))
                }
                AlbumPagerButton::SalonPrevious => {
                    element.on_click(cx.listener(StillApp::album_salon_previous_click))
                }
                AlbumPagerButton::SalonNext => {
                    element.on_click(cx.listener(StillApp::album_salon_next_click))
                }
            }
        } else {
            element
        }
    };
    div()
        .id(SharedString::from(format!(
            "album-{scope_name}{layer_suffix}-pager"
        )))
        .absolute()
        .left(px(centre_x - 82.0 * ui_scale))
        .top(px(top))
        .w(px(164.0 * ui_scale))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(13.0 * ui_scale))
        .child(circle(Glyph::ChevronLeft, page > 0))
        .child(
            div()
                .w(px(44.0 * ui_scale))
                .flex()
                .justify_center()
                .font_family("Bahnschrift")
                .text_size(px(font_size))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba((EXHIBITION_INK << 8) | 0xe0))
                .child(format!("{}  /  {}", page + 1, pages.max(1))),
        )
        .child(circle(Glyph::ChevronRight, page + 1 < pages))
}

#[derive(Clone, Copy)]
enum AlbumPagerButton {
    WallPrevious,
    WallNext,
    SalonPrevious,
    SalonNext,
}

fn album_import_action(
    app: &StillApp,
    id: &'static str,
    left: f32,
    top: f32,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(tr("导入文件夹，读取其中的全部图片"))
        .occlude()
        .when(!app.album_import_loading, |button| {
            button
                .cursor_pointer()
                // Same quiet glass and deep-teal hover as the round titlebar
                // actions beside it. Only the fill changes.
                .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
                .on_click(cx.listener(StillApp::import_folder_click))
        })
        .absolute()
        .left(px(left))
        .top(px(top))
        .h(px(32.0))
        .w(px(124.0))
        .rounded_full()
        .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
        .border_1()
        .border_color(rgba(0xffffff21))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba((EXHIBITION_INK << 8) | 0xf5))
        .child(icon(&app.icons, Glyph::Plus, 11.0, 0.96))
        .child(if app.album_import_loading {
            tr("正在读取文件夹…")
        } else {
            tr("导入文件夹")
        })
}

#[allow(clippy::too_many_arguments)]
fn album_wall_page_layer(
    app: &StillApp,
    painted: CoverRect,
    art_top: f32,
    ui_scale: f32,
    pager_centre_x: f32,
    pager_top: f32,
    page: usize,
    wall_pages: usize,
    interactive: bool,
    cx: &mut Context<StillApp>,
) -> Div {
    let total_albums = ALBUMS.len() + app.imported_albums.len();
    let page = page.min(wall_pages.saturating_sub(1));
    let start = page * WALL_PAGE_SIZE;
    let visible = total_albums.saturating_sub(start).min(WALL_PAGE_SIZE);
    let centres = wall_cover_centres(painted, visible, ui_scale);
    let mut layer = div().absolute().left_0().top_0().size_full();
    for (offset, centre_x) in centres.into_iter().enumerate() {
        let album_index = start + offset;
        let entry = if album_index < ALBUMS.len() {
            let spec = &ALBUMS[album_index];
            Some((
                spec.id.to_owned(),
                tr(spec.title).to_owned(),
                spec.members.len(),
                AlbumLaunch::Curated(album_index),
                app.album_covers
                    .get(spec.cover_photo)
                    .and_then(Option::as_ref)
                    .cloned(),
            ))
        } else {
            app.imported_albums
                .get(album_index - ALBUMS.len())
                .map(|imported| {
                    (
                        format!("imported-{}", imported.id),
                        short_album_title(&imported.name),
                        imported.photos.len(),
                        AlbumLaunch::Imported(imported.id),
                        Some(imported.cover.clone()),
                    )
                })
        };
        if let Some((id, title, count, launch, Some(cover))) = entry {
            let Some(print_shadow) = app.album_print_shadow.as_ref().cloned() else {
                continue;
            };
            let frame_border = crate::album_frame::FRAME_BORDER * ui_scale;
            let hovered = interactive && app.album_wall_hovered.as_deref() == Some(id.as_str());
            layer = layer.child(album_artwork(
                id,
                title.clone(),
                count,
                launch,
                cover,
                print_shadow,
                centre_x,
                art_top,
                ui_scale,
                hovered,
                interactive,
                cx,
            ));
            layer = layer.child(album_plaque(
                &title,
                count,
                centre_x,
                frame_border,
                art_top + (ART_HEIGHT + LABEL_GAP) * ui_scale + frame_border,
                ui_scale,
                interactive && app.album_wall_loading,
            ));
        }
    }
    layer.child(album_pager(
        app,
        pager_centre_x,
        pager_top,
        ui_scale,
        page,
        wall_pages,
        PagerScope::Wall,
        interactive,
        cx,
    ))
}

pub(super) fn render_album(
    app: &StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    if let Some(selection) = app.album_salon {
        return render_album_salon(app, window, cx, selection);
    }
    let viewport = window.viewport_size();
    let width = viewport.width.as_f32() as f64;
    let height = viewport.height.as_f32() as f64;
    let layout = layout::soft(width, height, false, false, 1.5);
    let panel = layout.panel;
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let right = panel.right() as f32;
    let bleed = super::shell::CONTENT_BLEED;
    let paint_left = px(-bleed);
    let paint_top = px(-bleed);
    let paint_w = px(panel_w + bleed * 2.0);
    let paint_h = px(panel_h + bleed * 2.0);

    let mut panel_surface = div()
        .absolute()
        .left(px(panel.left as f32))
        .top(px(panel.top as f32))
        .w(px(panel_w))
        .h(px(panel_h))
        .bg(rgb(0x171411));

    if let Some(wall) = app.album_wall.as_ref() {
        // The tracked 2752 x 1536 lossless derivative covers the entire panel.
        // Frames, artwork, labels and shadows remain separate higher-resolution
        // layers. No gallery glaze, top shade or floor vignette is added over
        // the photographic wall.
        panel_surface = panel_surface.child(
            div()
                .absolute()
                .left(paint_left)
                .top(paint_top)
                .w(paint_w)
                .h(paint_h)
                .bg(rgb(0x111315))
                .child(img(wall.clone()).size_full().object_fit(ObjectFit::Cover)),
        );
    } else {
        // If an extremely early click beats the post-first-frame warm-up, keep
        // the album chrome interactive over the established photo blur. There
        // is deliberately no loading message: entry itself is immediate and
        // the native-resolution wall replaces this backdrop as soon as it is
        // ready (normally before a person can reach the navigation control).
        panel_surface = panel_surface
            .child(
                div()
                    .absolute()
                    .left(paint_left)
                    .top(paint_top)
                    .w(paint_w)
                    .h(paint_h)
                    .opacity(0.30)
                    .child(
                        img(app.wall_current.blurred.clone())
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(paint_left)
                    .top(paint_top)
                    .w(paint_w)
                    .h(paint_h)
                    .bg(rgba(0x12100ed6)),
            );
    }

    let mut root = div()
        .id("still-album-root")
        .role(gpui::Role::Application)
        .aria_label(tr("静帧 STILL 相册墙"))
        .track_focus(&app.focus_handle)
        .relative()
        .size_full()
        .text_color(rgb(0xf5efe4))
        .on_scroll(cx.listener(StillApp::on_album_scroll))
        .child(panel_surface)
        // Client-side drag backdrop over the whole panel. Artwork frames are
        // appended later as scroll-transparent occluders, so only empty wall
        // drags the window while wheel paging reaches the album root.
        .child(
            div()
                .id("album-client-drag-surface")
                .absolute()
                .left(px(panel.left as f32))
                .top(px(panel.top as f32))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        );

    let settings_left = right - 22.0 - 147.0;
    let import_width = 124.0;
    let import_left = settings_left - 13.0 - import_width;
    root = root
        .child(
            div()
                .id("album-titlebar-drag")
                .absolute()
                .left(px(panel.left as f32 + 330.0))
                .top(px(panel.top as f32 + 8.0))
                .w(px(
                    (import_left - 12.0 - (panel.left as f32 + 330.0)).max(1.0)
                ))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel.left as f32 + 38.0))
                .top(px(panel.top as f32 + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(super::mode_nav::brand_tabs(
                    super::mode_nav::ModeNavActive::Album,
                    cx,
                )),
        )
        .child(album_import_action(
            app,
            "album-import-folder",
            import_left,
            panel.top as f32 + 18.0,
            cx,
        ))
        .child(
            titlebar_button(
                "album-settings-button",
                Glyph::Settings,
                &app.icons,
                32.0,
                15.0,
            )
            .aria_label(tr("打开设置"))
            .absolute()
            .left(px(settings_left))
            .top(px(panel.top as f32 + 18.0))
            .on_click(cx.listener(StillApp::open_settings_click)),
        );
    let controls_left = settings_left + 39.0;
    for (index, (glyph, label)) in [
        (Glyph::Minus, tr("最小化窗口")),
        (
            if window.is_maximized() {
                Glyph::Restore
            } else {
                Glyph::Maximize
            },
            if window.is_maximized() {
                tr("还原窗口")
            } else {
                tr("最大化窗口")
            },
        ),
        (Glyph::Close, tr("关闭窗口")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut button = titlebar_button(
            SharedString::from(format!("album-window-control-{index}")),
            glyph,
            &app.icons,
            32.0,
            16.0,
        )
        .aria_label(label)
        .absolute()
        .left(px(controls_left + index as f32 * 38.0))
        .top(px(panel.top as f32 + 18.0));
        button = match index {
            0 => button.on_click(cx.listener(StillApp::minimize_click)),
            1 => button.on_click(cx.listener(StillApp::maximize_click)),
            _ => button.on_click(cx.listener(StillApp::close_window_click)),
        };
        root = root.child(button);
    }

    let ui_scale = album_wall_ui_scale(panel_w, panel_h);
    if app.album_wall.is_some() {
        let painted = cover_rect(
            panel.left as f32 - bleed,
            panel.top as f32 - bleed,
            panel_w + bleed * 2.0,
            panel_h + bleed * 2.0,
            ALBUM_WALL_WIDTH as f32,
            ALBUM_WALL_HEIGHT as f32,
        );
        let art_top = painted.top + painted.height * ART_TOP_FRACTION;
        let total_albums = ALBUMS.len() + app.imported_albums.len();
        let wall_pages = album::wall_page_count(total_albums);
        let page = app.album_wall_page.min(wall_pages - 1);
        let pager_centre_x = panel.left as f32 + panel_w * 0.5;
        let pager_top = panel.top as f32 + panel_h - 58.0 * ui_scale;
        let active_layer = album_wall_page_layer(
            app,
            painted,
            art_top,
            ui_scale,
            pager_centre_x,
            pager_top,
            page,
            wall_pages,
            true,
            cx,
        );
        if let Some(transition) = app.album_page_transition.filter(|transition| {
            transition.scope == PagerScope::Wall
                && transition.to_page == page
                && transition.from_page < wall_pages
        }) {
            let outgoing_layer = album_wall_page_layer(
                app,
                painted,
                art_top,
                ui_scale,
                pager_centre_x,
                pager_top,
                transition.from_page,
                wall_pages,
                false,
                cx,
            );
            let exit_sign = transition.direction.exit_sign();
            root = root.child(outgoing_layer.with_animation(
                SharedString::from(format!("album-wall-page-leave-{}", transition.generation)),
                Animation::new(ALBUM_PAGE_MOTION_DURATION).with_easing(ease_in_out),
                move |layer, progress| {
                    let progress = progress.clamp(0.0, 1.0);
                    layer
                        .opacity((1.0 - progress).powi(2))
                        .left(px(exit_sign * ALBUM_PAGE_MOTION_TRAVEL * progress))
                },
            ));
            root = root.child(active_layer.with_animation(
                SharedString::from(format!("album-wall-page-enter-{}", transition.generation)),
                Animation::new(ALBUM_PAGE_MOTION_DURATION).with_easing(ease_in_out),
                move |layer, progress| {
                    let progress = progress.clamp(0.0, 1.0);
                    layer
                        .opacity(progress)
                        .left(px(-exit_sign * ALBUM_PAGE_MOTION_TRAVEL * (1.0 - progress)))
                },
            ));
        } else {
            root = root.child(active_layer);
        }
    } else if let Some(error) = app.album_wall_error.as_deref() {
        root = root.child(
            div()
                .absolute()
                .left(px(panel.left as f32 + panel_w * 0.5 - 170.0))
                .top(px(panel.top as f32 + panel_h * 0.5 - 18.0))
                .w(px(340.0))
                .flex()
                .justify_center()
                .child(
                    div()
                        .rounded_full()
                        .bg(rgba(0x14110fe6))
                        .border_1()
                        .border_color(rgba(0xe6c99b3d))
                        .px(px(18.0))
                        .py(px(9.0))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xffb4a4ff))
                        .child(tfmt("相册墙暂不可用：{error}", &[("error", &error)])),
                ),
        );
    }
    if let Some(notice) = app.notice.as_ref() {
        root = root.child(super::controls::stage_notice_overlay(
            0.0,
            0.0,
            width as f32,
            height as f32,
            notice,
        ));
    }
    if let Some(menu) = super::context_menu::overlay(app, width as f32, height as f32, cx) {
        root = root.child(menu);
    }
    root.into_any_element()
}

fn short_album_title(name: &str) -> String {
    let mut chars = name.chars();
    let prefix: String = chars.by_ref().take(9).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

#[allow(clippy::too_many_arguments)]
fn salon_artwork(
    thumb: Arc<RenderImage>,
    label: String,
    selection: AlbumSelection,
    member_index: usize,
    _selected: bool,
    rect: CoverRect,
    ui_scale: f32,
    frame_scale: f32,
    hovered: bool,
    interactive: bool,
    cx: &mut Context<StillApp>,
) -> impl IntoElement {
    let frame_border = super::album_frame::FRAME_BORDER * frame_scale;
    let outer_left = rect.left - frame_border;
    let outer_top = rect.top - frame_border;
    let outer_width = rect.width + frame_border * 2.0;
    let outer_height = rect.height + frame_border * 2.0;
    let frame_overlay = super::album_frame::overlay(rect.width, rect.height, frame_scale);
    let radius = (1.1 * frame_scale).max(0.6);
    let width_scale = outer_width / ART_WIDTH;
    let contact_scale = ui_scale * width_scale.clamp(0.48, 1.32);
    let layer_prefix = if interactive {
        "album-salon"
    } else {
        "album-salon-out"
    };
    let spring_prefix = if interactive {
        "album-detail"
    } else {
        "album-salon-out"
    };
    let base = div()
        .id(SharedString::from(format!(
            "{layer_prefix}-art-{member_index}-{}",
            rect.left as i32
        )))
        .when(interactive, |element| {
            element
                .role(gpui::Role::Button)
                .aria_label(tfmt("打开照片「{label}」", &[("label", &label)]))
                .block_mouse_except_scroll()
                .cursor_pointer()
                .on_hover(cx.listener(move |this, is_hovered, _window, cx| {
                    this.on_album_detail_hover(member_index, is_hovered, cx)
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_salon_photo(selection, member_index, cx)
                }))
        })
        .rounded(px(radius))
        .bg(rgb(0xe8e3d8))
        .child(
            div()
                .absolute()
                .left(px(frame_border))
                .top(px(frame_border))
                .w(px(rect.width))
                .h(px(rect.height))
                .bg(rgb(0x17120f))
                .child(img(thumb).size_full().object_fit(ObjectFit::Contain)),
        )
        .child(img(frame_overlay).absolute().left_0().top_0().size_full());
    let spring = SpringAnimation::new(ARTWORK_SPRING)
        .to(if hovered && interactive {
            1.0_f32
        } else {
            0.0_f32
        })
        .with_epsilon(ARTWORK_SPRING_EPSILON);
    base.with_spring(
        SharedString::from(format!("{spring_prefix}-spring-{member_index}")),
        spring,
        move |this, amount: f32| {
            let amount = amount.clamp(0.0, 1.0);
            // Hover gives a quiet gallery lift: the complete frame translates
            // upward by 1.2px instead of scaling. Scaling resampled the raster
            // skin and moved its tight shadow into a visible extra outline.
            this.absolute()
                .left(px(outer_left))
                .top(px(outer_top - FRAMED_HOVER_LIFT * amount))
                .w(px(outer_width))
                .h(px(outer_height))
                .shadow(framed_print_shadows(contact_scale, amount))
        },
    )
}

/// The spacing between photographs was already tuned. Each frame protrudes
/// one border on both sides of every artwork, so the planner receives twice
/// that border on top of the original gutter; after scaling, the clear space
/// between two outer frames remains exactly the original gutter.
fn framed_salon_gap(base_gap: f32, frame_border: f32) -> f32 {
    base_gap + frame_border * 2.0
}
fn tracked_latin(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        out.push(ch);
        if ch != ' ' {
            out.push('\u{200a}');
        }
    }
    out
}

const ENGRAVING_CUT: u32 = 0x101315;
const ENGRAVING_LIGHT: u32 = 0xf3ede2;

/// Glyph-shaped recessed lettering for the salon wall. GPUI 0.3 has no text
/// shadow or glyph outline primitive, so the same shaped text is painted in
/// three layers: a cool upper-left cut shadow, a warm lower-right lit lip and
/// the graphite face. The colour layers sit behind the opaque face and only
/// show as narrow edges around the actual glyphs, never as a rectangular box.
#[allow(clippy::too_many_arguments)]
fn engraved_text(
    text: &str,
    font_family: &'static str,
    text_size: f32,
    line_height: f32,
    font_weight: FontWeight,
    face_color: u32,
    depth: f32,
) -> Div {
    let text = SharedString::from(text.to_owned());
    let depth = depth.max(0.0);
    let layer = |color: u32, dx: f32, dy: f32| {
        div()
            .absolute()
            .left(px(dx))
            .top(px(dy))
            .font_family(font_family)
            .text_size(px(text_size))
            .line_height(px(line_height))
            .font_weight(font_weight)
            .text_color(rgba(color))
            .whitespace_nowrap()
            .child(text.clone())
    };
    div()
        .relative()
        .child(layer(
            (ENGRAVING_CUT << 8) | 0x84,
            -depth * 0.58,
            -depth * 0.66,
        ))
        .child(layer(
            (ENGRAVING_LIGHT << 8) | 0x9e,
            depth * 0.64,
            depth * 0.74,
        ))
        .child(
            div()
                .font_family(font_family)
                .text_size(px(text_size))
                .line_height(px(line_height))
                .font_weight(font_weight)
                .text_color(rgba(face_color))
                .whitespace_nowrap()
                .child(text),
        )
}

fn album_editorial(total: usize, left: f32, top: f32, ui_scale: f32) -> Div {
    let (cn, en) = match total {
        1 => (
            tr("一张照片，一次凝视。"),
            "ONE FRAME. ONE QUIET OBSERVATION.",
        ),
        5 => (
            tr("五张照片，五种凝视。"),
            "FIVE VIEWS. FIVE WAYS OF SEEING.",
        ),
        10 => (
            tr("十张照片，十次凝视。"),
            "TEN MOMENTS. TEN ENCOUNTERS WITH LIGHT.",
        ),
        _ => (
            tr("每一张照片，都是一次凝视。"),
            "EVERY FRAME IS AN ENCOUNTER WITH LIGHT.",
        ),
    };
    let display = tracked_latin("EVERYTHING HOLDS LIGHT.");
    let translated = tracked_latin(en);
    // 英文标题的拉丁字形比两个汉字的方头宽得多：为英文单独排一套字号、行距
    // 与换行宽度，保证“All things / in light.”完整落在左侧题记栏内、不压到
    // 右侧照片墙；中文排版保持原样。
    if crate::i18n::is_en() {
        return album_editorial_english(cn, &display, &translated, left, top, ui_scale);
    }
    let title_size = (112.0 * ui_scale).clamp(72.0, 152.0);
    let title_depth = (2.35 * ui_scale).clamp(1.50, 4.00);
    let copy_depth = (0.82 * ui_scale).clamp(0.62, 1.50);
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(356.0 * ui_scale))
        // 01 — a two-line Chinese headline is the only masthead. Removing the
        // old eyebrow, rules and edition mark gives the wall copy the calm,
        // four-level cadence of the reference instead of a dense UI caption.
        .child(div().child(engraved_text(
            tr("万物"),
            "Noto Serif SC",
            title_size,
            title_size * 0.94,
            FontWeight::NORMAL,
            (0x24282a << 8) | 0xf8,
            title_depth,
        )))
        .child(div().child(engraved_text(
            tr("有光。"),
            "Noto Serif SC",
            title_size,
            title_size * 0.94,
            FontWeight::NORMAL,
            (0x24282a << 8) | 0xf8,
            title_depth,
        )))
        // 02 — serif translation hangs directly from the headline.
        .child(div().mt(px(24.0 * ui_scale)).child(engraved_text(
            &display,
            "Noto Serif SC",
            (17.5 * ui_scale).clamp(13.0, 30.0),
            (23.0 * ui_scale).clamp(18.0, 39.0),
            FontWeight::MEDIUM,
            (0x24292b << 8) | 0xf4,
            copy_depth,
        )))
        // 03 — a generous breath separates the display pair from the caption.
        .child(div().mt(px(38.0 * ui_scale)).child(engraved_text(
            cn,
            "Noto Serif SC",
            (20.0 * ui_scale).clamp(15.0, 32.0),
            (28.0 * ui_scale).clamp(21.0, 45.0),
            FontWeight::MEDIUM,
            (0x23282a << 8) | 0xf0,
            copy_depth,
        )))
        // 04 — the smaller English line closes the thought without competing.
        .child(div().mt(px(10.0 * ui_scale)).child(engraved_text(
            &translated,
            "Noto Serif SC",
            (11.0 * ui_scale).clamp(9.0, 18.0),
            (16.0 * ui_scale).clamp(13.0, 26.0),
            FontWeight::MEDIUM,
            (0x282d2f << 8) | 0xe8,
            (0.68 * ui_scale).clamp(0.54, 1.25),
        )))
}

/// 英文题记栏的排版参数（未乘 ui_scale 的设计值，便于测试约束）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct EditorialEnglishMetrics {
    /// 题记栏宽度：必须止于右侧照片场（520）之前，不能与画框相压。
    width: f32,
    /// 英文大标题字号：明显小于中文的 112px，让“All things / in light.”两行
    /// 完整放进题记栏。
    title_size: f32,
    /// 相对中文题记顶端的整体下移量，缩短后的题记块仍与右侧照片视觉居中。
    top_offset: f32,
}

const EDITORIAL_ENGLISH: EditorialEnglishMetrics = EditorialEnglishMetrics {
    width: 372.0,
    title_size: 80.0,
    top_offset: 36.0,
};

/// 英文相册墙的独立题记排版。中文标题是两枚宽高近方形的汉字，112px 仍只占
/// 约 224px；英文“All things / in light.”在同样字号下会宽到五百多像素、伸进
/// 右侧照片区并被画框压住。这里把英文当作一套独立的碑铭版式：约七成字号、
/// 更紧的字距与行距、限定在左侧 372px 题记栏内，并整体下移做视觉居中。
fn album_editorial_english(
    caption: &str,
    display: &str,
    closing: &str,
    left: f32,
    top: f32,
    ui_scale: f32,
) -> Div {
    let metrics = EDITORIAL_ENGLISH;
    let title_size = (metrics.title_size * ui_scale).clamp(52.0, 108.0);
    let title_depth = (1.80 * ui_scale).clamp(1.20, 3.00);
    let copy_depth = (0.82 * ui_scale).clamp(0.62, 1.50);
    div()
        .absolute()
        .left(px(left))
        .top(px(top + metrics.top_offset * ui_scale))
        .w(px(metrics.width * ui_scale))
        .child(div().child(engraved_text(
            tr("万物"),
            "Noto Serif SC",
            title_size,
            title_size * 1.00,
            FontWeight::NORMAL,
            (0x24282a << 8) | 0xf8,
            title_depth,
        )))
        .child(div().child(engraved_text(
            tr("有光。"),
            "Noto Serif SC",
            title_size,
            title_size * 1.00,
            FontWeight::NORMAL,
            (0x24282a << 8) | 0xf8,
            title_depth,
        )))
        .child(div().mt(px(18.0 * ui_scale)).child(engraved_text(
            display,
            "Noto Serif SC",
            (15.0 * ui_scale).clamp(11.0, 22.0),
            (21.0 * ui_scale).clamp(15.0, 30.0),
            FontWeight::MEDIUM,
            (0x24292b << 8) | 0xf4,
            copy_depth,
        )))
        .child(div().mt(px(32.0 * ui_scale)).child(engraved_text(
            caption,
            "Noto Serif SC",
            (18.5 * ui_scale).clamp(14.0, 28.0),
            (26.0 * ui_scale).clamp(20.0, 40.0),
            FontWeight::MEDIUM,
            (0x23282a << 8) | 0xf0,
            copy_depth,
        )))
        .child(div().mt(px(10.0 * ui_scale)).child(engraved_text(
            closing,
            "Noto Serif SC",
            (10.0 * ui_scale).clamp(8.5, 16.0),
            (15.0 * ui_scale).clamp(12.0, 24.0),
            FontWeight::MEDIUM,
            (0x282d2f << 8) | 0xe8,
            (0.68 * ui_scale).clamp(0.54, 1.25),
        )))
}

#[allow(clippy::too_many_arguments)]
fn album_salon_page_layer(
    app: &StillApp,
    members: &[DetailMember],
    selection: AlbumSelection,
    total: usize,
    pages: usize,
    page: usize,
    panel_left: f32,
    panel_w: f32,
    panel_top: f32,
    panel_h: f32,
    ui_scale: f32,
    interactive: bool,
    cx: &mut Context<StillApp>,
) -> Div {
    let page = page.min(pages.saturating_sub(1));
    let (start, shown) = gallery_layout::page_range(total, page);
    let seed = match selection {
        AlbumSelection::Curated(index) => index as u64 + 1,
        AlbumSelection::Imported(id) => id,
    } ^ ((page as u64) << 32);
    let order = gallery_layout::stable_order(shown, seed);
    let aspects: Vec<f32> = (0..shown)
        .map(|offset| {
            let image = &members[start + offset].0;
            let size = image.size(0);
            (size.width.0.max(1) as f32 / size.height.0.max(1) as f32).clamp(0.2, 5.0)
        })
        .collect();
    let gap = DETAIL_PRINT_GUTTER * ui_scale;
    let frame_border = super::album_frame::FRAME_BORDER * ui_scale;
    let plan_gap = framed_salon_gap(gap, frame_border);
    // Fixed right-hand wall field: typography never enters it and the photo
    // cluster never leaks left. Each count/aspect combination changes the
    // number and height of rows, then the whole cluster is optically centred.
    let region_left = panel_left + 520.0 * ui_scale;
    let region_top = panel_top + 150.0 * ui_scale;
    let field_width = 900.0 * ui_scale;
    let field_height = 500.0 * ui_scale;
    let region_center_x = region_left + field_width * 0.5;
    let region_center_y = region_top + field_height * 0.5;
    let mut placements = if shown == 1 {
        let aspect = aspects[0];
        let max_w = 640.0 * ui_scale;
        let max_h = 408.0 * ui_scale;
        let (width, height) = if aspect >= max_w / max_h {
            (max_w, max_w / aspect)
        } else {
            (max_h * aspect, max_h)
        };
        vec![gallery_layout::Placement {
            index: 0,
            x: region_center_x - width * 0.5 - region_left,
            y: region_center_y - height * 0.5 - region_top,
            width,
            height,
            fit: 1.0,
        }]
    } else {
        gallery_layout::plan(&aspects, &order, field_width, plan_gap, field_height)
    };
    let mut layer = div().absolute().left_0().top_0().size_full();
    let offset_x = region_left;
    let offset_y = region_top;
    for placement in placements.drain(..) {
        let (thumb, member_index, label) = &members[start + placement.index];
        let screen = CoverRect {
            left: offset_x + placement.x,
            top: offset_y + placement.y,
            width: placement.width,
            height: placement.height,
        };
        layer = layer.child(salon_artwork(
            thumb.clone(),
            label.clone(),
            selection,
            *member_index,
            true,
            screen,
            ui_scale,
            ui_scale * placement.fit,
            interactive && app.album_detail_hovered == Some(*member_index),
            interactive,
            cx,
        ));
    }
    layer.child(album_pager(
        app,
        panel_left + panel_w * 0.5,
        panel_top + panel_h - 61.0 * ui_scale,
        ui_scale,
        page,
        pages,
        PagerScope::Salon,
        interactive,
        cx,
    ))
}

pub(super) fn render_album_salon(
    app: &StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
    selection: AlbumSelection,
) -> AnyElement {
    let viewport = window.viewport_size();
    let viewport_w = viewport.width.as_f32();
    let viewport_h = viewport.height.as_f32();
    let layout = layout::soft(viewport_w as f64, viewport_h as f64, false, false, 1.5);
    let panel = layout.panel;
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let right = panel.right() as f32;
    let bleed = super::shell::CONTENT_BLEED;
    let ui_scale = album_wall_ui_scale(panel_w, panel_h);

    let (title, members, _local_album): (String, Vec<DetailMember>, bool) = match selection {
        AlbumSelection::Curated(index) => {
            let Some(spec) = ALBUMS.get(index) else {
                return div().size_full().into_any_element();
            };
            let members = spec
                .members
                .iter()
                .enumerate()
                .filter_map(|(member_index, photo_index)| {
                    app.album_covers
                        .get(*photo_index)
                        .and_then(Option::as_ref)
                        .cloned()
                        .map(|image| {
                            (
                                image,
                                member_index,
                                model::photo_title(&model::PHOTOS[*photo_index]).to_string(),
                            )
                        })
                })
                .collect();
            (spec.title.to_owned(), members, false)
        }
        AlbumSelection::Imported(id) => {
            let Some(imported) = app.imported_albums.iter().find(|album| album.id == id) else {
                return div().size_full().into_any_element();
            };
            let members = imported
                .thumbs
                .iter()
                .zip(imported.photos.iter())
                .enumerate()
                .map(|(index, (thumb, photo))| {
                    (
                        thumb.clone(),
                        index,
                        model::photo_title(&photo.spec).to_string(),
                    )
                })
                .collect();
            (short_album_title(&imported.name), members, true)
        }
    };
    if members.is_empty() {
        return div().size_full().into_any_element();
    }
    let total = members.len();
    let pages = salon_page_count(total);
    let page = app.salon_page.min(pages - 1);

    // Shared origin: the hairline information card and every print start on
    // this exact top coordinate. No perspective or decorative offsets.
    let editorial_left = panel.left as f32 + 116.0 * ui_scale;
    let editorial_top = panel.top as f32 + 238.0 * ui_scale;

    let paint_left = px(-bleed);
    let paint_top = px(-bleed);
    let paint_w = px(panel_w + bleed * 2.0);
    let paint_h = px(panel_h + bleed * 2.0);
    let mut panel_surface = div()
        .absolute()
        .left(px(panel.left as f32))
        .top(px(panel.top as f32))
        .w(px(panel_w))
        .h(px(panel_h))
        .bg(rgb(0x171411));
    if let Some(wall) = app.album_wall.as_ref() {
        panel_surface = panel_surface.child(
            div()
                .absolute()
                .left(paint_left)
                .top(paint_top)
                .w(paint_w)
                .h(paint_h)
                .bg(rgb(0x111315))
                .child(img(wall.clone()).size_full().object_fit(ObjectFit::Cover)),
        );
    }

    let mut root = div()
        .id("still-album-salon-root")
        .role(gpui::Role::Application)
        .aria_label(tfmt("静帧 STILL 相册「{title}」详情", &[("title", &title)]))
        .track_focus(&app.focus_handle)
        .relative()
        .size_full()
        .text_color(rgb(0xf5efe4))
        .on_scroll(cx.listener(StillApp::on_album_scroll))
        .child(panel_surface)
        .child(
            div()
                .id("album-salon-drag-surface")
                .absolute()
                .left(px(panel.left as f32))
                .top(px(panel.top as f32))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        );

    let settings_left = right - 22.0 - 147.0;
    let import_width = 124.0;
    let import_left = settings_left - 13.0 - import_width;
    root = root
        .child(
            div()
                .id("album-salon-titlebar-drag")
                .absolute()
                .left(px(panel.left as f32 + 330.0))
                .top(px(panel.top as f32 + 8.0))
                .w(px(
                    (import_left - 12.0 - (panel.left as f32 + 330.0)).max(1.0)
                ))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel.left as f32 + 38.0))
                .top(px(panel.top as f32 + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(super::mode_nav::brand_tabs(
                    super::mode_nav::ModeNavActive::Album,
                    cx,
                )),
        )
        .child(album_import_action(
            app,
            "album-salon-import-folder",
            import_left,
            panel.top as f32 + 18.0,
            cx,
        ))
        .child(
            titlebar_button(
                "album-salon-settings-button",
                Glyph::Settings,
                &app.icons,
                32.0,
                15.0,
            )
            .aria_label(tr("打开设置"))
            .absolute()
            .left(px(settings_left))
            .top(px(panel.top as f32 + 18.0))
            .on_click(cx.listener(StillApp::open_settings_click)),
        );
    let controls_left = settings_left + 39.0;
    for (index, (glyph, label)) in [
        (Glyph::Minus, tr("最小化窗口")),
        (
            if window.is_maximized() {
                Glyph::Restore
            } else {
                Glyph::Maximize
            },
            if window.is_maximized() {
                tr("还原窗口")
            } else {
                tr("最大化窗口")
            },
        ),
        (Glyph::Close, tr("关闭窗口")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut button = titlebar_button(
            SharedString::from(format!("album-salon-window-control-{index}")),
            glyph,
            &app.icons,
            32.0,
            16.0,
        )
        .aria_label(label)
        .absolute()
        .left(px(controls_left + index as f32 * 38.0))
        .top(px(panel.top as f32 + 18.0));
        button = match index {
            0 => button.on_click(cx.listener(StillApp::minimize_click)),
            1 => button.on_click(cx.listener(StillApp::maximize_click)),
            _ => button.on_click(cx.listener(StillApp::close_window_click)),
        };
        root = root.child(button);
    }

    root = root
        .child(
            div()
                .id("album-detail-back")
                .role(gpui::Role::Button)
                .aria_label(tr("返回相册墙"))
                .occlude()
                .cursor_pointer()
                .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
                .absolute()
                .left(px(editorial_left))
                .top(px(panel.top as f32 + 150.0 * ui_scale))
                .size(px(36.0 * ui_scale))
                .rounded_full()
                .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
                .border_1()
                .border_color(rgba(0xffffff21))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(&app.icons, Glyph::ChevronLeft, 17.0 * ui_scale, 0.96))
                .on_click(cx.listener(StillApp::album_salon_back_click)),
        )
        .child(album_editorial(
            total,
            editorial_left,
            editorial_top,
            ui_scale,
        ));

    let bottom_inset = viewport_h - (panel.top + panel.height) as f32;
    root = root.child(
        div()
            .absolute()
            .left(px(panel.left as f32 + 88.0 * ui_scale))
            .bottom(px(bottom_inset + 36.0 * ui_scale))
            .child(engraved_text(
                tr("点选一张照片，查看原始大图"),
                "Noto Sans SC",
                (9.0 * ui_scale).clamp(8.5, 15.0),
                (13.0 * ui_scale).clamp(12.0, 21.0),
                FontWeight::MEDIUM,
                (0x2e3335 << 8) | 0xe0,
                (0.55 * ui_scale).clamp(0.45, 1.05),
            )),
    );
    let active_layer = album_salon_page_layer(
        app,
        &members,
        selection,
        total,
        pages,
        page,
        panel.left as f32,
        panel_w,
        panel.top as f32,
        panel_h,
        ui_scale,
        true,
        cx,
    );
    if let Some(transition) = app.album_page_transition.filter(|transition| {
        transition.scope == PagerScope::Salon
            && transition.to_page == page
            && transition.from_page < pages
    }) {
        let outgoing_layer = album_salon_page_layer(
            app,
            &members,
            selection,
            total,
            pages,
            transition.from_page,
            panel.left as f32,
            panel_w,
            panel.top as f32,
            panel_h,
            ui_scale,
            false,
            cx,
        );
        let exit_sign = transition.direction.exit_sign();
        root = root.child(outgoing_layer.with_animation(
            SharedString::from(format!("album-salon-page-leave-{}", transition.generation)),
            Animation::new(ALBUM_PAGE_MOTION_DURATION).with_easing(ease_in_out),
            move |layer, progress| {
                let progress = progress.clamp(0.0, 1.0);
                layer
                    .opacity((1.0 - progress).powi(2))
                    .left(px(exit_sign * ALBUM_PAGE_MOTION_TRAVEL * progress))
            },
        ));
        root = root.child(active_layer.with_animation(
            SharedString::from(format!("album-salon-page-enter-{}", transition.generation)),
            Animation::new(ALBUM_PAGE_MOTION_DURATION).with_easing(ease_in_out),
            move |layer, progress| {
                let progress = progress.clamp(0.0, 1.0);
                layer
                    .opacity(progress)
                    .left(px(-exit_sign * ALBUM_PAGE_MOTION_TRAVEL * (1.0 - progress)))
            },
        ));
    } else {
        root = root.child(active_layer);
    }
    if let Some(notice) = app.notice.as_ref() {
        root = root.child(super::controls::stage_notice_overlay(
            0.0, 0.0, viewport_w, viewport_h, notice,
        ));
    }
    if let Some(menu) = super::context_menu::overlay(app, viewport_w, viewport_h, cx) {
        root = root.child(menu);
    }
    root.into_any_element()
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_editorial_column_stays_clear_of_the_photo_field() {
        // 中文题记栏左缘 116 与右侧照片场 520 之间只有 404 宽；英文栏必须留白。
        assert!(116.0 + EDITORIAL_ENGLISH.width <= 520.0 - 24.0);
        // 英文大标题字号明显小于中文 112px 的设计值。
        assert!(EDITORIAL_ENGLISH.title_size <= 112.0 * 0.75);
        assert!(EDITORIAL_ENGLISH.title_size >= 64.0);
        assert!(EDITORIAL_ENGLISH.top_offset > 0.0);
    }

    #[test]
    fn wheel_notches_turn_one_page_and_ignore_rapid_spin() {
        let base = Instant::now();
        let mut input = AlbumScrollInput::default();
        let lines = |y| ScrollDelta::Lines(gpui::point(0.0, y));

        assert_eq!(
            input.accept(lines(3.0), TouchPhase::Moved, base),
            Some(AlbumPageTurn::Previous)
        );
        assert_eq!(
            input.accept(
                lines(-3.0),
                TouchPhase::Moved,
                base + Duration::from_millis(80)
            ),
            None
        );
        assert_eq!(
            input.accept(
                lines(-3.0),
                TouchPhase::Moved,
                base + ALBUM_WHEEL_COOLDOWN + Duration::from_millis(1)
            ),
            Some(AlbumPageTurn::Next)
        );
        assert_eq!(
            input.accept(
                ScrollDelta::Lines(gpui::point(3.0, 0.0)),
                TouchPhase::Moved,
                base + ALBUM_WHEEL_COOLDOWN * 2 + Duration::from_millis(2)
            ),
            None
        );
    }

    #[test]
    fn trackpad_gesture_turns_once_and_consumes_its_inertia() {
        let base = Instant::now();
        let mut input = AlbumScrollInput::default();
        let pixels = |y| ScrollDelta::Pixels(gpui::point(gpui::px(0.0), gpui::px(y)));

        assert_eq!(input.accept(pixels(0.0), TouchPhase::Started, base), None);
        assert_eq!(
            input.accept(
                pixels(-24.0),
                TouchPhase::Moved,
                base + Duration::from_millis(8)
            ),
            None
        );
        assert_eq!(
            input.accept(
                pixels(-40.0),
                TouchPhase::Moved,
                base + Duration::from_millis(16)
            ),
            Some(AlbumPageTurn::Next)
        );
        assert_eq!(
            input.accept(
                pixels(-500.0),
                TouchPhase::Moved,
                base + Duration::from_millis(32)
            ),
            None,
            "the remaining inertial movement must stay on the committed page"
        );
        assert_eq!(
            input.accept(
                pixels(0.0),
                TouchPhase::Ended,
                base + Duration::from_millis(600)
            ),
            None
        );
        let next = base + ALBUM_WHEEL_COOLDOWN + Duration::from_millis(300);
        assert_eq!(input.accept(pixels(0.0), TouchPhase::Started, next), None);
        assert_eq!(
            input.accept(
                pixels(64.0),
                TouchPhase::Moved,
                next + Duration::from_millis(8)
            ),
            Some(AlbumPageTurn::Previous)
        );
    }

    #[test]
    fn imported_cover_selection_prefers_a_native_portrait_composition() {
        let photo = |name: &str, width: u32, height: u32| ImportedPhoto {
            path: PathBuf::from(name),
            spec: PhotoSpec {
                width,
                height,
                ..PHOTOS[0].clone()
            },
        };
        let mixed = vec![
            photo("panorama.jpg", 3584, 16130),
            photo("wide.jpg", 3440, 1440),
            photo("portrait.jpg", 4480, 6720),
            photo("square.jpg", 4096, 4096),
        ];
        assert_eq!(best_imported_cover_index(&mixed), 2);

        let wide_only = vec![photo("a.jpg", 3440, 1440), photo("b.jpg", 3440, 1440)];
        assert_eq!(best_imported_cover_index(&wide_only), 0);
    }

    #[test]
    fn gallery_wall_master_stays_4k_and_runtime_decodes_the_tracked_2k_derivative() {
        let master = std::fs::read(album_wall_master_path()).expect("bundled wall master PNG");
        assert_eq!(master.len(), ALBUM_WALL_MASTER_BYTES);
        assert_eq!(&master[..8], b"\x89PNG\r\n\x1a\n");
        let master_width = u32::from_be_bytes(master[16..20].try_into().unwrap());
        let master_height = u32::from_be_bytes(master[20..24].try_into().unwrap());
        assert_eq!(
            (master_width, master_height),
            (ALBUM_WALL_MASTER_WIDTH, ALBUM_WALL_MASTER_HEIGHT)
        );

        let runtime = std::fs::read(album_wall_path()).expect("bundled 2K wall PNG");
        assert_eq!(runtime.len(), ALBUM_WALL_2K_BYTES);
        assert_eq!(&runtime[..8], b"\x89PNG\r\n\x1a\n");
        let width = u32::from_be_bytes(runtime[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(runtime[20..24].try_into().unwrap());
        assert_eq!(
            (width, height),
            (ALBUM_WALL_SOURCE_WIDTH, ALBUM_WALL_SOURCE_HEIGHT)
        );
        assert_eq!((width * 2, height * 2), (master_width, master_height));
        assert_eq!(width * height * 4, 16_908_288);
    }

    #[test]
    fn two_k_wall_and_six_dedicated_covers_decode_at_their_target_resolutions() {
        let assets = decode_album_wall_assets().expect("native gallery assets");
        let wall = assets.wall.size(0);
        assert_eq!(
            (wall.width.0 as u32, wall.height.0 as u32),
            (ALBUM_WALL_WIDTH, ALBUM_WALL_HEIGHT)
        );
        assert_eq!(assets.covers.iter().flatten().count(), 6);
        for index in COVER_PHOTO_INDICES {
            let cover = assets.covers[index].as_ref().expect("dedicated cover");
            let size = cover.size(0);
            assert!(size.width.0 > 0 && size.height.0 > 0);
            assert!(size.width.0 <= ALBUM_COVER_WIDTH as i32);
            assert!(size.height.0 <= ALBUM_COVER_HEIGHT as i32);
            assert!(
                size.width.0 as u32 == ALBUM_COVER_WIDTH
                    || size.height.0 as u32 == ALBUM_COVER_HEIGHT
            );
        }
    }

    #[test]
    fn every_album_points_to_a_decoded_cover_and_real_builtin_members() {
        for spec in &ALBUMS {
            assert!(COVER_PHOTO_INDICES.contains(&spec.cover_photo));
            assert!(!spec.members.is_empty());
            assert!(
                spec.members
                    .iter()
                    .all(|index| *index < model::PHOTOS.len())
            );
        }
        let mut represented = [false; model::PHOTOS.len()];
        for spec in &ALBUMS {
            for member in spec.members {
                represented[*member] = true;
            }
        }
        assert!(represented.into_iter().all(|seen| seen));
    }

    #[test]
    fn cover_geometry_matches_gpu_object_fit_cover() {
        let rect = cover_rect(
            -8.0,
            -8.0,
            1580.0,
            972.0,
            ALBUM_WALL_WIDTH as f32,
            ALBUM_WALL_HEIGHT as f32,
        );
        assert!((rect.height - 972.0).abs() < 0.001);
        assert!(rect.width > 1580.0);
        assert!((rect.left + rect.width * 0.5 - 782.0).abs() < 0.01);
        let mut previous = f32::NEG_INFINITY;
        for centre in LIGHT_CENTRES {
            let x = rect.left + rect.width * centre;
            assert!(x > previous);
            previous = x;
        }
    }

    #[test]
    fn framed_artwork_keeps_two_wide_cast_shadows_in_both_states() {
        for scale in [0.48, 1.0, 1.32] {
            let rest = framed_print_shadows(scale, 0.0);
            assert_eq!(rest.len(), 2);
            assert!(rest.iter().all(|shadow| shadow.offset.y > px(0.0)));
            assert!(rest.iter().all(|shadow| shadow.offset.x >= px(0.0)));
            assert!(rest[0].blur_radius >= px(11.0 * scale));
            assert!(rest[1].blur_radius >= px(24.0 * scale));
            assert!(
                rest.iter()
                    .all(|shadow| shadow.blur_radius > px(2.6 * scale)),
                "framed artwork must not regain the tight perimeter shadow"
            );
            let hover = framed_print_shadows(scale, 1.0);
            assert_eq!(rest.len(), hover.len());
            let mut travelled_farther = false;
            for (rest, hover) in rest.iter().zip(hover.iter()) {
                assert_eq!(rest.offset.x, hover.offset.x);
                assert!(hover.offset.y >= rest.offset.y);
                travelled_farther |= hover.offset.y > rest.offset.y;
                assert_eq!(rest.blur_radius, hover.blur_radius);
                assert_eq!(rest.color, hover.color);
            }
            assert!(travelled_farther);
        }
        assert_eq!(FRAMED_HOVER_LIFT, 1.2);
    }

    #[test]
    fn wall_cover_shadows_restore_dense_cast_and_hover_travel() {
        for scale in [0.68, 1.0, 2.2] {
            let rest = wall_cover_cast_shadows(scale, 0.0);
            assert_eq!(rest.len(), 2);
            assert!(rest.iter().all(|shadow| shadow.offset.y > px(0.0)));
            assert!(rest[1].offset.x > rest[0].offset.x);
            assert!(rest[1].blur_radius > rest[0].blur_radius);
            let hover = wall_cover_cast_shadows(scale, 1.0);
            assert_eq!(rest.len(), hover.len());
            let mut travelled_farther = false;
            for (rest, hover) in rest.iter().zip(hover.iter()) {
                assert_eq!(rest.offset.x, hover.offset.x);
                assert!(hover.offset.y >= rest.offset.y);
                travelled_farther |= hover.offset.y > rest.offset.y;
                assert_eq!(rest.blur_radius, hover.blur_radius);
                assert_eq!(rest.color, hover.color);
            }
            assert!(travelled_farther);
        }
    }

    #[test]
    fn restored_wall_print_shadow_is_centred_and_stretches_downward_only() {
        let shadow = raster_vertical_print_shadow();
        let size = shadow.size(0);
        assert_eq!(
            (size.width.0 as usize, size.height.0 as usize),
            (
                PRINT_SHADOW_WIDTH as usize * PRINT_SHADOW_SCALE,
                PRINT_SHADOW_HEIGHT as usize * PRINT_SHADOW_SCALE
            )
        );
        let bytes = shadow.as_bytes(0).unwrap();
        let stride = size.width.0 as usize;
        let alpha = |logical_x: f32, logical_y: f32| {
            let x = ((logical_x * PRINT_SHADOW_SCALE as f32).floor() as usize)
                .min(stride.saturating_sub(1));
            let y = ((logical_y * PRINT_SHADOW_SCALE as f32).floor() as usize)
                .min(size.height.0 as usize - 1);
            bytes[(y * stride + x) * 4 + 3]
        };
        let centre = PRINT_SHADOW_WIDTH * 0.5;
        let upper = alpha(centre, 40.0);
        let middle = alpha(centre, 180.0);
        let bottom = alpha(centre, ART_HEIGHT - 0.25);
        assert!(
            upper < middle && middle < bottom,
            "inside gradient deepens downward"
        );
        let near_tail = alpha(centre, ART_HEIGHT + 4.0);
        let mid_tail = alpha(centre, ART_HEIGHT + 36.0);
        let far_tail = alpha(centre, ART_HEIGHT + 82.0);
        let long_tail = alpha(centre, ART_HEIGHT + 128.0);
        let deep_tail = alpha(centre, ART_HEIGHT + 180.0);
        let end_tail = alpha(centre, ART_HEIGHT + PRINT_SHADOW_TAIL - 0.25);
        assert!(
            bottom > near_tail,
            "gradient starts fading below the cover edge"
        );
        assert!(
            near_tail > mid_tail
                && mid_tail > far_tail
                && far_tail > long_tail
                && long_tail > deep_tail
                && deep_tail > end_tail
        );
        assert!(mid_tail >= 90, "near tail remains visibly dark");
        assert!(far_tail >= 40, "shadow stays visible far below the cover");
        assert!(long_tail > 0, "soft tail reaches well past 100px");
        assert!(
            deep_tail >= 8,
            "long gradient remains perceptible near its end"
        );
        assert_eq!(end_tail, 0, "tail fades completely before texture boundary");
        assert_eq!(alpha(0.0, 200.0), 0, "left feather reaches transparent");
        assert_eq!(alpha(PRINT_SHADOW_WIDTH - 1.0, 200.0), 0);
    }

    #[test]
    fn wall_cover_frames_center_each_count_with_one_uniform_gap() {
        let reference = cover_rect(
            40.0,
            57.0,
            1536.0,
            930.0,
            ALBUM_WALL_WIDTH as f32,
            ALBUM_WALL_HEIGHT as f32,
        );
        for ui_scale in [0.68, 0.8, 0.956, 1.0, 1.408, 2.2] {
            // Scale the drawn backdrop with the UI as it does across real
            // window sizes, so every sampled layout starts with real gaps.
            let growth = ui_scale / 0.956;
            let painted = CoverRect {
                width: reference.width * growth,
                height: reference.height * growth,
                ..reference
            };
            let border = crate::album_frame::FRAME_BORDER * ui_scale;
            let art_width = ART_WIDTH * ui_scale;
            let outer_width = art_width + border * 2.0;
            let expected_gap = WALL_COVER_CLEAR_GAP * ui_scale;
            let expected_centre = painted.left + painted.width * LIGHT_CENTRES[2];
            for visible in 1..=5 {
                let framed_centres = wall_cover_centres(painted, visible, ui_scale);
                assert_eq!(framed_centres.len(), visible);
                let group_left = framed_centres[0] - outer_width * 0.5;
                let group_right = framed_centres[visible - 1] + outer_width * 0.5;
                assert!(
                    ((group_left + group_right) * 0.5 - expected_centre).abs() < 0.002,
                    "visible={visible} at scale={ui_scale} must stay centred"
                );
                for pair in 0..visible - 1 {
                    let outer_gap = framed_centres[pair + 1] - framed_centres[pair] - outer_width;
                    assert!(
                        (outer_gap - expected_gap).abs() < 0.002,
                        "visible={visible} pair={pair} gap={outer_gap} expected={expected_gap}"
                    );
                }
            }
        }
    }

    #[test]
    fn wall_cover_frames_fit_inside_the_panel_at_common_viewports() {
        for (viewport_w, viewport_h) in [
            (1024.0, 720.0),
            (1280.0, 800.0),
            (1366.0, 768.0),
            (1600.0, 1000.0),
            (1616.0, 1008.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (3840.0, 2160.0),
        ] {
            let panel = layout::soft(viewport_w, viewport_h, false, false, 1.5).panel;
            let panel_w = panel.width as f32;
            let panel_h = panel.height as f32;
            let bleed = super::shell::CONTENT_BLEED;
            let painted = cover_rect(
                panel.left as f32 - bleed,
                panel.top as f32 - bleed,
                panel_w + bleed * 2.0,
                panel_h + bleed * 2.0,
                ALBUM_WALL_WIDTH as f32,
                ALBUM_WALL_HEIGHT as f32,
            );
            let ui_scale = album_wall_ui_scale(panel_w, panel_h);
            let border = crate::album_frame::FRAME_BORDER * ui_scale;
            let outer_width = ART_WIDTH * ui_scale + border * 2.0;
            let outer_height = ART_HEIGHT * ui_scale + border * 2.0;
            let art_top = painted.top + painted.height * ART_TOP_FRACTION;
            let centres = wall_cover_centres(painted, 5, ui_scale);
            for centre_x in centres {
                let outer_left = centre_x - outer_width * 0.5;
                let outer_right = centre_x + outer_width * 0.5;
                let outer_top = art_top - border;
                let outer_bottom = outer_top + outer_height;
                assert!(outer_left >= panel.left as f32 + 12.0);
                assert!(outer_right <= panel.right() as f32 - 12.0);
                assert!(outer_top >= panel.top as f32);
                let plaque_top = art_top + (ART_HEIGHT + LABEL_GAP) * ui_scale + border;
                assert!(
                    plaque_top - outer_bottom >= LABEL_GAP * ui_scale - 0.002,
                    "the frame must not crowd its museum plaque"
                );
            }
        }
    }

    #[test]
    fn opened_album_uses_balanced_adaptive_pages() {
        assert_eq!(salon_page_count(0), 1);
        assert_eq!(salon_page_count(1), 1);
        assert_eq!(salon_page_count(5), 1);
        assert_eq!(salon_page_count(6), 1);
        assert_eq!(salon_page_count(30), 2);
        assert_eq!(salon_page_count(31), 3);
    }

    #[test]
    fn bulk_import_worker_pool_is_bounded_and_deterministic() {
        assert_eq!(import_worker_count(500, 16), 8);
        assert_eq!(import_worker_count(500, 8), 6);
        assert_eq!(import_worker_count(500, 2), 2);
        assert_eq!(import_worker_count(500, 1), 1);
        assert_eq!(import_worker_count(3, 16), 3);
        assert_eq!(import_worker_count(1, 16), 1);
    }

    #[test]
    fn framed_salon_adds_both_frame_borders_but_keeps_the_original_gutter() {
        let base_gap = DETAIL_PRINT_GUTTER;
        let border = crate::album_frame::FRAME_BORDER;
        let plan = gallery_layout::plan(
            &[1.5, 1.5],
            &[0, 1],
            360.0,
            framed_salon_gap(base_gap, border),
            100.0,
        );
        assert_eq!(plan.len(), 2);
        assert!(plan[0].fit < 0.999, "test must exercise scaled layouts");
        let (left, right) = if plan[0].x < plan[1].x {
            (&plan[0], &plan[1])
        } else {
            (&plan[1], &plan[0])
        };
        let scaled_border = border * left.fit;
        let outer_left = left.x - scaled_border;
        let outer_right = right.x + right.width + scaled_border;
        let clear_between_frames = right.x - scaled_border - (left.x + left.width + scaled_border);
        assert!(outer_left < left.x && outer_right > right.x + right.width);
        assert!(
            (clear_between_frames - base_gap * left.fit).abs() < 0.001,
            "outer frames keep {:.3}px of clear wall, expected {:.3}px",
            clear_between_frames,
            base_gap * left.fit
        );
    }

    #[test]
    fn imported_folder_recurses_decodes_images_and_counts_invalid_files() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "still-album-import-test-{}-{stamp}",
            std::process::id()
        ));
        let nested = root.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/photos");
        std::fs::copy(assets.join("forest.jpg"), root.join("01-forest.jpg")).unwrap();
        std::fs::copy(
            assets.join("mountain-lake.jpg"),
            nested.join("02-mountain-lake.jpg"),
        )
        .unwrap();
        std::fs::write(root.join("broken.jpg"), b"not an image").unwrap();
        std::fs::write(root.join("notes.txt"), b"ignored").unwrap();

        let imported = load_imported_folder(&root, 77).expect("imported folder album");
        assert_eq!(imported.id, 77);
        assert_eq!(imported.name, root.file_name().unwrap().to_string_lossy());
        assert_eq!(imported.photos.len(), 2);
        assert_eq!(imported.thumbs.len(), 2);
        assert_eq!(imported.skipped, 1);
        let names: Vec<_> = imported
            .photos
            .iter()
            .map(|photo| photo.spec.file.as_ref())
            .collect();
        assert_eq!(names, vec!["01-forest.jpg", "02-mountain-lake.jpg"]);
        assert!(!imported.cover.as_bytes(0).unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
