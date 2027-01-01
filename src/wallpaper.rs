//! Curated wallpaper library.
//!
//! The gallery is split first by screen (desktop or phone) and then by source
//! (the current curated collection or the online shelf). Desktop previews are
//! calm 16:9 panoramas; phone previews use the tall clean portrait texture.
//! Titles live below the pictures, so the gallery raster never carries a
//! reading scrim. The original editorial cover-flow remains the detail view.
//!
//! The page itself paints no background colour: the final D3D11 presentation
//! pass evaluates the exhibition `Surface` wall material underneath it.

use crate::i18n::{tfmt, tr};
use crate::qiniu;
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, Div, FontWeight, RenderImage, Role,
    SharedString, SpringAnimation, SpringConfig, Stateful, Window, WindowControlArea, div,
    ease_out_quint, img, linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba,
};
use rayon::prelude::*;

use super::controls::{
    ControlIcons, EXHIBITION_ACCENT, EXHIBITION_INK, EXHIBITION_MUTED, Glyph,
    TITLEBAR_CONTROL_HOVER_FILL, TITLEBAR_CONTROL_IDLE_FILL, round_button, titlebar_button,
};
use super::{StillApp, decode_photo, layout, trace};
use crate::theme::with_alpha;

pub(super) const WALLPAPER_COUNT: usize = 4;
pub(super) const WALLPAPER_DESKTOP_PAGE_SIZE: usize = 6;
pub(super) const WALLPAPER_PHONE_PAGE_SIZE: usize = 4;
const WALLPAPER_DETAIL_LAYOUT_CARDS: usize = 4;
pub(super) const WALLPAPER_CARD_RADIUS: f32 = 26.0;
const WALLPAPER_LIBRARY_VERSION: &str = "1";
const WALLPAPER_CARD_CACHE_VERSION: &str = "v5";
const WALLPAPER_CATALOG_NAME: &str = "catalog-v1.txt";
const WALLPAPER_ORIGINALS_DIR: &str = "originals";
const MAX_UPLOADED_WALLPAPERS: usize = 64;
/// Clean 16:9 desktop gallery texture. It is displayed at `400 × 225` in the
/// wide window, so two texture pixels cover one logical pixel at 200% scaling.
const WALLPAPER_GALLERY_TEXTURE_WIDTH: u32 = 800;
const WALLPAPER_GALLERY_TEXTURE_HEIGHT: u32 = 450;
/// 21:9 desktop alternate. 1008 and 432 are exact 48-pixel multiples of 21:9.
const WALLPAPER_ULTRAWIDE_TEXTURE_WIDTH: u32 = 1008;
const WALLPAPER_ULTRAWIDE_TEXTURE_HEIGHT: u32 = 432;
/// Portrait detail texture, also used by phone gallery cards. Keeping one
/// portrait cache means phone browsing adds no duplicate frame memory.
pub(super) const WALLPAPER_CARD_TEXTURE_WIDTH: u32 = 496;
pub(super) const WALLPAPER_CARD_TEXTURE_HEIGHT: u32 = 952;
const WALLPAPER_SOURCE_DECODE_WIDTH: u32 = 2400;
const WALLPAPER_SOURCE_DECODE_HEIGHT: u32 = 1600;
const WALLPAPER_HOVER_SPRING: SpringConfig = SpringConfig::new(720.0, 42.0, 1.0);
const WALLPAPER_HOVER_EPSILON: f32 = 0.004;
const WALLPAPER_HOVER_SCALE: f32 = 0.009;
const WALLPAPER_HOVER_LIFT: f32 = 4.0;
const WALLPAPER_DESKTOP_TITLE_SIZE: f32 = 11.0;
const WALLPAPER_DESKTOP_COMPACT_TITLE_SIZE: f32 = 10.0;
const WALLPAPER_PHONE_TITLE_SIZE: f32 = 16.0 * 2.0 / 3.0;
const WALLPAPER_PAGE_MOTION_DURATION: Duration = crate::motion::GALLERY_PAGE_TURN;
const WALLPAPER_PAGE_MOTION_TRAVEL: f32 = 28.0;
const WALLPAPER_DETAIL_MOTION_DURATION: Duration = crate::motion::PAGE_TURN;
const WALLPAPER_DETAIL_MOTION_TRAVEL: f32 = 32.0;
const WALLPAPER_DOWNLOAD_BUTTON_SIZE: f32 = 42.0;
const WALLPAPER_DOWNLOAD_BUTTON_GAP: f32 = 22.0;
const WALLPAPER_DETAIL_WIDTH: f32 = 233.0;
const WALLPAPER_DETAIL_TITLE_SIZE: f32 = 100.0 / 3.0;
const WALLPAPER_DETAIL_TITLE_LINE_HEIGHT: f32 = 40.0;
const WALLPAPER_DETAIL_LAYOUT_SCALE: f32 = WALLPAPER_DETAIL_WIDTH / 320.0;
const WALLPAPER_DETAIL_SCALES: [f32; 4] = [1.0, 0.82, 0.70, 0.58];
const WALLPAPER_DETAIL_OFFSETS: [f32; 4] = [0.0, 236.0, 410.0, 555.0];
const WALLPAPER_DETAIL_OPACITY: [f32; 4] = [1.0, 0.80, 0.62, 0.46];
const WALLPAPER_DETAIL_ORDER: [(usize, i32); 7] =
    [(3, -3), (3, 3), (2, -2), (2, 2), (1, -1), (1, 1), (0, 0)];

#[derive(Clone, Copy)]
struct WallpaperSpec {
    /// Asset in `assets/photos`; the same built-in photograph supplies the
    /// full-resolution portrait crop while the wallpaper gallery warms.
    pub(super) file: &'static str,
    pub(super) title: &'static str,
    pub(super) caption: &'static str,
    pub(super) phone: bool,
}

const WALLPAPERS: [WallpaperSpec; WALLPAPER_COUNT] = [
    WallpaperSpec {
        file: "mountain-lake.jpg",
        title: "雾还没醒",
        caption: "雾气贴着湖面，木屋还亮着一盏灯。",
        phone: true,
    },
    WallpaperSpec {
        file: "ocean.jpg",
        title: "潮汐之间",
        caption: "缓慢的潮水，把一天的光慢慢带走。",
        phone: true,
    },
    WallpaperSpec {
        file: "forest.jpg",
        title: "走入绿色",
        caption: "阳光穿过林梢，在脚下留下细碎的光。",
        phone: true,
    },
    WallpaperSpec {
        file: "architecture2.jpg",
        title: "光的形状",
        caption: "玻璃和线条，把天空切成安静的几何。",
        phone: true,
    },
];

const CURATED_FRAME_LABELS: [&str; WALLPAPER_COUNT] = [
    "FRAME 01 · LAKE",
    "FRAME 02 · COAST",
    "FRAME 03 · FOREST",
    "FRAME 04 · FORMS",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WallpaperDevice {
    Desktop,
    Phone,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WallpaperSource {
    Curated,
    Online,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum WallpaperRatio {
    Wide16x9,
    Ultra21x9,
}

impl WallpaperDevice {
    pub(super) fn page_size(self) -> usize {
        match self {
            Self::Desktop => WALLPAPER_DESKTOP_PAGE_SIZE,
            Self::Phone => WALLPAPER_PHONE_PAGE_SIZE,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Desktop => tr("电脑端 · 16:9"),
            Self::Phone => tr("手机端 · 9:19.5"),
        }
    }
}

impl WallpaperRatio {
    pub(super) fn aspect_ratio(self) -> f32 {
        match self {
            Self::Wide16x9 => 16.0 / 9.0,
            Self::Ultra21x9 => 21.0 / 9.0,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Wide16x9 => "16:9",
            Self::Ultra21x9 => "21:9",
        }
    }
}

/// Global entry indices for the selected shelf. Online data is not silently
/// replaced with curated local entries: with no API results the shelf is
/// genuinely empty and the renderer shows an explicit waiting state.
pub(super) fn visible_wallpaper_indices(app: &StillApp) -> Vec<usize> {
    wallpaper_indices_for(&app.wallpapers, app.wallpaper_device, app.wallpaper_source)
}

fn wallpaper_indices_for(
    entries: &[WallpaperEntry],
    device: WallpaperDevice,
    source: WallpaperSource,
) -> Vec<usize> {
    if source != WallpaperSource::Curated {
        return Vec::new();
    }
    entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| match device {
            WallpaperDevice::Desktop => Some(index),
            WallpaperDevice::Phone => entry.phone_available.then_some(index),
        })
        .collect()
}

#[derive(Clone, Debug)]
pub(super) struct WallpaperEntry {
    pub(super) title: String,
    pub(super) caption: String,
    original_path: PathBuf,
    original_name: String,
    gallery_cache_path: PathBuf,
    ultrawide_cache_path: PathBuf,
    detail_cache_path: PathBuf,
    phone_available: bool,
}

#[derive(Clone)]
pub(super) struct WallpaperFrame {
    pub(super) gallery: Arc<RenderImage>,
    pub(super) ultrawide: Arc<RenderImage>,
    pub(super) detail: Arc<RenderImage>,
}

#[derive(Clone, Debug)]
struct UploadedWallpaper {
    id: u64,
    original_name: String,
    stored_name: String,
}

/// Developer-curated wallpapers persisted beside STILL's other versioned data.
/// The catalog is metadata only; each uploaded original is copied byte-for-byte
/// into STILL's own originals directory and later download operations copy that
/// managed original to a directory explicitly chosen by the user.
#[derive(Clone, Debug)]
pub(super) struct WallpaperLibrary {
    root: PathBuf,
    uploads: Vec<UploadedWallpaper>,
    next_id: u64,
}

#[derive(Default)]
pub(super) struct WallpaperImportReport {
    pub(super) frames: Vec<WallpaperFrame>,
    pub(super) skipped: Vec<(String, String)>,
}

fn library_root() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("STILL_WALLPAPER_LIBRARY_DIR")
        && !override_dir.is_empty()
    {
        return PathBuf::from(override_dir);
    }
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
        .join("STILL")
        .join("wallpapers-v1")
}

fn encode_hex(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(value: &str) -> Result<String, String> {
    if !value.len().is_multiple_of(2) {
        return Err(tr("十六进制字段长度为奇数").to_owned());
    }
    fn nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    let mut decoded = Vec::with_capacity(value.len() / 2);
    for pair in value.as_bytes().as_chunks::<2>().0 {
        let high = nibble(pair[0]).ok_or_else(|| tr("十六进制字段含非法字符").to_owned())?;
        let low = nibble(pair[1]).ok_or_else(|| tr("十六进制字段含非法字符").to_owned())?;
        decoded.push((high << 4) | low);
    }
    String::from_utf8(decoded).map_err(|_| tr("十六进制字段不是 UTF-8").to_owned())
}

fn wallpaper_title(original_name: &str) -> String {
    let stem = Path::new(original_name)
        .file_stem()
        .map(|stem| stem.to_string_lossy())
        .unwrap_or_default();
    let cleaned: String = stem.chars().filter(|ch| !ch.is_control()).collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return tr("未命名壁纸").to_owned();
    }
    let mut title: String = cleaned.chars().take(16).collect();
    if cleaned.chars().count() > 16 {
        title.push('…');
    }
    title
}

impl WallpaperLibrary {
    fn empty_at(root: PathBuf) -> Self {
        Self {
            root,
            uploads: Vec::new(),
            next_id: 1,
        }
    }

    fn upload_entry(&self, upload: &UploadedWallpaper) -> WallpaperEntry {
        WallpaperEntry {
            title: wallpaper_title(&upload.original_name),
            caption: tr("本地收录 · 开发者上传").to_owned(),
            original_path: self
                .root
                .join(WALLPAPER_ORIGINALS_DIR)
                .join(&upload.stored_name),
            original_name: upload.original_name.clone(),
            gallery_cache_path: self.root.join("cache").join(format!(
                "card-{WALLPAPER_CARD_CACHE_VERSION}-upload-{:08}.bgra",
                upload.id
            )),
            ultrawide_cache_path: self.root.join("cache").join(format!(
                "card-{WALLPAPER_CARD_CACHE_VERSION}-upload-{:08}-ultra.bgra",
                upload.id
            )),
            detail_cache_path: self.root.join("cache").join(format!(
                "card-{WALLPAPER_CARD_CACHE_VERSION}-upload-{:08}-detail.bgra",
                upload.id
            )),
            // Uploads predate device targeting, so keep them reachable from
            // both shelves until the developer library grows explicit tags.
            phone_available: true,
        }
    }

    fn load_from(root: PathBuf) -> Self {
        let catalog = root.join(WALLPAPER_CATALOG_NAME);
        let text = match fs::read_to_string(&catalog) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                trace("wallpaper_library_loaded uploads=0 found=false");
                return Self::empty_at(root);
            }
            Err(error) => {
                trace(&format!("wallpaper_library_invalid error={error}"));
                return Self::empty_at(root);
            }
        };
        match Self::parse_catalog(&root, &text) {
            Ok(library) => {
                trace(&format!(
                    "wallpaper_library_loaded uploads={} found=true",
                    library.uploads.len()
                ));
                library
            }
            Err(error) => {
                trace(&format!("wallpaper_library_invalid error={error}"));
                Self::empty_at(root)
            }
        }
    }

    fn parse_catalog(root: &Path, text: &str) -> Result<Self, String> {
        let mut version = None;
        let mut next_id = 1u64;
        let mut uploads = Vec::new();
        let mut seen = HashSet::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            if let Some(value) = line.strip_prefix("version=") {
                version = Some(value.to_owned());
            } else if let Some(value) = line.strip_prefix("next_id=") {
                next_id = value
                    .parse::<u64>()
                    .map_err(|_| tr("next_id 非法").to_owned())?
                    .max(1);
            } else if let Some(value) = line.strip_prefix("wallpaper=") {
                let mut fields = value.split('\t');
                let id = fields
                    .next()
                    .ok_or_else(|| tr("壁纸记录缺少 id").to_owned())?
                    .parse::<u64>()
                    .map_err(|_| tr("壁纸 id 非法").to_owned())?;
                let stored_name = fields
                    .next()
                    .ok_or_else(|| tr("壁纸记录缺少存储名").to_owned())?;
                let original_name = decode_hex(
                    fields
                        .next()
                        .ok_or_else(|| tr("壁纸记录缺少原文件名").to_owned())?,
                )?;
                if fields.next().is_some() {
                    return Err(tr("壁纸记录字段过多").to_owned());
                }
                if id == 0
                    || !seen.insert(id)
                    || stored_name.is_empty()
                    || stored_name.contains(['/', '\\'])
                    || original_name.is_empty()
                {
                    return Err(tr("壁纸记录 id 或文件名非法").to_owned());
                }
                let original_path = root.join(WALLPAPER_ORIGINALS_DIR).join(stored_name);
                if !original_path.is_file() {
                    trace(&format!(
                        "wallpaper_library_skip id={id} reason=missing_original"
                    ));
                    continue;
                }
                next_id = next_id.max(id.saturating_add(1));
                uploads.push(UploadedWallpaper {
                    id,
                    original_name,
                    stored_name: stored_name.to_owned(),
                });
            } else {
                return Err(tr("清单包含未知字段").to_owned());
            }
        }
        if version.as_deref() != Some(WALLPAPER_LIBRARY_VERSION) {
            return Err(tr("壁纸清单版本不受支持").to_owned());
        }
        if uploads.len() > MAX_UPLOADED_WALLPAPERS {
            return Err(tr("上传壁纸数量超过上限").to_owned());
        }
        Ok(Self {
            root: root.to_path_buf(),
            uploads,
            next_id,
        })
    }

    fn catalog_text(&self) -> String {
        let mut text = format!(
            "version={WALLPAPER_LIBRARY_VERSION}\nnext_id={}\n",
            self.next_id
        );
        for upload in &self.uploads {
            text.push_str(&format!(
                "wallpaper={}\t{}\t{}\n",
                upload.id,
                upload.stored_name,
                encode_hex(&upload.original_name)
            ));
        }
        text
    }

    fn save_catalog(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|error| tfmt("无法创建壁纸库目录：{error}", &[("error", &error)]))?;
        let path = self.root.join(WALLPAPER_CATALOG_NAME);
        let temporary = self.root.join(format!("{WALLPAPER_CATALOG_NAME}.tmp"));
        let write_result = (|| -> Result<(), String> {
            let mut output = fs::File::create(&temporary)
                .map_err(|error| tfmt("无法创建壁纸清单临时文件：{error}", &[("error", &error)]))?;
            output
                .write_all(self.catalog_text().as_bytes())
                .and_then(|_| output.sync_all())
                .map_err(|error| tfmt("无法写入壁纸清单：{error}", &[("error", &error)]))
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        fs::rename(&temporary, &path).map_err(|error| {
            let _ = fs::remove_file(&temporary);
            tfmt("无法提交壁纸清单：{error}", &[("error", &error)])
        })
    }

    fn import_one(&mut self, source: &Path) -> Result<(WallpaperFrame, WallpaperEntry), String> {
        if self.uploads.len() >= MAX_UPLOADED_WALLPAPERS {
            return Err(tfmt(
                "开发者壁纸库最多保存 {MAX_UPLOADED_WALLPAPERS} 张",
                &[("MAX_UPLOADED_WALLPAPERS", &MAX_UPLOADED_WALLPAPERS)],
            ));
        }
        let original_name = source
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| tr("文件名不是有效的 Unicode 文本").to_owned())?
            .to_owned();
        let extension = Path::new(&original_name)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|extension| {
                (1..=10).contains(&extension.len())
                    && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
            })
            .ok_or_else(|| tr("文件扩展名不受支持").to_owned())?;

        // Decode before touching the managed store. This both validates the
        // actual content and produces the exact rounded preview uploaded into
        // the gallery, while the original is copied unchanged below.
        let frame = decode_wallpaper_original(source)?;
        let originals = self.root.join(WALLPAPER_ORIGINALS_DIR);
        fs::create_dir_all(&originals)
            .map_err(|error| tfmt("无法创建壁纸原图目录：{error}", &[("error", &error)]))?;
        let mut id = self.next_id.max(1);
        let stored_name = loop {
            let stored_name = format!("{id:08}.{extension}");
            if !originals.join(&stored_name).exists() {
                break stored_name;
            }
            id = id.saturating_add(1);
        };
        let target = originals.join(&stored_name);
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|error| tfmt("无法创建壁纸原图文件：{error}", &[("error", &error)]))?;
        let copy_result = fs::File::open(source)
            .and_then(|mut input| io::copy(&mut input, &mut output))
            .and_then(|_| output.sync_all());
        if let Err(error) = copy_result {
            drop(output);
            let _ = fs::remove_file(&target);
            return Err(tfmt("复制壁纸原图失败：{error}", &[("error", &error)]));
        }
        let previous_next_id = self.next_id;
        let upload = UploadedWallpaper {
            id,
            original_name,
            stored_name,
        };
        let entry = self.upload_entry(&upload);
        self.uploads.push(upload);
        self.next_id = id.saturating_add(1);
        if let Err(error) = self.save_catalog() {
            self.uploads.pop();
            self.next_id = previous_next_id;
            let _ = fs::remove_file(&target);
            return Err(error);
        }
        if let Err(error) =
            super::library::write_cached_image(&entry.gallery_cache_path, &frame.gallery)
        {
            trace(&format!(
                "wallpaper_frame_cache_write_failed id={id} kind=gallery error={error}"
            ));
        }
        if let Err(error) =
            super::library::write_cached_image(&entry.ultrawide_cache_path, &frame.ultrawide)
        {
            trace(&format!(
                "wallpaper_frame_cache_write_failed id={id} kind=ultrawide error={error}"
            ));
        }
        if let Err(error) =
            super::library::write_cached_image(&entry.detail_cache_path, &frame.detail)
        {
            trace(&format!(
                "wallpaper_frame_cache_write_failed id={id} kind=detail error={error}"
            ));
        }
        Ok((frame, entry))
    }

    pub(super) fn import_paths(&mut self, paths: &[PathBuf]) -> WallpaperImportReport {
        let mut report = WallpaperImportReport::default();
        for path in paths {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            match self.import_one(path) {
                Ok((frame, _entry)) => {
                    trace(&format!(
                        "wallpaper_upload_item_ok source={} stored={:08}.{}",
                        path.display(),
                        self.next_id.saturating_sub(1),
                        Path::new(&self.uploads.last().expect("upload pushed").stored_name)
                            .extension()
                            .and_then(|extension| extension.to_str())
                            .unwrap_or("?")
                    ));
                    report.frames.push(frame);
                }
                Err(error) => {
                    trace(&format!(
                        "wallpaper_upload_item_skip source={} error={error}",
                        path.display()
                    ));
                    report.skipped.push((name, error));
                }
            }
        }
        trace(&format!(
            "wallpaper_upload_batch imported={} skipped={}",
            report.frames.len(),
            report.skipped.len()
        ));
        report
    }

    pub(super) fn entries(&self) -> Vec<WallpaperEntry> {
        WALLPAPERS
            .iter()
            .enumerate()
            .map(|(index, spec)| WallpaperEntry {
                title: tr(spec.title).to_owned(),
                caption: tr(spec.caption).to_owned(),
                original_path: super::photo_path(spec.file),
                original_name: spec.file.to_owned(),
                gallery_cache_path: self.root.join("cache").join(format!(
                    "card-{WALLPAPER_CARD_CACHE_VERSION}-builtin-{index:02}.bgra"
                )),
                ultrawide_cache_path: self.root.join("cache").join(format!(
                    "card-{WALLPAPER_CARD_CACHE_VERSION}-builtin-{index:02}-ultra.bgra"
                )),
                detail_cache_path: self.root.join("cache").join(format!(
                    "card-{WALLPAPER_CARD_CACHE_VERSION}-builtin-{index:02}-detail.bgra"
                )),
                phone_available: spec.phone,
            })
            .chain(self.uploads.iter().map(|upload| self.upload_entry(upload)))
            .collect()
    }

    fn discard_old_card_cache_versions(&self) {
        let current_prefix = format!("card-{WALLPAPER_CARD_CACHE_VERSION}-");
        let Ok(entries) = fs::read_dir(self.root.join("cache")) else {
            return;
        };
        let mut removed = 0usize;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.starts_with("card-v")
                && name.ends_with(".bgra")
                && !name.starts_with(&current_prefix)
                && entry.file_type().is_ok_and(|kind| kind.is_file())
                && fs::remove_file(entry.path()).is_ok()
            {
                removed += 1;
            }
        }
        if removed > 0 {
            trace(&format!("wallpaper_old_card_cache_removed count={removed}"));
        }
    }
}

pub(super) fn load_wallpaper_library() -> WallpaperLibrary {
    let library = WallpaperLibrary::load_from(library_root());
    library.discard_old_card_cache_versions();
    library
}

pub(super) fn developer_mode_enabled() -> bool {
    std::env::var_os("STILL_DEVELOPER_MODE")
        .and_then(|value| value.into_string().ok())
        .is_some_and(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true"))
}

pub(super) fn copy_wallpaper_to_directory(
    entry: &WallpaperEntry,
    directory: &Path,
) -> Result<PathBuf, String> {
    let source = &entry.original_path;
    fs::create_dir_all(directory)
        .map_err(|error| tfmt("无法创建壁纸下载目录：{error}", &[("error", &error)]))?;
    let stem = Path::new(&entry.original_name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("wallpaper");
    let extension = Path::new(&entry.original_name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("jpg");
    for suffix in 0..10_000u32 {
        let name = if suffix == 0 {
            format!("{stem}.{extension}")
        } else {
            format!("{stem} ({suffix}).{extension}")
        };
        let target = directory.join(name);
        let mut output = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(tfmt("无法创建壁纸文件：{error}", &[("error", &error)])),
        };
        let copy_result = fs::File::open(source)
            .and_then(|mut input| io::copy(&mut input, &mut output))
            .and_then(|_| output.sync_all());
        if let Err(error) = copy_result {
            drop(output);
            let _ = fs::remove_file(&target);
            return Err(tfmt("写入壁纸文件失败：{error}", &[("error", &error)]));
        }
        return Ok(target);
    }
    Err(tr("下载目录中同名壁纸过多").to_owned())
}

/// One bounded resample produces a clean rounded wallpaper texture. Gallery
/// captions now live below the pictures, so no reading scrim is baked into
/// either the wide desktop frame or the tall detail/phone frame.
fn compose_wallpaper_texture(
    source: &Arc<RenderImage>,
    target_w: usize,
    target_h: usize,
    radius_px: f32,
) -> Option<Arc<RenderImage>> {
    let size = source.size(0);
    let source_w = size.width.0 as usize;
    let source_h = size.height.0 as usize;
    if source_w < 2 || source_h < 2 || target_w < 2 || target_h < 2 {
        return None;
    }
    let bytes = source.as_bytes(0)?;
    if bytes.len() != source_w.checked_mul(source_h)?.checked_mul(4)? {
        return None;
    }

    let target_aspect = target_w as f32 / target_h as f32;
    let source_aspect = source_w as f32 / source_h as f32;
    let (visible_w, visible_h) = if source_aspect > target_aspect {
        (source_h as f32 * target_aspect, source_h as f32)
    } else {
        (source_w as f32, source_w as f32 / target_aspect)
    };
    let crop_left = (source_w as f32 - visible_w) * 0.5;
    let crop_top = (source_h as f32 - visible_h) * 0.5;
    let radius = radius_px.clamp(0.0, target_w.min(target_h) as f32 * 0.5);
    let half_w = target_w as f32 * 0.5;
    let half_h = target_h as f32 * 0.5;
    let mut rgba = Vec::with_capacity(target_w * target_h * 4);

    for oy in 0..target_h {
        let y0 = crop_top + oy as f32 * visible_h / target_h as f32;
        let y1 = crop_top + (oy + 1) as f32 * visible_h / target_h as f32;
        let sy_start = (y0.floor() as isize).clamp(0, source_h as isize - 1) as usize;
        let sy_end = (y1.ceil() as isize).clamp(sy_start as isize + 1, source_h as isize) as usize;
        for ox in 0..target_w {
            let x0 = crop_left + ox as f32 * visible_w / target_w as f32;
            let x1 = crop_left + (ox + 1) as f32 * visible_w / target_w as f32;
            let sx_start = (x0.floor() as isize).clamp(0, source_w as isize - 1) as usize;
            let sx_end =
                (x1.ceil() as isize).clamp(sx_start as isize + 1, source_w as isize) as usize;
            let mut sums = [0.0f32; 4];
            let mut total_weight = 0.0f32;
            for sy in sy_start..sy_end {
                let wy = (y1.min((sy + 1) as f32) - y0.max(sy as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for sx in sx_start..sx_end {
                    let wx = (x1.min((sx + 1) as f32) - x0.max(sx as f32)).max(0.0);
                    let weight = wx * wy;
                    if weight <= 0.0 {
                        continue;
                    }
                    let index = (sy * source_w + sx) * 4;
                    for channel in 0..4 {
                        sums[channel] += bytes[index + channel] as f32 * weight;
                    }
                    total_weight += weight;
                }
            }
            let inverse = 1.0 / total_weight.max(f32::EPSILON);
            let blue = sums[0] * inverse;
            let green = sums[1] * inverse;
            let red = sums[2] * inverse;
            let red_out = red.round().clamp(0.0, 255.0) as u8;
            let green_out = green.round().clamp(0.0, 255.0) as u8;
            let blue_out = blue.round().clamp(0.0, 255.0) as u8;
            let alpha = sums[3] * inverse;
            let px = ox as f32 + 0.5 - half_w;
            let py = oy as f32 + 0.5 - half_h;
            let qx = px.abs() - (half_w - radius);
            let qy = py.abs() - (half_h - radius);
            let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let coverage = (0.5 - sdf).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[
                red_out,
                green_out,
                blue_out,
                (alpha * coverage).round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    Some(super::render_image_from_rgba(target_w, target_h, rgba))
}

/// Compose a online preview into the exact same 496×952 rounded portrait texture
/// used by the local wallpaper library. This keeps covers and every carousel
/// slot on the original centre-crop and 26px-radius geometry.
pub(super) fn round_qiniu_wallpaper_frame(source: &Arc<RenderImage>) -> Option<Arc<RenderImage>> {
    compose_wallpaper_texture(
        source,
        WALLPAPER_CARD_TEXTURE_WIDTH as usize,
        WALLPAPER_CARD_TEXTURE_HEIGHT as usize,
        WALLPAPER_CARD_RADIUS * 2.0,
    )
}

pub(super) fn round_qiniu_desktop_wallpaper_frame(
    source: &Arc<RenderImage>,
) -> Option<Arc<RenderImage>> {
    compose_wallpaper_texture(
        source,
        WALLPAPER_GALLERY_TEXTURE_WIDTH as usize,
        WALLPAPER_GALLERY_TEXTURE_HEIGHT as usize,
        WALLPAPER_CARD_RADIUS * 2.0,
    )
}

/// Decode once and compose the clean wide gallery frame plus the tall frame
/// shared by phone cards and the existing cover-flow detail view.
fn decode_wallpaper_original(path: &Path) -> Result<WallpaperFrame, String> {
    let (source, _, _) = decode_photo(
        path,
        WALLPAPER_SOURCE_DECODE_WIDTH,
        WALLPAPER_SOURCE_DECODE_HEIGHT,
        None,
    )?;
    let gallery = compose_wallpaper_texture(
        &source,
        WALLPAPER_GALLERY_TEXTURE_WIDTH as usize,
        WALLPAPER_GALLERY_TEXTURE_HEIGHT as usize,
        WALLPAPER_CARD_RADIUS * 2.0,
    )
    .ok_or_else(|| tr("无法从图片生成桌面壁纸预览").to_owned())?;
    let ultrawide = compose_wallpaper_texture(
        &source,
        WALLPAPER_ULTRAWIDE_TEXTURE_WIDTH as usize,
        WALLPAPER_ULTRAWIDE_TEXTURE_HEIGHT as usize,
        WALLPAPER_CARD_RADIUS * 2.0,
    )
    .ok_or_else(|| tr("无法从图片生成超宽壁纸预览").to_owned())?;
    let detail = compose_wallpaper_texture(
        &source,
        WALLPAPER_CARD_TEXTURE_WIDTH as usize,
        WALLPAPER_CARD_TEXTURE_HEIGHT as usize,
        WALLPAPER_CARD_RADIUS * 2.0,
    )
    .ok_or_else(|| tr("无法从图片生成竖屏壁纸预览").to_owned())?;
    Ok(WallpaperFrame {
        gallery,
        ultrawide,
        detail,
    })
}

fn read_fresh_wallpaper_cache(
    entry: &WallpaperEntry,
    cache_path: &Path,
    expected_width: u32,
    expected_height: u32,
) -> Option<Arc<RenderImage>> {
    let cache_is_fresh = fs::metadata(&entry.original_path)
        .and_then(|source| source.modified())
        .ok()
        .zip(
            fs::metadata(cache_path)
                .and_then(|cache| cache.modified())
                .ok(),
        )
        .is_some_and(|(source, cache)| cache >= source);
    if !cache_is_fresh {
        return None;
    }
    let frame = super::library::read_cached_image(cache_path).ok()?;
    (frame.size(0).width.0 == expected_width as i32
        && frame.size(0).height.0 == expected_height as i32)
        .then_some(frame)
}

pub(super) fn decode_wallpaper_frame(entry: &WallpaperEntry) -> Result<WallpaperFrame, String> {
    let cache_key = entry
        .gallery_cache_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let (Some(gallery), Some(ultrawide), Some(detail)) = (
        read_fresh_wallpaper_cache(
            entry,
            &entry.gallery_cache_path,
            WALLPAPER_GALLERY_TEXTURE_WIDTH,
            WALLPAPER_GALLERY_TEXTURE_HEIGHT,
        ),
        read_fresh_wallpaper_cache(
            entry,
            &entry.ultrawide_cache_path,
            WALLPAPER_ULTRAWIDE_TEXTURE_WIDTH,
            WALLPAPER_ULTRAWIDE_TEXTURE_HEIGHT,
        ),
        read_fresh_wallpaper_cache(
            entry,
            &entry.detail_cache_path,
            WALLPAPER_CARD_TEXTURE_WIDTH,
            WALLPAPER_CARD_TEXTURE_HEIGHT,
        ),
    ) {
        trace(&format!("wallpaper_frame_cache_hit key={cache_key}"));
        return Ok(WallpaperFrame {
            gallery,
            ultrawide,
            detail,
        });
    }
    trace(&format!("wallpaper_frame_cache_miss key={cache_key}"));
    let frame = decode_wallpaper_original(&entry.original_path)?;
    for (kind, cache_path, image) in [
        ("gallery", &entry.gallery_cache_path, &frame.gallery),
        ("ultrawide", &entry.ultrawide_cache_path, &frame.ultrawide),
        ("detail", &entry.detail_cache_path, &frame.detail),
    ] {
        match super::library::write_cached_image(cache_path, image) {
            Ok(_) => trace(&format!(
                "wallpaper_frame_cache_write_ok key={cache_key} kind={kind}"
            )),
            Err(error) => trace(&format!(
                "wallpaper_frame_cache_write_failed key={cache_key} kind={kind} error={error}"
            )),
        }
    }
    Ok(frame)
}

pub(super) fn decode_wallpaper_frames(entries: &[WallpaperEntry]) -> Vec<Option<WallpaperFrame>> {
    entries
        .par_iter()
        .map(|entry| decode_wallpaper_frame(entry).ok())
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WallpaperLayout {
    pub(super) content_left: f32,
    pub(super) content_width: f32,
    pub(super) title_left: f32,
    pub(super) title_top: f32,
    pub(super) cards_top: f32,
    pub(super) card_width: f32,
    pub(super) card_height: f32,
    pub(super) card_gap: f32,
}

impl WallpaperLayout {
    pub(super) fn content_right(&self) -> f32 {
        self.content_left + self.content_width
    }

    pub(super) fn card_left(&self, index: usize) -> f32 {
        self.content_left + index as f32 * (self.card_width + self.card_gap)
    }
}

/// Stable editorial geometry for the gallery. Horizontal measures stay close
/// to the supplied 1600×1000 reference; shorter windows reduce card height
/// before touching type or navigation geometry.
pub(super) fn wallpaper_layout(panel: layout::RectF) -> WallpaperLayout {
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let content_width = (panel_w - 80.0).clamp(300.0, 1040.0);
    let content_left = panel.left as f32 + (panel_w - content_width) * 0.5;
    let compact = panel_h < 800.0;
    let title_top = panel.top as f32 + if compact { 78.0 } else { 98.0 };
    let cards_top = panel.top as f32 + if compact { 196.0 } else { 232.0 };
    let bottom_reserve = if compact { 48.0 } else { 96.0 };
    let card_gap = 16.0;
    let card_width = (content_width - card_gap * (WALLPAPER_DETAIL_LAYOUT_CARDS - 1) as f32)
        / WALLPAPER_DETAIL_LAYOUT_CARDS as f32;
    let available_height = panel_h - (cards_top - panel.top as f32) - bottom_reserve;
    let card_height = available_height.clamp(240.0, 476.0);
    WallpaperLayout {
        content_left,
        content_width,
        title_left: content_left,
        title_top,
        cards_top,
        card_width,
        card_height,
        card_gap,
    }
}

/// Geometry for the redesigned device/library gallery. The wide window keeps
/// the approved hierarchy: device navigation, optional editorial heading,
/// source selector directly above the grid, then six 16:9 desktop frames in a
/// 3 × 2 rhythm or five portrait phone frames in one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WallpaperGalleryLayout {
    pub(super) content_left: f32,
    pub(super) content_width: f32,
    pub(super) device_nav_top: f32,
    pub(super) title_top: f32,
    pub(super) description_top: f32,
    pub(super) source_top: f32,
    pub(super) cards_top: f32,
    pub(super) card_width: f32,
    pub(super) card_height: f32,
    pub(super) column_gap: f32,
    pub(super) label_offset: f32,
    pub(super) row_gap: f32,
    pub(super) columns: usize,
    pub(super) compact: bool,
}

impl WallpaperGalleryLayout {
    pub(super) fn content_right(&self) -> f32 {
        self.content_left + self.content_width
    }

    pub(super) fn card_left(&self, position: usize) -> f32 {
        let column = position % self.columns.max(1);
        self.content_left + column as f32 * (self.card_width + self.column_gap)
    }

    pub(super) fn card_top(&self, position: usize) -> f32 {
        let row = position / self.columns.max(1);
        self.cards_top + row as f32 * (self.card_height + self.row_gap)
    }
}

pub(super) fn wallpaper_gallery_layout(
    panel: layout::RectF,
    device: WallpaperDevice,
    ratio: WallpaperRatio,
) -> WallpaperGalleryLayout {
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let compact = panel_h < 840.0;
    // The reference 1600×1000 display gives the panel about 948px. Common
    // 1600×900-class work areas leave roughly 905px, so use a slightly
    // tighter grid there instead of clipping the second row's captions.
    let medium = !compact && panel_h < 930.0;
    let max_content = if medium { 1200.0 } else { 1248.0 };
    let content_width = (panel_w - 80.0).clamp(300.0, max_content);
    let content_left = panel.left as f32 + (panel_w - content_width) * 0.5;
    let (device_nav_top, title_top, description_top, source_top, cards_top) = if compact {
        (
            panel.top as f32 + 62.0,
            panel.top as f32 + 104.0,
            panel.top as f32 + 160.0,
            panel.top as f32 + 188.0,
            panel.top as f32 + 230.0,
        )
    } else if medium {
        (
            panel.top as f32 + 112.0,
            panel.top as f32 + 172.0,
            panel.top as f32 + 246.0,
            panel.top as f32 + 280.0,
            panel.top as f32 + 337.0,
        )
    } else {
        (
            panel.top as f32 + 119.0,
            panel.top as f32 + 180.0,
            panel.top as f32 + 253.0,
            panel.top as f32 + 290.0,
            panel.top as f32 + 348.0,
        )
    };
    let (columns, column_gap, card_width, card_height, row_gap, label_offset) = match device {
        WallpaperDevice::Desktop => {
            let columns = if compact { 6 } else { 3 };
            let gap = if compact { 16.0 } else { 24.0 };
            let width = (content_width - gap * (columns - 1) as f32) / columns as f32;
            let height = width / ratio.aspect_ratio();
            (
                columns,
                gap,
                width,
                height,
                if compact {
                    0.0
                } else if medium {
                    48.0
                } else {
                    58.0
                },
                if compact {
                    8.0
                } else if medium {
                    9.0
                } else {
                    10.0
                },
            )
        }
        WallpaperDevice::Phone => {
            let gap = if compact { 40.0 } else { 32.0 };
            let width = (content_width - gap * 4.0) / 5.0;
            let height =
                width * WALLPAPER_CARD_TEXTURE_HEIGHT as f32 / WALLPAPER_CARD_TEXTURE_WIDTH as f32;
            (5, gap, width, height, 0.0, if compact { 8.0 } else { 12.0 })
        }
    };
    WallpaperGalleryLayout {
        content_left,
        content_width,
        device_nav_top,
        title_top,
        description_top,
        source_top,
        cards_top,
        card_width,
        card_height,
        column_gap,
        label_offset,
        row_gap,
        columns,
        compact,
    }
}

fn wallpaper_page_count(total: usize, device: WallpaperDevice) -> usize {
    total.div_ceil(device.page_size()).max(1)
}

fn wallpaper_page_bounds(total: usize, page: usize, device: WallpaperDevice) -> (usize, usize) {
    let page = page.min(wallpaper_page_count(total, device).saturating_sub(1));
    let start = page.saturating_mul(device.page_size());
    (start, start.saturating_add(device.page_size()).min(total))
}

fn wallpaper_card_shadows(amount: f32) -> Vec<gpui::BoxShadow> {
    let amount = amount.clamp(0.0, 1.0);
    let alpha_near = (115.0 + (158.0 - 115.0) * amount).round() as u32;
    let alpha_far = (46.0 + (77.0 - 46.0) * amount).round() as u32;
    vec![
        gpui::BoxShadow::new(
            px(0.0),
            px(15.0 + 7.0 * amount),
            rgba(0x02050600 | alpha_near).into(),
        )
        .blur_radius(px(28.0 + 10.0 * amount)),
        gpui::BoxShadow::new(
            px(0.0),
            px(32.0 + 18.0 * amount),
            rgba(0x01030400 | alpha_far).into(),
        )
        .blur_radius(px(48.0 + 20.0 * amount)),
    ]
}

/// Hover grows a card from its bottom centre and lifts that edge up. The
/// 0.9% maximum width growth adds roughly 1.1px per side, keeping the motion
/// deliberately half as large as the first spring pass.
fn wallpaper_hover_bounds(
    rest_left: f32,
    rest_top: f32,
    rest_width: f32,
    rest_height: f32,
    amount: f32,
) -> (f32, f32, f32, f32) {
    let amount = amount.clamp(0.0, 1.0);
    let scale = 1.0 + WALLPAPER_HOVER_SCALE * amount;
    let width = rest_width * scale;
    let height = rest_height * scale;
    let left = rest_left - (width - rest_width) * 0.5;
    let top = rest_top - WALLPAPER_HOVER_LIFT * amount - (height - rest_height);
    (left, top, width, height)
}

/// Gallery titles are exactly two thirds of their previous size: desktop
/// 16.5→11px (15→10px in the short-window overview) and phone 16→10.67px.
fn wallpaper_gallery_title_size(device: WallpaperDevice, compact: bool) -> f32 {
    match device {
        WallpaperDevice::Desktop if compact => WALLPAPER_DESKTOP_COMPACT_TITLE_SIZE,
        WallpaperDevice::Desktop => WALLPAPER_DESKTOP_TITLE_SIZE,
        WallpaperDevice::Phone => WALLPAPER_PHONE_TITLE_SIZE,
    }
}

/// New gallery pages enter from the travel direction and settle quickly into
/// place. Both values depend only on eased progress, so reduced-motion users
/// receive the final static state directly from GPUI's animation driver.
fn wallpaper_page_motion(direction: f32, progress: f32) -> (f32, f32) {
    let progress = progress.clamp(0.0, 1.0);
    let remaining = 1.0 - progress;
    (
        direction * WALLPAPER_PAGE_MOTION_TRAVEL * remaining,
        0.35 + 0.65 * progress,
    )
}

/// Selecting a side card makes the new arrangement enter from that side.
/// Opening directly from the gallery uses direction zero for a quiet fade-in;
/// the final frame is exactly the settled slot geometry and opacity.
fn wallpaper_detail_motion(
    slot: &WallpaperDetailSlot,
    direction: f32,
    progress: f32,
) -> (f32, f32) {
    let progress = progress.clamp(0.0, 1.0);
    let remaining = 1.0 - progress;
    let travel = direction * WALLPAPER_DETAIL_MOTION_TRAVEL * slot.width / WALLPAPER_DETAIL_WIDTH;
    (
        slot.left + travel * remaining,
        slot.opacity * (0.55 + 0.45 * progress),
    )
}

fn wallpaper_detail_download_origin(slot: &WallpaperDetailSlot) -> (f32, f32) {
    (
        slot.left + (slot.width - WALLPAPER_DOWNLOAD_BUTTON_SIZE) * 0.5,
        slot.top + slot.height + WALLPAPER_DOWNLOAD_BUTTON_GAP,
    )
}

fn wallpaper_download_active(hovered: bool, pending: bool, has_feedback: bool) -> bool {
    hovered && (pending || has_feedback)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WallpaperDetailSlot {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    radius: f32,
    opacity: f32,
}

fn wallpaper_detail_slot(panel: layout::RectF, offset: i32) -> WallpaperDetailSlot {
    let panel_h = panel.height as f32;
    let fit = if panel_h < 800.0 {
        ((panel_h - 230.0) / (WALLPAPER_DETAIL_WIDTH * 476.0 / 248.0)).clamp(0.55, 1.0)
    } else {
        1.0
    };
    let depth = offset.unsigned_abs() as usize;
    // Snap each final card box to whole logical pixels. Heights are odd for
    // all four depths, so placing them at center_y ± height/2 gives every
    // card the exact same half-pixel centre instead of size-dependent slop.
    let raw_width = WALLPAPER_DETAIL_WIDTH * fit * WALLPAPER_DETAIL_SCALES[depth];
    let width = raw_width.round().max(1.0);
    let height = (raw_width * 476.0 / 248.0).round().max(1.0);
    let center_x = panel.left as f32 + panel.width as f32 * 0.5;
    // Center the complete cover-flow arrangement on the actual window panel,
    // not on a lower editorial offset. Every depth still derives its top from
    // this one axis, so centering remains exact for all seven slots.
    let center_y = panel.top as f32 + panel_h * 0.5;
    let direction = offset.signum() as f32;
    let x = center_x
        + direction * WALLPAPER_DETAIL_OFFSETS[depth] * fit * WALLPAPER_DETAIL_LAYOUT_SCALE;
    WallpaperDetailSlot {
        left: x - width * 0.5,
        top: center_y - height * 0.5,
        width,
        height,
        radius: WALLPAPER_CARD_RADIUS * fit * WALLPAPER_DETAIL_SCALES[depth],
        opacity: WALLPAPER_DETAIL_OPACITY[depth],
    }
}

/// Wide 16:9 version of the seven-slot cover-flow used by desktop wallpapers.
/// All cards share the panel centre axis; each depth narrows and recedes.
fn wallpaper_desktop_detail_slot(panel: layout::RectF, offset: i32) -> WallpaperDetailSlot {
    const WIDTHS: [f32; 4] = [560.0, 440.0, 340.0, 250.0];
    const OFFSETS: [f32; 4] = [0.0, 310.0, 530.0, 690.0];
    const OPACITY: [f32; 4] = [1.0, 0.84, 0.68, 0.52];
    let depth = offset.unsigned_abs() as usize;
    let fit = ((panel.width as f32 - 80.0) / 1640.0).clamp(0.55, 1.0);
    let width = (WIDTHS[depth] * fit).round().max(1.0);
    let height = (width * 9.0 / 16.0).round().max(1.0);
    let center_x = panel.left as f32 + panel.width as f32 * 0.5;
    let center_y = panel.top as f32 + panel.height as f32 * 0.5;
    let x = center_x + offset.signum() as f32 * OFFSETS[depth] * fit;
    WallpaperDetailSlot {
        left: x - width * 0.5,
        top: center_y - height * 0.5,
        width,
        height,
        radius: WALLPAPER_CARD_RADIUS * fit * (WIDTHS[depth] / WIDTHS[0]),
        opacity: OPACITY[depth],
    }
}

fn append_wallpaper_window_controls(
    mut root: gpui::Stateful<gpui::Div>,
    app: &StillApp,
    window: &Window,
    prefix: &'static str,
    controls_left: f32,
    top: f32,
    cx: &mut Context<StillApp>,
) -> gpui::Stateful<gpui::Div> {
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
            SharedString::from(format!("{prefix}-{index}")),
            glyph,
            &app.icons,
            32.0,
            16.0,
        )
        .aria_label(label)
        .absolute()
        .left(px(controls_left + index as f32 * 38.0))
        .top(px(top));
        button = match index {
            0 => button.on_click(cx.listener(StillApp::minimize_click)),
            1 => button.on_click(cx.listener(StillApp::maximize_click)),
            _ => button.on_click(cx.listener(StillApp::close_window_click)),
        };
        root = root.child(button);
    }
    root
}

fn wallpaper_device_tab(
    id: &'static str,
    label: &'static str,
    device: WallpaperDevice,
    glyph: Glyph,
    active: bool,
    icons: &ControlIcons,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let text_color = if active {
        rgb(EXHIBITION_INK)
    } else {
        rgb(EXHIBITION_MUTED)
    };
    let indicator = if active {
        rgba((EXHIBITION_ACCENT << 8) | 0xff)
    } else {
        rgba(EXHIBITION_ACCENT << 8)
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(tfmt("查看{label}", &[("label", &label)]))
        .occlude()
        .cursor_pointer()
        .h(px(34.0))
        .flex()
        .flex_col()
        .items_start()
        .justify_center()
        .gap(px(6.0))
        .text_color(text_color)
        .hover(move |style| style.text_color(rgb(EXHIBITION_INK)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(img(icons.image(glyph)).size(px(17.0)).opacity(if active {
                    0.98
                } else {
                    0.58
                }))
                .child(
                    div()
                        .text_size(px(17.0))
                        .line_height(px(24.0))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .child(label),
                ),
        )
        .child(
            div()
                .ml(px(24.0))
                .w(px(36.0))
                .h(px(2.0))
                .rounded_full()
                .bg(indicator),
        )
        .on_click(cx.listener(
            move |this, event: &gpui::ClickEvent, window, cx| match device {
                WallpaperDevice::Desktop => this.wallpaper_device_desktop_click(event, window, cx),
                WallpaperDevice::Phone => this.wallpaper_device_phone_click(event, window, cx),
            },
        ))
}

fn wallpaper_source_tab(
    id: &'static str,
    label: &'static str,
    source: WallpaperSource,
    active: bool,
    compact: bool,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let height = if compact { 24.0 } else { 28.0 };
    let mut tab = div()
        .id(id)
        .role(Role::Button)
        .aria_label(tfmt("查看{label}", &[("label", &label)]))
        .occlude()
        .cursor_pointer()
        .w(px(119.0))
        .h(px(height))
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.5))
        .line_height(px(18.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            rgb(EXHIBITION_INK)
        } else {
            rgb(EXHIBITION_MUTED)
        })
        .hover(|style| style.text_color(rgb(EXHIBITION_INK)));
    if active {
        tab = tab.bg(rgba(0x1d3d48f2)).border_color(rgba(0x73a8b5a6));
    } else {
        tab = tab.bg(rgba(0x00000000)).border_color(rgba(0x00000000));
    }
    tab.child(label).on_click(
        cx.listener(
            move |this, event: &gpui::ClickEvent, window, cx| match source {
                WallpaperSource::Curated => this.wallpaper_source_curated_click(event, window, cx),
                WallpaperSource::Online => this.wallpaper_source_online_click(event, window, cx),
            },
        ),
    )
}

fn wallpaper_ratio_tab(
    id: &'static str,
    ratio: WallpaperRatio,
    active: bool,
    compact: bool,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let height = if compact { 24.0 } else { 28.0 };
    let mut tab = div()
        .id(id)
        .role(Role::Button)
        .aria_label(tfmt("选择{}壁纸比例", &[("", &(ratio.label()))]))
        .occlude()
        .cursor_pointer()
        .w(px(84.0))
        .h(px(height))
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .font_family("Microsoft YaHei UI")
        .text_size(px(12.5))
        .line_height(px(18.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            rgb(EXHIBITION_INK)
        } else {
            rgb(EXHIBITION_MUTED)
        })
        .hover(|style| style.text_color(rgb(EXHIBITION_INK)));
    if active {
        tab = tab.bg(rgba(0x1d3d48f2)).border_color(rgba(0x73a8b5a6));
    } else {
        tab = tab.bg(rgba(0x00000000)).border_color(rgba(0x00000000));
    }
    tab.child(ratio.label()).on_click(cx.listener(
        move |this, event: &gpui::ClickEvent, window, cx| match ratio {
            WallpaperRatio::Wide16x9 => this.wallpaper_ratio_16_9_click(event, window, cx),
            WallpaperRatio::Ultra21x9 => this.wallpaper_ratio_21_9_click(event, window, cx),
        },
    ))
}

fn wallpaper_phone_category_tab(
    category: usize,
    label: &'static str,
    active: bool,
    compact: bool,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let id = match category {
        0 => "wallpaper-phone-category-0",
        1 => "wallpaper-phone-category-1",
        2 => "wallpaper-phone-category-2",
        3 => "wallpaper-phone-category-3",
        _ => "wallpaper-phone-category-4",
    };
    let height = if compact { 24.0 } else { 28.0 };
    let mut tab = div()
        .id(id)
        .role(Role::Button)
        .aria_label(tfmt("选择{}手机壁纸类目", &[("", &label)]))
        .occlude()
        .cursor_pointer()
        .w(px(84.0))
        .h(px(height))
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .font_family("Microsoft YaHei UI")
        .text_size(px(12.5))
        .line_height(px(18.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            rgb(EXHIBITION_INK)
        } else {
            rgb(EXHIBITION_MUTED)
        })
        .hover(|style| style.text_color(rgb(EXHIBITION_INK)));
    if active {
        tab = tab.bg(rgba(0x1d3d48f2)).border_color(rgba(0x73a8b5a6));
    } else {
        tab = tab.bg(rgba(0x00000000)).border_color(rgba(0x00000000));
    }
    tab.child(label)
        .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
            this.wallpaper_phone_category_click(category, cx);
        }))
}

fn qiniu_phone_category_description(category: usize) -> &'static str {
    match category {
        0 => tr("飞檐、宫墙与旧日光影，收好这一组关于古意与匠心的画面。"),
        1 => tr("枝叶与花形在画面里生长，收好这一组关于线条、色彩与生机的画面。"),
        2 => tr("留一片空白给目光停驻，收好这一组安静、克制而松弛的画面。"),
        3 => tr("街巷、身影与日常片刻，收好这一组关于人间烟火与记忆的画面。"),
        _ => tr("山雾还没有散，潮声已经从远处传来。收好这一组关于山、水、树林与光的画面。"),
    }
}

fn qiniu_desktop_category_description(category: usize) -> &'static str {
    match category {
        0 => tr("枝叶与花形在画面里生长，收好这一组关于线条、色彩与生机的画面。"),
        1 => tr("留一片空白给目光停驻，收好这一组安静、克制而松弛的画面。"),
        2 => tr("云朵、星光与童话色彩相遇，收好这一组轻盈、梦幻而温暖的画面。"),
        3 => tr("街巷、身影与日常片刻，收好这一组关于人间烟火与记忆的画面。"),
        _ => tr("山雾还没有散，潮声已经从远处传来。收好这一组关于山、水、树林与光的画面。"),
    }
}

fn wallpaper_home_device_tab(
    label: &'static str,
    device: WallpaperDevice,
    active: bool,
    cx: &mut Context<StillApp>,
) -> Stateful<Div> {
    let mut tab = div()
        .id(match device {
            WallpaperDevice::Desktop => "wallpaper-home-device-desktop",
            WallpaperDevice::Phone => "wallpaper-home-device-phone",
        })
        .role(Role::Button)
        .aria_label(tfmt("查看{label}", &[("label", &label)]))
        .occlude()
        .cursor_pointer()
        .h(px(32.0))
        .px(px(15.0))
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .text_size(px(12.0))
        .line_height(px(18.0))
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            rgb(EXHIBITION_INK)
        } else {
            rgba(0x93a6a1d9)
        })
        .hover(|style| style.text_color(rgb(EXHIBITION_INK)));
    if active {
        tab = tab.bg(rgba(0x1d3d48f2)).border_color(rgba(0x73a8b5a6));
    } else {
        tab = tab.bg(rgba(0x081a21cc)).border_color(rgba(0x203944cc));
    }
    tab.child(label).on_click(
        cx.listener(
            move |this, event: &gpui::ClickEvent, window, cx| match device {
                WallpaperDevice::Desktop => this.wallpaper_device_desktop_click(event, window, cx),
                WallpaperDevice::Phone => this.wallpaper_device_phone_click(event, window, cx),
            },
        ),
    )
}

fn wallpaper_network_notice(panel: layout::RectF) -> Div {
    div()
        .absolute()
        .left(px(panel.left as f32 + 28.0))
        .right(px(28.0))
        .bottom(px(38.0))
        .text_center()
        .text_size(px(13.0))
        .line_height(px(20.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(0xc7d6d4e6))
        .child(tr("图片收集于网络，如有侵权请联系删除"))
}

/// The original wallpaper home restored above the later online shelf: the
/// "山海之间" editorial heading followed by the four tall, captioned cards.
/// The online online phone collection is an explicit secondary entry here.
fn render_curated_wallpaper_gallery(
    mut root: Stateful<Div>,
    app: &StillApp,
    panel: layout::RectF,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let gallery = wallpaper_layout(panel);
    let visible = visible_wallpaper_indices(app);
    let page_motion = app.wallpaper_page_animation;
    let page_direction = f32::from(app.wallpaper_page_direction);

    root = root.child(
        div()
            .absolute()
            .left(px(gallery.title_left))
            .top(px(gallery.title_top))
            .child(
                div()
                    .font_family("Noto Serif SC")
                    .text_size(px(50.0))
                    .line_height(px(62.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .child(tr("山海之间")),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(gallery.title_left + 2.0))
            .top(px(gallery.title_top + 68.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .size(px(5.0))
                    .rounded_full()
                    .bg(rgb(EXHIBITION_ACCENT)),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xbfd4d6d9))
                    .child(tr("山野辑 · 本期精选")),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(gallery.title_left + 2.0))
            .top(px(gallery.title_top + 92.0))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(rgba(0xbccfd0e6))
            .child(tr(
                "山雾还没有散，潮声已经从远处传来。收好这一组关于山、水、树林与光的画面。",
            )),
    );

    let online_count: usize = (0..qiniu::phone_categories().len())
        .map(qiniu::phone_category_count)
        .sum();
    root = root.child(
        div()
            .absolute()
            .left(px(gallery.content_right() - 430.0))
            .top(px(gallery.title_top + 10.0))
            .w(px(430.0))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(18.0))
            .child(
                div()
                    .font_family("Bahnschrift")
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0x93a6a1d9))
                    .child(tfmt(
                        "{} 幅 · {} PX",
                        &[("", &visible.len()), ("", &WALLPAPER_SOURCE_DECODE_WIDTH)],
                    )),
            )
            .child(
                div()
                    .id("wallpaper-online-phone-entry")
                    .role(Role::Button)
                    .aria_label(tr("打开在线手机壁纸"))
                    .occlude()
                    .cursor_pointer()
                    .h(px(28.0))
                    .px(px(13.0))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x52)))
                    .bg(rgba(0x0b222acc))
                    .hover(|style| {
                        style
                            .bg(rgba(0x16343fee))
                            .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x99)))
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xbfd4d6e6))
                    .child(tfmt("在线手机壁纸 · {} 张", &[("", &online_count)]))
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                        this.wallpaper_open_online_phone_click(cx);
                    })),
            ),
    );

    for (position, &index) in visible.iter().enumerate().take(WALLPAPER_COUNT) {
        let entry = &app.wallpapers[index];
        let texture = app
            .wallpaper_frames
            .get(index)
            .and_then(Option::as_ref)
            .map(|frame| frame.detail.clone());
        let hovered = app.wallpaper_hovered == Some(index);
        let rest_left = gallery.card_left(position);
        let rest_top = gallery.cards_top;
        let rest_width = gallery.card_width;
        let rest_height = gallery.card_height;
        let dom_key = format!("curated-{index}");
        let aria_label = tfmt(
            "打开壁纸细览：{title}。{caption}",
            &[("title", &(entry.title)), ("caption", &(entry.caption))],
        );
        let mut card = div()
            .id(SharedString::from(format!("wallpaper-card-{dom_key}")))
            .role(Role::Button)
            .aria_label(aria_label)
            .occlude()
            .cursor_pointer()
            .absolute()
            .left(px(rest_left))
            .top(px(rest_top))
            .w(px(rest_width))
            .h(px(rest_height))
            .rounded(px(WALLPAPER_CARD_RADIUS))
            .overflow_hidden()
            .bg(rgb(0x10171a))
            .on_hover(cx.listener(move |this, hovered, _window, cx| {
                this.on_wallpaper_hover(index, hovered, cx);
            }))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.wallpaper_card_click(index, cx);
            }));
        if let Some(texture) = texture {
            card = card.child(
                img(texture)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }
        card = card
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(250.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(0x06111600), 0.0),
                        linear_color_stop(rgba(0x061116ee), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(22.0))
                    .bottom(px(60.0))
                    .max_w(px((rest_width - 44.0).max(1.0)))
                    .font_family("Noto Serif SC")
                    .text_size(px(24.0))
                    .line_height(px(32.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xf1f4edf7))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(entry.title.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(23.0))
                    .bottom(px(39.0))
                    .max_w(px((rest_width - 46.0).max(1.0)))
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(rgba(0xe3ece8d9))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(entry.caption.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(23.0))
                    .bottom(px(20.0))
                    .font_family("Bahnschrift")
                    .text_size(px(8.0))
                    .line_height(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xa8c1c59e))
                    .child(CURATED_FRAME_LABELS.get(index).copied().unwrap_or("FRAME")),
            );
        let spring = SpringAnimation::new(WALLPAPER_HOVER_SPRING)
            .to(if hovered { 1.0_f32 } else { 0.0_f32 })
            .with_epsilon(WALLPAPER_HOVER_EPSILON);
        let spring_card = card.with_spring(
            SharedString::from(format!("wallpaper-spring-{dom_key}")),
            spring,
            move |this, amount: f32| {
                let amount = amount.clamp(0.0, 1.0);
                let (left, top, width, height) =
                    wallpaper_hover_bounds(rest_left, rest_top, rest_width, rest_height, amount);
                this.absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .shadow(wallpaper_card_shadows(amount))
            },
        );
        root = root.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .child(spring_card)
                .with_animation(
                    SharedString::from(format!("curated-page-motion-{page_motion}-{dom_key}")),
                    Animation::new(WALLPAPER_PAGE_MOTION_DURATION).with_easing(ease_out_quint()),
                    move |card, progress| {
                        let (offset, opacity) = wallpaper_page_motion(page_direction, progress);
                        card.left(px(offset)).opacity(opacity)
                    },
                ),
        );
    }
    root.into_any_element()
}

/// Wallpaper home: five category covers in the original rounded editorial
/// style. Opening a cover enters that category's circular image viewer.
fn render_qiniu_phone_home(
    mut root: Stateful<Div>,
    app: &StillApp,
    panel: layout::RectF,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let layout = wallpaper_layout(panel);
    let gap = 18.0;
    let card_width = (layout.content_width - gap * 4.0) / 5.0;
    let card_height =
        card_width * WALLPAPER_CARD_TEXTURE_HEIGHT as f32 / WALLPAPER_CARD_TEXTURE_WIDTH as f32;
    // Centre the heading and cover row as one group in the current panel.
    let header_to_cards = layout.cards_top - layout.title_top;
    let group_height = header_to_cards + card_height;
    let centered_title_top =
        (panel.top as f32 + (panel.height as f32 - group_height) * 0.5).max(layout.title_top);
    let title_top = centered_title_top;
    let cards_top = centered_title_top + header_to_cards;
    let categories = qiniu::phone_categories();
    let total_count: usize = (0..categories.len()).map(qiniu::phone_category_count).sum();
    root = root.child(
        div()
            .absolute()
            .left(px(layout.title_left))
            .top(px(title_top))
            .child(
                div()
                    .font_family("Noto Serif SC")
                    .text_size(px(50.0))
                    .line_height(px(62.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .child(tr("山海之间")),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(layout.title_left + 2.0))
            .top(px(title_top + 68.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .size(px(5.0))
                    .rounded_full()
                    .bg(rgb(EXHIBITION_ACCENT)),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xbfd4d6d9))
                    .child(tfmt("山野辑 · 五类手机壁纸 · {} 张", &[("", &total_count)])),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(layout.title_left + 2.0))
            .top(px(title_top + 92.0))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(rgba(0xbccfd0e6))
            .child(tr(
                "五类画面，五种心境。选一张分类封面，进入属于那一类的图片环绕。",
            )),
    );
    root = root.child(
        div()
            .absolute()
            .right(px((panel.right() as f32 - layout.content_right()).max(24.0)))
            .top(px(title_top + 10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(wallpaper_home_device_tab(
                tr("电脑壁纸"),
                WallpaperDevice::Desktop,
                false,
                cx,
            ))
            .child(wallpaper_home_device_tab(
                tr("手机壁纸"),
                WallpaperDevice::Phone,
                true,
                cx,
            )),
    );

    for (category, label) in categories.into_iter().enumerate() {
        let position = app
            .qiniu_items
            .iter()
            .position(|item| item.phone_category == Some(category));
        let texture = position
            .and_then(|position| app.qiniu_frames.get(position))
            .and_then(Option::as_ref)
            .cloned();
        let count = qiniu::phone_category_count(category);
        let hovered = app.wallpaper_hovered == Some(category);
        let rest_left = layout.content_left + category as f32 * (card_width + gap);
        let rest_top = cards_top;
        let dom_key = format!("category-{category}");
        let aria_label = tfmt("打开{}壁纸环绕。{} 张。", &[("", &label), ("", &count)]);
        let mut card = div()
            .id(SharedString::from(format!("wallpaper-card-{dom_key}")))
            .role(Role::Button)
            .aria_label(aria_label)
            .occlude()
            .cursor_pointer()
            .absolute()
            .left(px(rest_left))
            .top(px(rest_top))
            .w(px(card_width))
            .h(px(card_height))
            .rounded(px(WALLPAPER_CARD_RADIUS))
            .overflow_hidden()
            .bg(rgb(0x10171a))
            .on_hover(cx.listener(move |this, hovered, _window, cx| {
                this.on_wallpaper_hover(category, hovered, cx);
            }))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.wallpaper_phone_category_open_click(category, cx);
            }));
        if let Some(texture) = texture {
            card = card.child(
                img(texture)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }
        card = card
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(210.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(0x06111600), 0.0),
                        linear_color_stop(rgba(0x061116f2), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(19.0))
                    .bottom(px(24.0))
                    .max_w(px((card_width - 38.0).max(1.0)))
                    .font_family("Noto Serif SC")
                    .text_size(px(23.0 * 2.0 / 3.0))
                    .line_height(px(21.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xf1f4edf7))
                    .whitespace_nowrap()
                    .child(label),
            );
        let spring = SpringAnimation::new(WALLPAPER_HOVER_SPRING)
            .to(if hovered { 1.0_f32 } else { 0.0_f32 })
            .with_epsilon(WALLPAPER_HOVER_EPSILON);
        let spring_card = card.with_spring(
            SharedString::from(format!("wallpaper-spring-{dom_key}")),
            spring,
            move |this, amount: f32| {
                let amount = amount.clamp(0.0, 1.0);
                let (left, top, width, height) =
                    wallpaper_hover_bounds(rest_left, rest_top, card_width, card_height, amount);
                this.absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .shadow(wallpaper_card_shadows(amount))
            },
        );
        root = root.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .child(spring_card)
                .with_animation(
                    SharedString::from(format!("qiniu-home-motion-{dom_key}")),
                    Animation::new(WALLPAPER_PAGE_MOTION_DURATION).with_easing(ease_out_quint()),
                    move |card, progress| {
                        let opacity = 0.35 + 0.65 * progress.clamp(0.0, 1.0);
                        card.opacity(opacity)
                    },
                ),
        );
    }
    if app.qiniu_items.is_empty() {
        let message = if let Some(error) = app.qiniu_error.as_deref() {
            error.to_owned()
        } else {
            tr("正在准备五类封面…").to_owned()
        };
        root = root.child(
            div()
                .absolute()
                .left(px(layout.title_left))
                .top(px(cards_top + 58.0))
                .w(px(layout.content_width))
                .text_center()
                .text_size(px(13.0))
                .text_color(rgba(0xa9bfc3e6))
                .child(message),
        );
    }
    root = root.child(wallpaper_network_notice(panel));
    root.into_any_element()
}

fn render_qiniu_desktop_home(
    mut root: Stateful<Div>,
    app: &StillApp,
    panel: layout::RectF,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let layout = wallpaper_layout(panel);
    let categories = qiniu::desktop_categories();
    let total_count: usize = (0..categories.len())
        .map(qiniu::desktop_category_count)
        .sum();
    let gap = 18.0;
    let card_width = (layout.content_width - gap * 2.0) / 3.0;
    let card_height = card_width * 9.0 / 16.0;
    let row_gap = 18.0;
    let header_to_cards = layout.cards_top - layout.title_top;
    let group_height = header_to_cards + card_height * 2.0 + row_gap;
    let centered_title_top =
        (panel.top as f32 + (panel.height as f32 - group_height) * 0.5).max(layout.title_top);
    let title_top = centered_title_top;
    let cards_top = centered_title_top + header_to_cards;

    root = root.child(
        div()
            .absolute()
            .left(px(layout.title_left))
            .top(px(title_top))
            .child(
                div()
                    .font_family("Noto Serif SC")
                    .text_size(px(50.0))
                    .line_height(px(62.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .child(tr("山海之间")),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(layout.title_left + 2.0))
            .top(px(title_top + 68.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .size(px(5.0))
                    .rounded_full()
                    .bg(rgb(EXHIBITION_ACCENT)),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xbfd4d6d9))
                    .child(tfmt("山野辑 · 五类电脑壁纸 · {} 张", &[("", &total_count)])),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(layout.title_left + 2.0))
            .top(px(title_top + 92.0))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(rgba(0xbccfd0e6))
            .child(tr(
                "五类画面，五种心境。选一张 16:9 分类封面，进入属于那一类的宽幅图片环绕。",
            )),
    );
    root = root.child(
        div()
            .absolute()
            .right(px((panel.right() as f32 - layout.content_right()).max(24.0)))
            .top(px(title_top + 10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(wallpaper_home_device_tab(
                tr("电脑壁纸"),
                WallpaperDevice::Desktop,
                true,
                cx,
            ))
            .child(wallpaper_home_device_tab(
                tr("手机壁纸"),
                WallpaperDevice::Phone,
                false,
                cx,
            )),
    );

    for (category, label) in categories.into_iter().enumerate() {
        let position = app
            .qiniu_items
            .iter()
            .position(|item| item.phone_category == Some(category));
        let texture = position
            .and_then(|position| app.qiniu_frames.get(position))
            .and_then(Option::as_ref)
            .cloned();
        let count = qiniu::desktop_category_count(category);
        let hovered = app.wallpaper_hovered == Some(category);
        let row = category / 3;
        let column = category % 3;
        let columns_in_row = if row == 0 { 3.0 } else { 2.0 };
        let row_width = columns_in_row * card_width + (columns_in_row - 1.0) * gap;
        let row_left = layout.content_left + (layout.content_width - row_width) * 0.5;
        let rest_left = row_left + column as f32 * (card_width + gap);
        let rest_top = cards_top + row as f32 * (card_height + row_gap);
        let dom_key = format!("desktop-category-{category}");
        let aria_label = tfmt("打开{}电脑壁纸环绕。{} 张。", &[("", &label), ("", &count)]);
        let mut card = div()
            .id(SharedString::from(format!("wallpaper-card-{dom_key}")))
            .role(Role::Button)
            .aria_label(aria_label)
            .occlude()
            .cursor_pointer()
            .absolute()
            .left(px(rest_left))
            .top(px(rest_top))
            .w(px(card_width))
            .h(px(card_height))
            .rounded(px(WALLPAPER_CARD_RADIUS))
            .overflow_hidden()
            .bg(rgb(0x10171a))
            .on_hover(cx.listener(move |this, hovered, _window, cx| {
                this.on_wallpaper_hover(category, hovered, cx);
            }))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.wallpaper_phone_category_open_click(category, cx);
            }));
        if let Some(texture) = texture {
            card = card.child(
                img(texture)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }
        card = card
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(116.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(0x06111600), 0.0),
                        linear_color_stop(rgba(0x061116f2), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(20.0))
                    .bottom(px(16.0))
                    .font_family("Noto Serif SC")
                    .text_size(px(23.0 * 2.0 / 3.0))
                    .line_height(px(21.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xf1f4edf7))
                    .whitespace_nowrap()
                    .child(label),
            );
        let spring = SpringAnimation::new(WALLPAPER_HOVER_SPRING)
            .to(if hovered { 1.0_f32 } else { 0.0_f32 })
            .with_epsilon(WALLPAPER_HOVER_EPSILON);
        let spring_card = card.with_spring(
            SharedString::from(format!("wallpaper-spring-{dom_key}")),
            spring,
            move |this, amount: f32| {
                let amount = amount.clamp(0.0, 1.0);
                let (left, top, width, height) =
                    wallpaper_hover_bounds(rest_left, rest_top, card_width, card_height, amount);
                this.absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .shadow(wallpaper_card_shadows(amount))
            },
        );
        root = root.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .child(spring_card)
                .with_animation(
                    SharedString::from(format!("qiniu-desktop-home-motion-{dom_key}")),
                    Animation::new(WALLPAPER_PAGE_MOTION_DURATION).with_easing(ease_out_quint()),
                    move |card, progress| card.opacity(0.35 + 0.65 * progress.clamp(0.0, 1.0)),
                ),
        );
    }
    if app.qiniu_items.is_empty() {
        let message = if let Some(error) = app.qiniu_error.as_deref() {
            error.to_owned()
        } else {
            tr("正在准备五类封面…").to_owned()
        };
        root = root.child(
            div()
                .absolute()
                .left(px(layout.title_left))
                .top(px(cards_top + 58.0))
                .w(px(layout.content_width))
                .text_center()
                .text_size(px(13.0))
                .text_color(rgba(0xa9bfc3e6))
                .child(message),
        );
    }
    root = root.child(wallpaper_network_notice(panel));
    root.into_any_element()
}

/// online phone wallpapers use the same editorial cover language as the
/// original "山海之间" home: four tall cards with bottom-anchored titles and
/// captions, plus the five reviewed category selectors. The online entry stays
/// visually and behaviourally independent from the local collection.
fn render_qiniu_phone_gallery(
    mut root: Stateful<Div>,
    app: &StillApp,
    panel: layout::RectF,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    if app.wallpaper_phone_home {
        return render_qiniu_phone_home(root, app, panel, cx);
    }
    let gallery = wallpaper_layout(panel);
    let categories = qiniu::phone_categories();
    let selected = app.wallpaper_phone_category.min(categories.len() - 1);
    let category_count = qiniu::phone_category_count(selected);
    let total = app.qiniu_items.len();
    let pages = wallpaper_page_count(total, WallpaperDevice::Phone);
    let page = app.wallpaper_gallery_page.min(pages.saturating_sub(1));
    let (page_start, page_end) = wallpaper_page_bounds(total, page, WallpaperDevice::Phone);
    let page_motion = app.wallpaper_page_animation;
    let page_direction = f32::from(app.wallpaper_page_direction);

    root = root.child(
        div()
            .absolute()
            .left(px(gallery.title_left))
            .top(px(gallery.title_top))
            .child(
                div()
                    .font_family("Noto Serif SC")
                    .text_size(px(50.0))
                    .line_height(px(62.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .child(tr("山海之间")),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(gallery.title_left + 2.0))
            .top(px(gallery.title_top + 68.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .size(px(5.0))
                    .rounded_full()
                    .bg(rgb(EXHIBITION_ACCENT)),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xbfd4d6d9))
                    .child(tfmt(
                        "山野辑 · {} · {} 张 · 第 {} / {} 页",
                        &[
                            ("", &(categories[selected])),
                            ("", &category_count),
                            ("", &(page + 1)),
                            ("", &pages),
                        ],
                    )),
            ),
    );
    root = root.child(
        div()
            .absolute()
            .left(px(gallery.title_left + 2.0))
            .top(px(gallery.title_top + 92.0))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(rgba(0xbccfd0e6))
            .child(qiniu_phone_category_description(selected)),
    );

    root = root.child(
        div()
            .id("wallpaper-online-return")
            .role(Role::Button)
            .aria_label(tr("返回山海之间本地壁纸"))
            .occlude()
            .cursor_pointer()
            .absolute()
            .left(px(gallery.content_right() - 566.0))
            .top(px(gallery.title_top + 10.0))
            .w(px(120.0))
            .h(px(36.0))
            .rounded_full()
            .border_1()
            .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x52)))
            .bg(rgba(0x0b222acc))
            .hover(|style| {
                style
                    .bg(rgba(0x16343fee))
                    .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x99)))
            })
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgba(0xbfd4d6e6))
            .child(tr("← 本地壁纸"))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.wallpaper_return_curated_click(cx);
            })),
    );

    let mut selector = div()
        .id("wallpaper-phone-category-selector")
        .absolute()
        .left(px(gallery.content_right() - 428.0))
        .top(px(gallery.title_top + 10.0))
        .w(px(428.0))
        .h(px(36.0))
        .pl(px(4.0))
        .pr(px(4.0))
        .rounded_full()
        .border_1()
        .border_color(rgba(0x203944ff))
        .bg(rgba(0x081a21e6))
        .flex()
        .items_center();
    for (category, label) in categories.into_iter().enumerate() {
        selector = selector.child(wallpaper_phone_category_tab(
            category,
            label,
            selected == category,
            false,
            cx,
        ));
    }
    root = root.child(selector);

    for (local_position, position) in (page_start..page_end).enumerate() {
        let Some(item) = app.qiniu_items.get(position) else {
            continue;
        };
        let texture = app
            .qiniu_frames
            .get(position)
            .and_then(Option::as_ref)
            .cloned();
        let hovered = app.wallpaper_hovered == Some(position);
        let rest_left = gallery.card_left(local_position);
        let rest_top = gallery.cards_top;
        let rest_width = gallery.card_width;
        let rest_height = gallery.card_height;
        let dom_key = format!("qiniu-{}", item.id);
        let caption = tfmt("{} · 手机壁纸 · 在线壁纸", &[("", &(categories[selected]))]);
        let aria_label = tfmt(
            "打开在线壁纸详情：{title}。{caption}",
            &[("title", &(item.title)), ("caption", &caption)],
        );
        let mut card = div()
            .id(SharedString::from(format!("wallpaper-card-{dom_key}")))
            .role(Role::Button)
            .aria_label(aria_label)
            .occlude()
            .cursor_pointer()
            .absolute()
            .left(px(rest_left))
            .top(px(rest_top))
            .w(px(rest_width))
            .h(px(rest_height))
            .rounded(px(WALLPAPER_CARD_RADIUS))
            .overflow_hidden()
            .bg(rgb(0x10171a))
            .on_hover(cx.listener(move |this, hovered, _window, cx| {
                this.on_wallpaper_hover(position, hovered, cx);
            }))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.qiniu_card_click(position, cx);
            }));
        if let Some(texture) = texture {
            card = card.child(
                img(texture)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }
        let frame_label = format!(
            "FRAME {:02} · {}",
            position + 1,
            item.id.to_ascii_uppercase()
        );
        card = card
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(250.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(0x06111600), 0.0),
                        linear_color_stop(rgba(0x061116ee), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(22.0))
                    .bottom(px(60.0))
                    .max_w(px((rest_width - 44.0).max(1.0)))
                    .font_family("Noto Serif SC")
                    .text_size(px(24.0))
                    .line_height(px(32.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xf1f4edf7))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .absolute()
                    .left(px(23.0))
                    .bottom(px(39.0))
                    .max_w(px((rest_width - 46.0).max(1.0)))
                    .text_size(px(11.5))
                    .line_height(px(17.0))
                    .text_color(rgba(0xe3ece8d9))
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(caption),
            )
            .child(
                div()
                    .absolute()
                    .left(px(23.0))
                    .bottom(px(20.0))
                    .font_family("Bahnschrift")
                    .text_size(px(8.0))
                    .line_height(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xa8c1c59e))
                    .child(frame_label),
            );
        let spring = SpringAnimation::new(WALLPAPER_HOVER_SPRING)
            .to(if hovered { 1.0_f32 } else { 0.0_f32 })
            .with_epsilon(WALLPAPER_HOVER_EPSILON);
        let spring_card = card.with_spring(
            SharedString::from(format!("wallpaper-spring-{dom_key}")),
            spring,
            move |this, amount: f32| {
                let amount = amount.clamp(0.0, 1.0);
                let (left, top, width, height) =
                    wallpaper_hover_bounds(rest_left, rest_top, rest_width, rest_height, amount);
                this.absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .shadow(wallpaper_card_shadows(amount))
            },
        );
        root = root.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .child(spring_card)
                .with_animation(
                    SharedString::from(format!("qiniu-cover-motion-{page_motion}-{dom_key}")),
                    Animation::new(WALLPAPER_PAGE_MOTION_DURATION).with_easing(ease_out_quint()),
                    move |card, progress| {
                        let (offset, opacity) = wallpaper_page_motion(page_direction, progress);
                        card.left(px(offset)).opacity(opacity)
                    },
                ),
        );
    }

    if total == 0 && app.qiniu_error.is_some() {
        let error = app.qiniu_error.as_deref().unwrap_or_default();
        root = root.child(
            div()
                .absolute()
                .left(px(gallery.title_left))
                .top(px(gallery.cards_top + 48.0))
                .w(px(gallery.content_width))
                .text_center()
                .text_size(px(13.0))
                .text_color(rgba(0xe7b7a6e0))
                .child(error.to_owned()),
        );
    }
    if pages > 1 {
        let pager_left = panel.left as f32 + panel.width as f32 * 0.5 - 100.0;
        let pager_top = gallery.cards_top + gallery.card_height + 18.0;
        let can_previous = page > 0;
        let can_next = page + 1 < pages;
        root = root.child(
            div()
                .absolute()
                .left(px(pager_left))
                .top(px(pager_top))
                .w(px(200.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(
                    round_button(
                        "wallpaper-page-previous",
                        Glyph::ChevronLeft,
                        &app.icons,
                        32.0,
                        16.0,
                        false,
                    )
                    .aria_label(tr("上一页壁纸"))
                    .opacity(if can_previous { 1.0 } else { 0.36 })
                    .on_click(cx.listener(StillApp::wallpaper_page_previous_click)),
                )
                .child(
                    div()
                        .min_w(px(108.0))
                        .text_center()
                        .font_family("Bahnschrift")
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xbfd4d6d9))
                        .child(format!("{:02} / {:02}", page + 1, pages)),
                )
                .child(
                    round_button(
                        "wallpaper-page-next",
                        Glyph::ChevronRight,
                        &app.icons,
                        32.0,
                        16.0,
                        false,
                    )
                    .aria_label(tr("下一页壁纸"))
                    .opacity(if can_next { 1.0 } else { 0.36 })
                    .on_click(cx.listener(StillApp::wallpaper_page_next_click)),
                ),
        );
    }
    root.into_any_element()
}

pub(super) fn render_wallpaper(
    app: &StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
) -> AnyElement {
    let viewport = window.viewport_size();
    let width = viewport.width.as_f32() as f64;
    let height = viewport.height.as_f32() as f64;
    let outer = layout::soft(width, height, false, false, 1.5);
    let panel = outer.panel;
    let panel_left = panel.left as f32;
    let panel_top = panel.top as f32;
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let source = app.wallpaper_source;
    if app.wallpaper_detail_open && source == WallpaperSource::Online {
        return render_qiniu_phone_carousel_detail(app, window, cx, panel);
    }
    if app.wallpaper_detail_open {
        let detail_layout = wallpaper_layout(panel);
        return render_wallpaper_detail(app, window, cx, panel, detail_layout);
    }
    let device = app.wallpaper_device;
    let ratio = app.wallpaper_ratio;
    let gallery = wallpaper_gallery_layout(panel, device, ratio);
    let online = source == WallpaperSource::Online;
    let visible = if online {
        (0..app.qiniu_items.len()).collect::<Vec<_>>()
    } else {
        visible_wallpaper_indices(app)
    };
    let total = visible.len();
    let pages = wallpaper_page_count(total, device);
    let page = app.wallpaper_gallery_page.min(pages.saturating_sub(1));
    let (page_start, page_end) = wallpaper_page_bounds(total, page, device);
    let page_motion = app.wallpaper_page_animation;
    let page_direction = f32::from(app.wallpaper_page_direction);
    let controls_left = panel.right() as f32 - 130.0;

    let mut root = div()
        .id("still-wallpaper-root")
        .role(Role::Application)
        .aria_label(tr("静帧 STILL 壁纸"))
        .track_focus(&app.focus_handle)
        .relative()
        .size_full()
        .text_color(rgb(EXHIBITION_INK));

    // The wall is evaluated by the final D3D11 pass beneath this transparent
    // GPUI surface. These two drag surfaces intentionally stay behind every
    // interactive child, matching exhibition and album.
    root = root
        .child(
            div()
                .id("wallpaper-client-drag-surface")
                .absolute()
                .left(px(panel_left))
                .top(px(panel_top))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .id("wallpaper-titlebar-drag")
                .absolute()
                .left(px(panel_left + 318.0))
                .top(px(panel_top + 8.0))
                .w(px((controls_left - 12.0 - (panel_left + 318.0)).max(1.0)))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel_left + 38.0))
                .top(px(panel_top + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(super::mode_nav::brand_tabs(
                    super::mode_nav::ModeNavActive::Wallpaper,
                    cx,
                )),
        );
    root = append_wallpaper_window_controls(
        root,
        app,
        window,
        "wallpaper-window-control",
        controls_left,
        panel_top + 18.0,
        cx,
    );

    if source == WallpaperSource::Curated {
        return render_curated_wallpaper_gallery(root, app, panel, cx);
    }
    if device == WallpaperDevice::Phone {
        return render_qiniu_phone_gallery(root, app, panel, cx);
    }
    if device == WallpaperDevice::Desktop {
        return render_qiniu_desktop_home(root, app, panel, cx);
    }

    // First-level navigation: device determines the entire gallery geometry.
    // Both labels share the same baseline and use quiet 15px line glyphs beside
    // 17px text rather than oversized decorative icons.
    root = root.child(
        div()
            .absolute()
            .left(px(gallery.content_left + 2.0))
            .top(px(gallery.device_nav_top))
            .flex()
            .items_start()
            .gap(px(58.0))
            .child(wallpaper_device_tab(
                "wallpaper-device-desktop",
                tr("电脑壁纸"),
                WallpaperDevice::Desktop,
                Glyph::Monitor,
                device == WallpaperDevice::Desktop,
                &app.icons,
                cx,
            ))
            .child(wallpaper_device_tab(
                "wallpaper-device-phone",
                tr("手机壁纸"),
                WallpaperDevice::Phone,
                Glyph::Phone,
                device == WallpaperDevice::Phone,
                &app.icons,
                cx,
            )),
    );

    // Second-level source selector sits immediately above the imagery. Its
    // filled sea-glass pill is deliberately quieter than the device underline.
    let source_height = if gallery.compact { 32.0 } else { 36.0 };
    let source_width = 130.0;
    root = root.child(
        div()
            .id("wallpaper-source-selector")
            .absolute()
            .left(px(gallery.content_left))
            .top(px(gallery.source_top))
            .w(px(source_width))
            .h(px(source_height))
            .pl(px(4.0))
            .pr(px(4.0))
            .rounded_full()
            .border_1()
            .border_color(rgba(0x26404aff))
            .bg(rgba(0x091c23f2))
            .flex()
            .items_center()
            .child(wallpaper_source_tab(
                "wallpaper-source-curated",
                tr("本期精选"),
                WallpaperSource::Online,
                true,
                gallery.compact,
                cx,
            )),
    );

    if device == WallpaperDevice::Desktop {
        root = root.child(
            div()
                .id("wallpaper-ratio-selector")
                .absolute()
                .left(px(gallery.content_left + 260.0))
                .top(px(gallery.source_top))
                .w(px(176.0))
                .h(px(source_height))
                .pl(px(4.0))
                .pr(px(4.0))
                .rounded_full()
                .border_1()
                .border_color(rgba(0x203944ff))
                .bg(rgba(0x081a21e6))
                .flex()
                .items_center()
                .child(wallpaper_ratio_tab(
                    "wallpaper-ratio-16-9",
                    WallpaperRatio::Wide16x9,
                    ratio == WallpaperRatio::Wide16x9,
                    gallery.compact,
                    cx,
                ))
                .child(wallpaper_ratio_tab(
                    "wallpaper-ratio-21-9",
                    WallpaperRatio::Ultra21x9,
                    ratio == WallpaperRatio::Ultra21x9,
                    gallery.compact,
                    cx,
                )),
        );
    } else if online {
        let categories = qiniu::phone_categories();
        let selected = app.wallpaper_phone_category.min(categories.len() - 1);
        let mut selector = div()
            .id("wallpaper-phone-category-selector")
            .absolute()
            .left(px(gallery.content_left + 160.0))
            .top(px(gallery.source_top))
            .w(px(428.0))
            .h(px(source_height))
            .pl(px(4.0))
            .pr(px(4.0))
            .rounded_full()
            .border_1()
            .border_color(rgba(0x203944ff))
            .bg(rgba(0x081a21e6))
            .flex()
            .items_center();
        for (category, label) in categories.into_iter().enumerate() {
            selector = selector.child(wallpaper_phone_category_tab(
                category,
                label,
                selected == category,
                gallery.compact,
                cx,
            ));
        }
        root = root.child(selector);
    }

    if source == WallpaperSource::Curated {
        root = root.child(
            div()
                .absolute()
                .left(px(gallery.content_left - 2.0))
                .top(px(gallery.title_top))
                .child(
                    div()
                        .font_family("Noto Serif SC")
                        .text_size(px(if gallery.compact { 40.0 } else { 48.0 }))
                        .line_height(px(if gallery.compact { 50.0 } else { 60.0 }))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(EXHIBITION_INK))
                        .child(tr("山海之间")),
                ),
        );
        root = root.child(
            div()
                .absolute()
                .left(px(gallery.content_left + 2.0))
                .top(px(gallery.description_top))
                .flex()
                .items_center()
                .gap(px(25.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .size(px(5.0))
                                .rounded_full()
                                .bg(rgb(EXHIBITION_ACCENT)),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgba(0xbfd4d6d9))
                                .child(tr("山野辑 · 本期精选")),
                        ),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .text_color(rgba(0xbccfd0e6))
                        .child(tr(
                            "本期精选从网络收集、筛选精美图片；如有侵权，请联系删除。",
                        )),
                ),
        );
    } else {
        // Online deliberately has no oversized title; the compact source
        // notice stays directly above the imagery. 在线壁纸是唯一在线来源。
        let notice = tr(
            "在线壁纸图库 · 当前展示作者上传的已审核图片；原图读取与下载时校验大小和 SHA-256，手机端画廊使用在线预览图。原作版权归原作者所有，公开托管不等于放弃权利。",
        );
        let notice_top = gallery.title_top + if gallery.compact { 16.0 } else { 28.0 };
        root = root.child(
            div()
                .absolute()
                .left(px(gallery.content_left + 2.0))
                .right(px((width as f32 - gallery.content_right()).max(20.0)))
                .top(px(notice_top))
                .flex()
                .items_center()
                .gap(px(9.0))
                .child(
                    div()
                        .size(px(5.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(EXHIBITION_ACCENT)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .line_height(px(21.0))
                        .text_color(rgba(0xbccfd0e6))
                        .child(notice),
                ),
        );
    }

    let device_meta = match device {
        WallpaperDevice::Desktop => tfmt("电脑端 · {}", &[("", &(ratio.label()))]),
        WallpaperDevice::Phone if online => {
            let categories = qiniu::phone_categories();
            let category = app.wallpaper_phone_category.min(categories.len() - 1);
            let count = qiniu::phone_category_count(category);
            tfmt(
                "手机端 · {} · {} 张",
                &[("", &(categories[category])), ("", &count)],
            )
        }
        WallpaperDevice::Phone => device.label().to_owned(),
    };
    let mut header_actions = div()
        .absolute()
        .right(px(width as f32 - gallery.content_right()))
        .top(px(gallery.device_nav_top + 6.0))
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(0x93a6a1d9))
                .child(device_meta),
        );
    if online {
        header_actions = header_actions.child(
            div()
                .id("wallpaper-return-curated")
                .role(Role::Button)
                .aria_label(tr("返回山海之间本地壁纸"))
                .occlude()
                .cursor_pointer()
                .h(px(28.0))
                .px(px(13.0))
                .rounded_full()
                .border_1()
                .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x52)))
                .bg(rgba(0x0b222acc))
                .hover(|style| {
                    style
                        .bg(rgba(0x16343eee))
                        .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x99)))
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(0xbfd4d6e6))
                .child(tr("← 返回山海之间"))
                .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                    this.wallpaper_return_curated_click(cx);
                })),
        );
    }
    if app.wallpaper_developer_mode && source == WallpaperSource::Curated {
        if let Some((message, success)) = app.wallpaper_upload_feedback.as_ref() {
            header_actions = header_actions.child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(if *success {
                        with_alpha(EXHIBITION_ACCENT, 0xd9)
                    } else {
                        0xe7b7a6e0
                    }))
                    .child(message.clone()),
            );
        }
        let upload_label = if app.wallpaper_uploading {
            tr("正在导入…")
        } else {
            tr("＋ 上传壁纸")
        };
        header_actions = header_actions.child(
            div()
                .id("wallpaper-upload")
                .role(Role::Button)
                .aria_label(if app.wallpaper_uploading {
                    tr("正在上传本地壁纸")
                } else {
                    tr("上传本地壁纸")
                })
                .occlude()
                .cursor_pointer()
                .h(px(34.0))
                .px(px(15.0))
                .rounded_full()
                .border_1()
                .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0x66)))
                .bg(rgba(TITLEBAR_CONTROL_IDLE_FILL))
                .hover(|style| {
                    style
                        .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                        .border_color(rgba(with_alpha(EXHIBITION_ACCENT, 0xcc)))
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(0xf5f2e8e6))
                .child(upload_label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.wallpaper_upload_click(cx);
                })),
        );
    }
    root = root.child(header_actions);

    if total == 0 {
        let online_loading = online && app.qiniu_loading;
        let online_error = if online {
            app.qiniu_error.as_ref()
        } else {
            None
        };
        let (heading, detail, retry) = if online_loading {
            let detail = if device == WallpaperDevice::Phone {
                tr("正在读取已审核目录的手机壁纸缩略图；打开详情后会校验原始图片。")
            } else {
                tr("读取已审核原图并校验 SHA-256；首次预览需要一点时间。")
            };
            (
                tr("正在连接在线壁纸图库…").to_owned(),
                detail.to_owned(),
                false,
            )
        } else if let Some(error) = online_error {
            (
                tr("在线壁纸图库暂时无法访问").to_owned(),
                error.clone(),
                true,
            )
        } else if online {
            (
                tr("自托管图库暂时没有可显示的壁纸").to_owned(),
                tr("没有成功读取到可显示的壁纸；可以检查在线壁纸外链后重试。").to_owned(),
                true,
            )
        } else {
            (
                tr("本地壁纸尚未准备").to_owned(),
                tr("当前没有可显示的本地壁纸。").to_owned(),
                false,
            )
        };
        let mut state_card = div()
            .w(px(540.0))
            .py(px(30.0))
            .px(px(36.0))
            .rounded(px(24.0))
            .border_1()
            .border_color(rgba(0x27434ee6))
            .bg(rgba(0x0b1d24cc))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .font_family("Noto Serif SC")
                    .text_size(px(22.0))
                    .line_height(px(32.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .child(heading),
            )
            .child(
                div()
                    .mt(px(9.0))
                    .max_w(px(440.0))
                    .text_center()
                    .text_size(px(12.5))
                    .line_height(px(21.0))
                    .text_color(rgba(0xa9bfc3e6))
                    .child(detail),
            );
        if retry {
            state_card = state_card.child(
                div()
                    .id("online-wallpaper-retry")
                    .role(Role::Button)
                    .aria_label(tr("重试连接在线壁纸图库"))
                    .occlude()
                    .cursor_pointer()
                    .mt(px(17.0))
                    .h(px(32.0))
                    .px(px(17.0))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(0x73a8b5a6))
                    .bg(rgba(0x16333df0))
                    .hover(|style| style.bg(rgba(0x1d3d48f2)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .child(tr("重新连接"))
                    .on_click(cx.listener(StillApp::qiniu_retry_click)),
            );
        }
        root = root.child(
            div()
                .absolute()
                .left(px(gallery.content_left))
                .top(px(gallery.cards_top + 8.0))
                .w(px(gallery.content_width))
                .h(px(208.0))
                .flex()
                .items_center()
                .justify_center()
                .child(state_card),
        );
    }
    for (position, &index) in visible.iter().enumerate().take(page_end).skip(page_start) {
        let (stable_index, dom_key, title, caption, texture) = if online {
            let item = &app.qiniu_items[position];
            let caption = if let Some(category) = item.phone_category {
                let categories = qiniu::phone_categories();
                let category = categories.get(category).copied().unwrap_or("手机壁纸");
                let format = item
                    .file_type
                    .rsplit('/')
                    .next()
                    .unwrap_or("image")
                    .to_ascii_uppercase();
                tfmt(
                    "{} · {}×{} · {} · {} · 在线壁纸",
                    &[
                        ("", &category),
                        ("", &(item.width)),
                        ("", &(item.height)),
                        ("", &format),
                        ("", &(image_size_label(item.file_size))),
                    ],
                )
            } else {
                tfmt(
                    "{} · {} · {}×{} · {} · 在线壁纸",
                    &[
                        ("", &(item.artist)),
                        ("", &(item.date)),
                        ("", &(item.width)),
                        ("", &(item.height)),
                        ("", &(image_size_label(item.file_size))),
                    ],
                )
            };
            (
                position,
                format!("qiniu-{}", item.id),
                item.title.clone(),
                caption,
                app.qiniu_frames
                    .get(position)
                    .and_then(Option::as_ref)
                    .cloned(),
            )
        } else {
            let entry = &app.wallpapers[index];
            let texture = app
                .wallpaper_frames
                .get(index)
                .and_then(Option::as_ref)
                .map(|frame| match device {
                    WallpaperDevice::Desktop => match ratio {
                        WallpaperRatio::Wide16x9 => frame.gallery.clone(),
                        WallpaperRatio::Ultra21x9 => frame.ultrawide.clone(),
                    },
                    WallpaperDevice::Phone => frame.detail.clone(),
                });
            (
                index,
                index.to_string(),
                entry.title.clone(),
                entry.caption.clone(),
                texture,
            )
        };
        let hovered = app.wallpaper_hovered == Some(stable_index);
        let local_position = position - page_start;
        let rest_left = gallery.card_left(local_position);
        let rest_top = gallery.card_top(local_position);
        let rest_width = gallery.card_width;
        let rest_height = gallery.card_height;
        let aria_label = if online {
            tfmt(
                "打开在线壁纸详情：{title}。{caption}",
                &[("title", &title), ("caption", &caption)],
            )
        } else {
            tfmt(
                "打开壁纸细览：{title}。{caption}",
                &[("title", &title), ("caption", &caption)],
            )
        };
        let mut card = div()
            .id(SharedString::from(format!("wallpaper-card-{dom_key}")))
            .role(Role::Button)
            .aria_label(aria_label)
            .occlude()
            .cursor_pointer()
            .absolute()
            .left(px(rest_left))
            .top(px(rest_top))
            .w(px(rest_width))
            .h(px(rest_height))
            .rounded(px(WALLPAPER_CARD_RADIUS))
            .bg(rgb(0x10171a))
            .on_hover(cx.listener(move |this, hovered, _window, cx| {
                this.on_wallpaper_hover(stable_index, hovered, cx);
            }));
        if online {
            card = card.on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.qiniu_card_click(index, cx);
            }));
        } else {
            card = card.on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.wallpaper_card_click(index, cx);
            }));
        }
        if let Some(texture) = texture {
            card = card.child(
                img(texture)
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(if online && device == WallpaperDevice::Phone {
                        gpui::ObjectFit::Cover
                    } else {
                        gpui::ObjectFit::Fill
                    }),
            );
        }
        let spring = SpringAnimation::new(WALLPAPER_HOVER_SPRING)
            .to(if hovered { 1.0_f32 } else { 0.0_f32 })
            .with_epsilon(WALLPAPER_HOVER_EPSILON);
        let spring_card = card.with_spring(
            SharedString::from(format!("wallpaper-spring-{dom_key}")),
            spring,
            move |this, amount: f32| {
                let amount = amount.clamp(0.0, 1.0);
                let (left, top, width, height) =
                    wallpaper_hover_bounds(rest_left, rest_top, rest_width, rest_height, amount);
                this.absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .shadow(wallpaper_card_shadows(amount))
            },
        );
        let motion_card = div().absolute().left_0().top_0().child(spring_card);
        root = root.child(motion_card.with_animation(
            SharedString::from(format!("wallpaper-page-motion-{page_motion}-{dom_key}")),
            Animation::new(WALLPAPER_PAGE_MOTION_DURATION).with_easing(ease_out_quint()),
            move |card, progress| {
                let (offset, opacity) = wallpaper_page_motion(page_direction, progress);
                card.left(px(offset)).opacity(opacity)
            },
        ));

        // Only the title remains beneath each picture. Its old 16.5/16px
        // size is reduced by one third (11px / 10.67px); the aspect-ratio and
        // frame-index line has been removed for both desktop and phone cards.
        let label_top = rest_top + rest_height + gallery.label_offset;
        let title_size = wallpaper_gallery_title_size(device, gallery.compact);
        let label = div()
            .absolute()
            .left(px(rest_left + 3.0))
            .top(px(label_top))
            .child(
                div()
                    .font_family("Noto Sans SC Medium")
                    .text_size(px(title_size))
                    .line_height(px(if gallery.compact { 15.0 } else { 16.0 }))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(EXHIBITION_INK))
                    .max_w(px((rest_width - 6.0).max(1.0)))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title),
            );
        root = root.child(label.with_animation(
            SharedString::from(format!("wallpaper-page-label-{page_motion}-{dom_key}")),
            Animation::new(WALLPAPER_PAGE_MOTION_DURATION).with_easing(ease_out_quint()),
            move |label, progress| {
                let (offset, opacity) = wallpaper_page_motion(page_direction, progress);
                label.left(px(rest_left + 3.0 + offset)).opacity(opacity)
            },
        ));
    }

    if pages > 1 {
        let pager_left = panel.left as f32 + panel_w * 0.5 - 100.0;
        let can_previous = page > 0;
        let can_next = page + 1 < pages;
        let rows_on_page = (page_end - page_start)
            .div_ceil(gallery.columns.max(1))
            .max(1);
        let pager_top = gallery.cards_top
            + (rows_on_page - 1) as f32 * (gallery.card_height + gallery.row_gap)
            + gallery.card_height
            + 26.0;
        root = root.child(
            div()
                .absolute()
                .left(px(pager_left))
                .top(px(pager_top))
                .w(px(200.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(
                    round_button(
                        "wallpaper-page-previous",
                        Glyph::ChevronLeft,
                        &app.icons,
                        32.0,
                        16.0,
                        false,
                    )
                    .aria_label(tr("上一页壁纸"))
                    .opacity(if can_previous { 1.0 } else { 0.36 })
                    .on_click(cx.listener(StillApp::wallpaper_page_previous_click)),
                )
                .child(
                    div()
                        .min_w(px(108.0))
                        .text_center()
                        .font_family("Bahnschrift")
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xbfd4d6d9))
                        .child(format!("{:02} / {:02}", page + 1, pages)),
                )
                .child(
                    round_button(
                        "wallpaper-page-next",
                        Glyph::ChevronRight,
                        &app.icons,
                        32.0,
                        16.0,
                        false,
                    )
                    .aria_label(tr("下一页壁纸"))
                    .opacity(if can_next { 1.0 } else { 0.36 })
                    .on_click(cx.listener(StillApp::wallpaper_page_next_click)),
                ),
        );
    }

    root.into_any_element()
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct DetailArea {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct DetailGeometry {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    download_left: f32,
    download_top: f32,
}

#[allow(dead_code)]
fn detail_area(panel: layout::RectF) -> DetailArea {
    let panel_h = panel.height as f32;
    let title_top = panel.top as f32 + if panel_h < 800.0 { 78.0 } else { 98.0 };
    let top = title_top + 82.0;
    let bottom = panel.top as f32 + panel_h
        - WALLPAPER_DOWNLOAD_BUTTON_GAP
        - WALLPAPER_DOWNLOAD_BUTTON_SIZE
        - 24.0;
    let width = (panel.width as f32 - 80.0).clamp(300.0, 1248.0);
    DetailArea {
        left: panel.left as f32 + (panel.width as f32 - width) * 0.5,
        top,
        width,
        height: (bottom - top).max(1.0),
    }
}

/// Fit one loaded artwork image into the stage without changing its aspect.
/// The circular download control sits 22px below the realised image edge.
#[allow(dead_code)]
fn detail_geometry(panel: layout::RectF, image_width: f32, image_height: f32) -> DetailGeometry {
    let area = detail_area(panel);
    let image_width = if image_width.is_finite() {
        image_width.max(1.0)
    } else {
        1.0
    };
    let image_height = if image_height.is_finite() {
        image_height.max(1.0)
    } else {
        1.0
    };
    let scale = (area.width / image_width).min(area.height / image_height);
    let width = (image_width * scale).max(1.0);
    let height = (image_height * scale).max(1.0);
    let left = area.left + (area.width - width) * 0.5;
    let top = area.top + (area.height - height) * 0.5;
    DetailGeometry {
        left,
        top,
        width,
        height,
        download_left: left + (width - WALLPAPER_DOWNLOAD_BUTTON_SIZE) * 0.5,
        download_top: top + height + WALLPAPER_DOWNLOAD_BUTTON_GAP,
    }
}

fn image_size_label(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

#[allow(dead_code)]
fn width_right(panel: layout::RectF) -> f32 {
    panel.left as f32 + panel.width as f32 - 108.0
}

/// Cover-flow reading for online phone wallpapers. It deliberately mirrors the
/// original local "山海之间" detail: seven visible slots cycle through the four
/// covers on the current category page, with the active image in the centre
/// and a single download control 22px beneath it.
fn render_qiniu_phone_carousel_detail(
    app: &StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
    panel: layout::RectF,
) -> AnyElement {
    let gallery = wallpaper_layout(panel);
    let panel_left = panel.left as f32;
    let panel_top = panel.top as f32;
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let controls_left = panel.right() as f32 - 130.0;
    let title_left = gallery.content_left + 68.0;
    let title_top = gallery.title_top;
    let desktop = app.wallpaper_device == WallpaperDevice::Desktop;
    let categories = if desktop {
        qiniu::desktop_categories()
    } else {
        qiniu::phone_categories()
    };
    let category = app.wallpaper_phone_category.min(categories.len() - 1);
    let category_name = categories[category];
    let category_count = if desktop {
        qiniu::desktop_category_count(category)
    } else {
        qiniu::phone_category_count(category)
    };
    let total_items = app.qiniu_items.len();
    let cycle = total_items.max(1);
    let active = app.wallpaper_detail_index.min(cycle - 1);
    let detail_motion = app.wallpaper_detail_animation;
    let detail_direction = f32::from(app.wallpaper_detail_direction);

    let mut root = div()
        .id(if desktop {
            "still-online-desktop-carousel-root"
        } else {
            "still-online-phone-carousel-root"
        })
        .role(Role::Application)
        .aria_label(tr("静帧 STILL 壁纸环绕细览"))
        .track_focus(&app.focus_handle)
        .relative()
        .size_full()
        .text_color(rgb(EXHIBITION_INK));
    root = root
        .child(
            div()
                .id("qiniu-phone-detail-client-drag-surface")
                .absolute()
                .left(px(panel_left))
                .top(px(panel_top))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .id("qiniu-phone-detail-titlebar-drag")
                .absolute()
                .left(px(panel_left + 318.0))
                .top(px(panel_top + 8.0))
                .w(px((controls_left - 12.0 - (panel_left + 318.0)).max(1.0)))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel_left + 38.0))
                .top(px(panel_top + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(super::mode_nav::brand_tabs(
                    super::mode_nav::ModeNavActive::Wallpaper,
                    cx,
                )),
        );
    root = append_wallpaper_window_controls(
        root,
        app,
        window,
        "qiniu-phone-carousel-window-control",
        controls_left,
        panel_top + 18.0,
        cx,
    );
    root = root
        .child(
            round_button(
                "qiniu-phone-carousel-back",
                Glyph::ChevronLeft,
                &app.icons,
                42.0,
                18.0,
                false,
            )
            .aria_label(tr("返回在线壁纸"))
            .absolute()
            .left(px(gallery.content_left))
            .top(px(
                title_top + (WALLPAPER_DETAIL_TITLE_LINE_HEIGHT - 42.0) * 0.5
            ))
            .on_click(cx.listener(StillApp::wallpaper_back_click)),
        )
        .child(
            div()
                .absolute()
                .left(px(title_left))
                .top(px(title_top))
                .w(px(760.0))
                .child(
                    div()
                        .font_family("Noto Serif SC")
                        .text_size(px(WALLPAPER_DETAIL_TITLE_SIZE))
                        .line_height(px(WALLPAPER_DETAIL_TITLE_LINE_HEIGHT))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(EXHIBITION_INK))
                        .child(tr("山海之间")),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(title_left + 2.0))
                .top(px(title_top + 50.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .size(px(5.0))
                        .rounded_full()
                        .bg(rgb(EXHIBITION_ACCENT)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xbfd4d6d9))
                        .child(tfmt(
                            "山野辑 · {} · {} 张",
                            &[("", &category_name), ("", &category_count)],
                        )),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(title_left + 2.0))
                .top(px(title_top + 73.0))
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(rgba(0xbccfd0e6))
                .child(if desktop {
                    qiniu_desktop_category_description(category)
                } else {
                    qiniu_phone_category_description(category)
                }),
        );

    for (_, offset) in WALLPAPER_DETAIL_ORDER {
        let source = (active as i32 + offset).rem_euclid(cycle as i32) as usize;
        let Some(item) = app.qiniu_items.get(source) else {
            continue;
        };
        let slot = if desktop {
            wallpaper_desktop_detail_slot(panel, offset)
        } else {
            wallpaper_detail_slot(panel, offset)
        };
        let selected = offset == 0;
        let mut card = div()
            .id(SharedString::from(format!("qiniu-carousel-slot-{offset}")))
            .absolute()
            .left(px(slot.left))
            .top(px(slot.top))
            .w(px(slot.width))
            .h(px(slot.height))
            .rounded(px(slot.radius))
            .overflow_hidden()
            .bg(rgb(0x10171a))
            .opacity(slot.opacity)
            .shadow(wallpaper_card_shadows(if selected { 0.55 } else { 0.08 }));
        if !selected {
            card = card
                .role(Role::Button)
                .aria_label(tfmt("把壁纸「{}」移到中央", &[("", &(item.title))]))
                .occlude()
                .cursor_pointer()
                .hover(|style| style.opacity((slot.opacity + 0.16).min(1.0)))
                .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                    this.qiniu_detail_select(source, cx);
                }));
        }
        if let Some(frame) = app.qiniu_frames.get(source).and_then(Option::as_ref) {
            card = card.child(
                img(frame.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }
        root = root.child(card.with_animation(
            SharedString::from(format!("qiniu-carousel-motion-{detail_motion}-{offset}")),
            Animation::new(WALLPAPER_DETAIL_MOTION_DURATION).with_easing(ease_out_quint()),
            move |card, progress| {
                let (left, opacity) = wallpaper_detail_motion(&slot, detail_direction, progress);
                card.left(px(left)).opacity(opacity)
            },
        ));
    }

    if let Some(active_item) = app.qiniu_items.get(active) {
        let main_slot = if desktop {
            wallpaper_desktop_detail_slot(panel, 0)
        } else {
            wallpaper_detail_slot(panel, 0)
        };
        let (download_left, download_top) = wallpaper_detail_download_origin(&main_slot);
        let feedback = app
            .wallpaper_download_feedback
            .and_then(|(index, success)| (index == active).then_some(success));
        let pending = app.wallpaper_download_pending == Some(active);
        let active_button =
            wallpaper_download_active(app.wallpaper_download_hovered, pending, feedback.is_some());
        root = root.child(
            round_button(
                "qiniu-carousel-download",
                Glyph::Download,
                &app.icons,
                WALLPAPER_DOWNLOAD_BUTTON_SIZE,
                21.0,
                active_button,
            )
            .aria_label(match feedback {
                _ if pending => tfmt("正在下载壁纸原图：{}", &[("", &(active_item.title))]),
                Some(true) => tfmt("再次下载壁纸原图：{}", &[("", &(active_item.title))]),
                Some(false) => tfmt("重试下载壁纸原图：{}", &[("", &(active_item.title))]),
                None => tfmt("下载壁纸原图：{}", &[("", &(active_item.title))]),
            })
            .absolute()
            .left(px(download_left))
            .top(px(download_top))
            .opacity(if pending {
                0.82
            } else if feedback == Some(false) {
                0.72
            } else if app.qiniu_detail_loading && app.qiniu_detail_bytes.is_none() {
                0.58
            } else {
                1.0
            })
            .on_hover(cx.listener(|this, hovered, _window, cx| {
                this.on_wallpaper_download_hover(hovered, cx);
            }))
            .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                this.qiniu_download_click(active, cx);
            })),
        );
    }
    root = root.child(wallpaper_network_notice(panel));
    root.into_any_element()
}

#[allow(dead_code)]
fn render_qiniu_detail(
    app: &StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
    panel: layout::RectF,
) -> AnyElement {
    let gallery = wallpaper_layout(panel);
    let panel_left = panel.left as f32;
    let panel_top = panel.top as f32;
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let controls_left = panel.right() as f32 - 130.0;
    let title_left = gallery.content_left + 68.0;
    let title_top = gallery.title_top;
    let position = app.wallpaper_detail_index;
    let item = app.qiniu_items.get(position);
    let mut root = div()
        .id("still-qiniu-detail-root")
        .role(Role::Application)
        .aria_label(tr("静帧 STILL 在线壁纸详情"))
        .track_focus(&app.focus_handle)
        .relative()
        .size_full()
        .text_color(rgb(EXHIBITION_INK));
    root = root
        .child(
            div()
                .id("qiniu-detail-client-drag-surface")
                .absolute()
                .left(px(panel_left))
                .top(px(panel_top))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .id("qiniu-detail-titlebar-drag")
                .absolute()
                .left(px(panel_left + 318.0))
                .top(px(panel_top + 8.0))
                .w(px((controls_left - 12.0 - (panel_left + 318.0)).max(1.0)))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel_left + 38.0))
                .top(px(panel_top + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(super::mode_nav::brand_tabs(
                    super::mode_nav::ModeNavActive::Wallpaper,
                    cx,
                )),
        );
    root = append_wallpaper_window_controls(
        root,
        app,
        window,
        "qiniu-detail-window-control",
        controls_left,
        panel_top + 18.0,
        cx,
    );
    let title = match item {
        Some(entry) if entry.phone_category.is_some() => {
            let categories = qiniu::phone_categories();
            let category = categories
                .get(entry.phone_category.unwrap_or_default())
                .copied()
                .unwrap_or("手机壁纸");
            tfmt(
                "手机壁纸 · {} · {}",
                &[("", &category), ("", &(entry.title.as_str()))],
            )
        }
        Some(entry) => tfmt("在线壁纸 · {}", &[("", &(entry.title.as_str()))]),
        None => tfmt("在线壁纸 · {}", &[("", &tr("已移除"))]),
    };
    root = root
        .child(
            round_button(
                "qiniu-detail-back",
                Glyph::ChevronLeft,
                &app.icons,
                42.0,
                18.0,
                false,
            )
            .aria_label(tr("返回在线壁纸"))
            .absolute()
            .left(px(gallery.content_left))
            .top(px(
                title_top + (WALLPAPER_DETAIL_TITLE_LINE_HEIGHT - 42.0) * 0.5
            ))
            .on_click(cx.listener(StillApp::wallpaper_back_click)),
        )
        .child(
            div()
                .absolute()
                .left(px(title_left))
                .top(px(title_top))
                .w(px(760.0))
                .child(
                    div()
                        .font_family("Bahnschrift")
                        .text_size(px(WALLPAPER_DETAIL_TITLE_SIZE))
                        .line_height(px(WALLPAPER_DETAIL_TITLE_LINE_HEIGHT))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                ),
        );
    if let Some(item) = item {
        let metadata_width =
            (panel.left as f32 + panel.width as f32 - 108.0 - title_left).max(240.0);
        let format = item
            .file_type
            .rsplit('/')
            .next()
            .unwrap_or("image")
            .to_ascii_uppercase();
        let primary = if let Some(category) = item.phone_category {
            let categories = qiniu::phone_categories();
            let category = categories.get(category).copied().unwrap_or("手机壁纸");
            tfmt(
                "{} · {}×{} · {} · {} · 在线壁纸",
                &[
                    ("", &category),
                    ("", &(item.width)),
                    ("", &(item.height)),
                    ("", &format),
                    ("", &(image_size_label(item.file_size))),
                ],
            )
        } else {
            tfmt(
                "作者 {} · 年代 {} · {}×{} · {} · {} · 在线壁纸",
                &[
                    ("", &(item.artist)),
                    ("", &(item.date)),
                    ("", &(item.width)),
                    ("", &(item.height)),
                    ("", &format),
                    ("", &(image_size_label(item.file_size))),
                ],
            )
        };
        root = root
            .child(
                div()
                    .absolute()
                    .left(px(title_left))
                    .top(px(title_top + 43.0))
                    .w(px(metadata_width))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgba(0xbccfd0e6))
                    .child(primary),
            )
            .child(
                div()
                    .absolute()
                    .left(px(title_left))
                    .top(px(title_top + 62.0))
                    .w(px((metadata_width - 390.0).max(120.0)))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(rgba(0x9bb4b8d9))
                    .child(tr(
                        "已审核自托管目录 · 下载时校验 SHA-256 · 不写入本地壁纸库",
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(width_right(panel) - 370.0))
                    .w(px(370.0))
                    .top(px(title_top + 62.0))
                    .whitespace_nowrap()
                    .text_right()
                    .text_size(px(11.0))
                    .line_height(px(16.0))
                    .text_color(rgba(0x9bb4b8d9))
                    .child(tr("版权归原作者所有 · 仅提供托管")),
            );
    }
    let area = detail_area(panel);
    if let Some(item) = item
        && let Some((ready_position, image)) = app.qiniu_detail_image.as_ref()
        && *ready_position == position
    {
        let texture_width = image.size(0).width.0.max(1) as f32;
        let texture_height = image.size(0).height.0.max(1) as f32;
        let geometry = detail_geometry(panel, texture_width, texture_height);
        root = root.child(
            div()
                .id("qiniu-detail-image")
                .absolute()
                .left(px(geometry.left))
                .top(px(geometry.top))
                .w(px(geometry.width))
                .h(px(geometry.height))
                .rounded(px(18.0))
                .overflow_hidden()
                .bg(rgb(0x10171a))
                .shadow(wallpaper_card_shadows(0.55))
                .child(
                    img(image.clone())
                        .size_full()
                        .object_fit(gpui::ObjectFit::Fill),
                ),
        );
        let feedback = app
            .wallpaper_download_feedback
            .and_then(|(feedback_index, success)| (feedback_index == position).then_some(success));
        let pending = app.wallpaper_download_pending == Some(position);
        let active =
            wallpaper_download_active(app.wallpaper_download_hovered, pending, feedback.is_some());
        root = root.child(
            round_button(
                "qiniu-detail-download",
                Glyph::Download,
                &app.icons,
                WALLPAPER_DOWNLOAD_BUTTON_SIZE,
                21.0,
                active,
            )
            .aria_label(match feedback {
                _ if pending => tfmt("正在下载壁纸原图：{}", &[("", &(item.title))]),
                Some(true) => tfmt("再次下载壁纸原图：{}", &[("", &(item.title))]),
                Some(false) => tfmt("重试下载壁纸原图：{}", &[("", &(item.title))]),
                None => tfmt("下载壁纸原图：{}", &[("", &(item.title))]),
            })
            .absolute()
            .left(px(geometry.download_left))
            .top(px(geometry.download_top))
            .opacity(if pending {
                0.82
            } else if feedback == Some(false) {
                0.72
            } else {
                1.0
            })
            .on_hover(cx.listener(|this, hovered, _window, cx| {
                this.on_wallpaper_download_hover(hovered, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.qiniu_download_click(position, cx);
            })),
        );
    } else {
        let (heading, detail, retry) = if app.qiniu_detail_loading {
            (
                tr("正在载入在线壁纸原图…").to_owned(),
                tr("正在读取壁纸原始图片并校验大小与 SHA-256；仅保留当前详情所需内容。").to_owned(),
                false,
            )
        } else if let Some(error) = app.qiniu_detail_error.as_ref() {
            (tr("壁纸原图暂时无法载入").to_owned(), error.clone(), true)
        } else {
            (
                tr("壁纸详情暂不可用").to_owned(),
                tr("当前没有可显示的壁纸，可以返回后重试。").to_owned(),
                true,
            )
        };
        let mut card = div()
            .w(px(540.0))
            .py(px(30.0))
            .px(px(36.0))
            .rounded(px(24.0))
            .border_1()
            .border_color(rgba(0x27434ee6))
            .bg(rgba(0x0b1d24cc))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .font_family("Noto Serif SC")
                    .text_size(px(22.0))
                    .line_height(px(32.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(heading),
            )
            .child(
                div()
                    .mt(px(9.0))
                    .max_w(px(440.0))
                    .text_center()
                    .text_size(px(12.5))
                    .line_height(px(21.0))
                    .text_color(rgba(0xa9bfc3e6))
                    .child(detail),
            );
        if retry {
            card = card.child(
                div()
                    .id("qiniu-detail-retry")
                    .role(Role::Button)
                    .aria_label(tr("重试载入在线壁纸原图"))
                    .occlude()
                    .cursor_pointer()
                    .mt(px(17.0))
                    .h(px(32.0))
                    .px(px(17.0))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(0x73a8b5a6))
                    .bg(rgba(0x16333df0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr("重新载入"))
                    .on_click(cx.listener(StillApp::qiniu_detail_retry_click)),
            );
        }
        root = root.child(
            div()
                .absolute()
                .left(px(area.left))
                .top(px(area.top))
                .w(px(area.width))
                .h(px(area.height))
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        );
    }
    root.into_any_element()
}

fn render_wallpaper_detail(
    app: &StillApp,
    window: &mut Window,
    cx: &mut Context<StillApp>,
    panel: layout::RectF,
    gallery: WallpaperLayout,
) -> AnyElement {
    let panel_left = panel.left as f32;
    let panel_top = panel.top as f32;
    let panel_w = panel.width as f32;
    let panel_h = panel.height as f32;
    let controls_left = panel.right() as f32 - 130.0;
    let visible = visible_wallpaper_indices(app);
    let total = visible.len().max(1);
    let active_position = visible
        .iter()
        .position(|index| *index == app.wallpaper_detail_index)
        .unwrap_or(0);
    let active = visible.get(active_position).copied().unwrap_or(0);
    let title_left = gallery.content_left + 68.0;
    let title_top = gallery.title_top;
    let mut root = div()
        .id("still-wallpaper-detail-root")
        .role(Role::Application)
        .aria_label(tr("静帧 STILL 壁纸环绕细览"))
        .track_focus(&app.focus_handle)
        .relative()
        .size_full()
        .text_color(rgb(EXHIBITION_INK));

    root = root
        .child(
            div()
                .id("wallpaper-detail-client-drag-surface")
                .absolute()
                .left(px(panel_left))
                .top(px(panel_top))
                .w(px(panel_w))
                .h(px(panel_h))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .id("wallpaper-detail-titlebar-drag")
                .absolute()
                .left(px(panel_left + 318.0))
                .top(px(panel_top + 8.0))
                .w(px((controls_left - 12.0 - (panel_left + 318.0)).max(1.0)))
                .h(px(42.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(StillApp::titlebar_mouse_down),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(panel_left + 38.0))
                .top(px(panel_top + 18.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .child(super::mode_nav::brand_tabs(
                    super::mode_nav::ModeNavActive::Wallpaper,
                    cx,
                )),
        );
    root = append_wallpaper_window_controls(
        root,
        app,
        window,
        "wallpaper-detail-window-control",
        controls_left,
        panel_top + 18.0,
        cx,
    );

    root = root
        .child(
            round_button(
                "wallpaper-detail-back",
                Glyph::ChevronLeft,
                &app.icons,
                42.0,
                18.0,
                false,
            )
            .aria_label(tr("返回壁纸画廊"))
            .absolute()
            .left(px(gallery.content_left))
            // 40px title line-box and 42px round button share the same center.
            .top(px(
                title_top + (WALLPAPER_DETAIL_TITLE_LINE_HEIGHT - 42.0) * 0.5
            ))
            .on_click(cx.listener(StillApp::wallpaper_back_click)),
        )
        .child(
            div()
                .absolute()
                .left(px(title_left))
                .top(px(title_top))
                .w(px(760.0))
                .child(
                    div()
                        .font_family("Noto Serif SC")
                        .text_size(px(WALLPAPER_DETAIL_TITLE_SIZE))
                        .line_height(px(WALLPAPER_DETAIL_TITLE_LINE_HEIGHT))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(EXHIBITION_INK))
                        .child(tr("山海之间")),
                ),
        );

    root = root
        .child(
            div()
                .absolute()
                .left(px(title_left + 2.0))
                .top(px(title_top + 50.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .size(px(5.0))
                        .rounded_full()
                        .bg(rgb(EXHIBITION_ACCENT)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xbfd4d6d9))
                        .child(tr("山野辑 · 全部壁纸")),
                ),
        )
        .child(
            div()
                .absolute()
                .left(px(title_left + 2.0))
                .top(px(title_top + 73.0))
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(rgba(0xbccfd0e6))
                .child(tr(
                    "山雾、潮声、树林与光，都在这里。中央是正在看的主图，左右两侧依次退后，可以循环切换。",
                )),
        );

    let detail_motion = app.wallpaper_detail_animation;
    let detail_direction = f32::from(app.wallpaper_detail_direction);
    for (_, offset) in WALLPAPER_DETAIL_ORDER {
        let source_position = (active_position as i32 + offset).rem_euclid(total as i32) as usize;
        let source = visible.get(source_position).copied().unwrap_or(0);
        let entry = &app.wallpapers[source];
        let slot = wallpaper_detail_slot(panel, offset);
        let selected = offset == 0;
        let mut card = div()
            .id(SharedString::from(format!(
                "wallpaper-detail-slot-{offset}"
            )))
            .absolute()
            .left(px(slot.left))
            .top(px(slot.top))
            .w(px(slot.width))
            .h(px(slot.height))
            .rounded(px(slot.radius))
            .bg(rgb(0x10171a))
            .opacity(slot.opacity)
            .shadow(wallpaper_card_shadows(if selected { 0.55 } else { 0.08 }));
        if !selected {
            card = card
                .role(Role::Button)
                .aria_label(tfmt("把壁纸「{}」移到中央", &[("", &(entry.title))]))
                .occlude()
                .cursor_pointer()
                .hover(|style| style.opacity((slot.opacity + 0.16).min(1.0)))
                .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _window, cx| {
                    this.wallpaper_detail_select(source, cx);
                }));
        }
        if let Some(frame) = app.wallpaper_frames.get(source).and_then(Option::as_ref) {
            card = card.child(
                img(frame.detail.clone())
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Fill),
            );
        }
        root = root.child(card.with_animation(
            SharedString::from(format!("wallpaper-detail-motion-{detail_motion}-{offset}")),
            Animation::new(WALLPAPER_DETAIL_MOTION_DURATION).with_easing(ease_out_quint()),
            move |card, progress| {
                let (left, opacity) = wallpaper_detail_motion(&slot, detail_direction, progress);
                card.left(px(left)).opacity(opacity)
            },
        ));
    }

    let active_entry = &app.wallpapers[active];
    let main_slot = wallpaper_detail_slot(panel, 0);
    let (download_left, download_top) = wallpaper_detail_download_origin(&main_slot);
    let download_feedback = app
        .wallpaper_download_feedback
        .and_then(|(feedback_index, success)| (feedback_index == active).then_some(success));
    let download_pending = app.wallpaper_download_pending == Some(active);
    let download_active = wallpaper_download_active(
        app.wallpaper_download_hovered,
        download_pending,
        download_feedback.is_some(),
    );
    let download_opacity = if download_pending {
        0.82
    } else if download_feedback == Some(false) {
        0.72
    } else {
        1.0
    };
    root = root.child(
        round_button(
            "wallpaper-detail-download",
            Glyph::Download,
            &app.icons,
            WALLPAPER_DOWNLOAD_BUTTON_SIZE,
            21.0,
            download_active,
        )
        .aria_label(match download_feedback {
            _ if download_pending => tfmt("正在选择下载文件夹：{}", &[("", &(active_entry.title))]),
            Some(true) => tfmt("再次下载壁纸：{}", &[("", &(active_entry.title))]),
            Some(false) => tfmt("重试下载壁纸：{}", &[("", &(active_entry.title))]),
            None => tfmt("下载壁纸：{}", &[("", &(active_entry.title))]),
        })
        .absolute()
        .left(px(download_left))
        .top(px(download_top))
        .opacity(download_opacity)
        .on_hover(cx.listener(|this, hovered, _window, cx| {
            this.on_wallpaper_download_hover(hovered, cx);
        }))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.download_wallpaper_click(active, cx);
        })),
    );

    root.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel_1600() -> layout::RectF {
        layout::soft(1600.0, 1000.0, false, false, 1.5).panel
    }

    #[test]
    fn wallpaper_layout_is_centred_and_four_cards_never_overlap() {
        let panel = panel_1600();
        let gallery = wallpaper_layout(panel);
        assert!((gallery.content_width - 1040.0).abs() < 0.01);
        assert!((gallery.card_width - 248.0).abs() < 0.01);
        assert!((gallery.card_height - 476.0).abs() < 0.01);
        let left_margin = gallery.content_left - panel.left as f32;
        let right_margin = panel.right() as f32 - gallery.content_right();
        assert!((left_margin - right_margin).abs() < 0.01);
        for index in 1..WALLPAPER_DETAIL_LAYOUT_CARDS {
            let previous = gallery.card_left(index - 1) + gallery.card_width;
            assert!((gallery.card_left(index) - previous - gallery.card_gap).abs() < 0.01);
        }
        let last_right = gallery.card_left(WALLPAPER_DETAIL_LAYOUT_CARDS - 1) + gallery.card_width;
        assert!((last_right - gallery.content_right()).abs() < 0.01);
        assert!(gallery.cards_top + gallery.card_height < panel.bottom() as f32);
    }

    #[test]
    fn compact_wallpaper_layout_keeps_cards_inside_the_panel() {
        let panel = layout::soft(1280.0, 760.0, false, false, 1.5).panel;
        let gallery = wallpaper_layout(panel);
        assert!(gallery.card_width > 180.0);
        assert!(gallery.card_height >= 240.0);
        assert!(gallery.cards_top + gallery.card_height < panel.bottom() as f32);
        assert!(
            gallery.card_left(WALLPAPER_DETAIL_LAYOUT_CARDS - 1) + gallery.card_width
                <= panel.right() as f32
        );
    }

    #[test]
    fn redesigned_gallery_uses_device_shaped_frames_and_keeps_captions_inside() {
        assert!(
            (wallpaper_gallery_title_size(WallpaperDevice::Desktop, false) - 16.5 * 2.0 / 3.0)
                .abs()
                < f32::EPSILON
        );
        assert!(
            (wallpaper_gallery_title_size(WallpaperDevice::Desktop, true) - 15.0 * 2.0 / 3.0).abs()
                < f32::EPSILON
        );
        assert!(
            (wallpaper_gallery_title_size(WallpaperDevice::Phone, false) - 16.0 * 2.0 / 3.0).abs()
                < f32::EPSILON
        );
        let panel = panel_1600();
        let desktop =
            wallpaper_gallery_layout(panel, WallpaperDevice::Desktop, WallpaperRatio::Wide16x9);
        assert_eq!(desktop.columns, 3);
        assert!((desktop.card_width / desktop.card_height - 16.0 / 9.0).abs() < 0.001);
        assert!(desktop.card_left(2) + desktop.card_width <= desktop.content_right() + 0.01);
        let desktop_last_caption =
            desktop.card_top(3) + desktop.card_height + desktop.label_offset + 16.0;
        assert!(desktop_last_caption < panel.bottom() as f32);

        let ultra =
            wallpaper_gallery_layout(panel, WallpaperDevice::Desktop, WallpaperRatio::Ultra21x9);
        assert_eq!(ultra.columns, 3);
        assert!((ultra.card_width / ultra.card_height - 21.0 / 9.0).abs() < 0.001);
        assert!(ultra.card_height < desktop.card_height);
        assert!(
            ultra.card_top(3) + ultra.card_height + ultra.label_offset + 16.0
                < panel.bottom() as f32
        );

        let phone =
            wallpaper_gallery_layout(panel, WallpaperDevice::Phone, WallpaperRatio::Wide16x9);
        assert_eq!(phone.columns, 5);
        assert!(
            (phone.card_width / phone.card_height
                - WALLPAPER_CARD_TEXTURE_WIDTH as f32 / WALLPAPER_CARD_TEXTURE_HEIGHT as f32)
                .abs()
                < 0.001
        );
        assert!(phone.card_left(4) + phone.card_width <= phone.content_right() + 0.01);
        let phone_last_caption = phone.card_top(4) + phone.card_height + phone.label_offset + 16.0;
        assert!(phone_last_caption < panel.bottom() as f32);

        // A common 1600×900-class work area leaves the panel about 905px high:
        // the medium rhythm still shows both desktop rows with complete meta.
        let medium_panel = layout::RectF {
            left: 38.0,
            top: 48.0,
            width: 1524.0,
            height: 905.0,
        };
        let medium = wallpaper_gallery_layout(
            medium_panel,
            WallpaperDevice::Desktop,
            WallpaperRatio::Wide16x9,
        );
        assert_eq!(medium.columns, 3);
        assert!((medium.card_width - 384.0).abs() < 0.01);
        assert!(
            medium.card_top(3) + medium.card_height + medium.label_offset + 16.0
                < medium_panel.bottom() as f32
        );

        // Short windows switch to a single six-card desktop row / five-card
        // phone row rather than clipping a second line of pictures.
        let compact_panel = layout::soft(1280.0, 760.0, false, false, 1.5).panel;
        let short_desktop = wallpaper_gallery_layout(
            compact_panel,
            WallpaperDevice::Desktop,
            WallpaperRatio::Wide16x9,
        );
        let short_phone = wallpaper_gallery_layout(
            compact_panel,
            WallpaperDevice::Phone,
            WallpaperRatio::Wide16x9,
        );
        assert!(short_desktop.compact);
        assert_eq!(short_desktop.columns, 6);
        assert_eq!(short_desktop.card_top(5), short_desktop.cards_top);
        assert!(
            short_desktop.card_left(5) + short_desktop.card_width
                <= short_desktop.content_right() + 0.01
        );
        let short_phone_caption =
            short_phone.card_top(4) + short_phone.card_height + short_phone.label_offset + 15.0;
        assert!(
            short_phone_caption < compact_panel.bottom() as f32,
            "phone caption {short_phone_caption} panel bottom {} card {:?}",
            compact_panel.bottom(),
            short_phone
        );
    }

    #[test]
    fn built_in_wallpaper_placeholders_have_distinct_assets_and_titles() {
        let mut files: Vec<_> = WALLPAPERS.iter().map(|spec| spec.file).collect();
        files.sort_unstable();
        files.dedup();
        assert_eq!(files.len(), WALLPAPER_COUNT);
        assert_eq!(WALLPAPERS[0].title, "雾还没醒");
        assert_eq!(WALLPAPERS[1].title, "潮汐之间");
        assert_eq!(WALLPAPERS[2].title, "走入绿色");
        assert_eq!(WALLPAPERS[3].title, "光的形状");
        assert!(WALLPAPERS.iter().all(|spec| spec.phone));
        assert_eq!(CURATED_FRAME_LABELS.len(), WALLPAPER_COUNT);
    }

    #[test]
    fn composed_textures_stay_scrim_free_for_desktop_and_phone() {
        let source_w = 360usize;
        let source_h = 240usize;
        let mut source_rgba = Vec::with_capacity(source_w * source_h * 4);
        for _ in 0..source_w * source_h {
            source_rgba.extend_from_slice(&[160, 180, 200, 255]);
        }
        let source = super::super::render_image_from_rgba(source_w, source_h, source_rgba);
        for (width, height) in [(160usize, 90usize), (168, 72), (100, 190)] {
            let texture = compose_wallpaper_texture(&source, width, height, 12.0)
                .expect("clean rounded texture");
            let size = texture.size(0);
            assert_eq!(size.width.0 as usize, width);
            assert_eq!(size.height.0 as usize, height);
            let bytes = texture.as_bytes(0).expect("rounded BGRA");
            let alpha = |x: usize, y: usize| bytes[(y * width + x) * 4 + 3];
            for (x, y) in [
                (0, 0),
                (width - 1, 0),
                (0, height - 1),
                (width - 1, height - 1),
            ] {
                assert_eq!(alpha(x, y), 0, "outside rounded corner ({x},{y})");
            }
            let (mid_x, mid_y) = (width / 2, height / 2);
            assert!(alpha(mid_x, 0) >= 254);
            assert!(alpha(width - 1, mid_y) >= 254);
            assert!(alpha(mid_x, height - 1) >= 254);
            assert!(alpha(0, mid_y) >= 254);
            // Both ends keep the source RGB untouched: gallery captions now
            // sit below the picture, so neither texture may bake a scrim.
            for y in [height / 6, height - 2] {
                let offset = (y * width + mid_x) * 4;
                assert_eq!(bytes[offset + 2], 160);
                assert_eq!(bytes[offset + 1], 180);
                assert_eq!(bytes[offset], 200);
            }
        }
    }

    #[test]
    fn hover_grows_from_bottom_centre_without_overlapping_the_next_card() {
        let rest = (280.0_f32, 246.0_f32, 248.0_f32, 476.0_f32);
        assert_eq!(
            wallpaper_hover_bounds(rest.0, rest.1, rest.2, rest.3, 0.0),
            rest
        );
        let (left, top, width, height) =
            wallpaper_hover_bounds(rest.0, rest.1, rest.2, rest.3, 1.0);
        assert!(width > rest.2 && height > rest.3);
        assert!((left + width * 0.5 - (rest.0 + rest.2 * 0.5)).abs() < 0.001);
        assert!(((rest.1 + rest.3) - (top + height) - WALLPAPER_HOVER_LIFT).abs() < 0.001);
        // Full hover uses (width - rest_width)/2 per side ≈1.1px, below the 8px
        // half-gap to the neighbouring resting card.
        assert!(rest.0 - left < 8.0);
    }

    #[test]
    fn gallery_and_coverflow_motion_start_softly_and_end_at_exact_geometry() {
        let (right_start, right_alpha) = wallpaper_page_motion(1.0, 0.0);
        let (left_start, _) = wallpaper_page_motion(-1.0, 0.0);
        assert_eq!(right_start, WALLPAPER_PAGE_MOTION_TRAVEL);
        assert_eq!(left_start, -WALLPAPER_PAGE_MOTION_TRAVEL);
        assert_eq!(right_alpha, 0.35);
        assert_eq!(wallpaper_page_motion(1.0, 1.0), (0.0, 1.0));
        assert_eq!(wallpaper_page_motion(1.0, 4.0), (0.0, 1.0));

        let panel = panel_1600();
        let slot = wallpaper_detail_slot(panel, 0);
        let (fade_left, fade_alpha) = wallpaper_detail_motion(&slot, 0.0, 0.0);
        assert_eq!(fade_left, slot.left);
        assert!((fade_alpha - slot.opacity * 0.55).abs() < 0.0001);
        let (right_left, _) = wallpaper_detail_motion(&slot, 1.0, 0.0);
        let (left_left, _) = wallpaper_detail_motion(&slot, -1.0, 0.0);
        assert!((right_left - slot.left - WALLPAPER_DETAIL_MOTION_TRAVEL).abs() < 0.001);
        assert!((left_left - slot.left + WALLPAPER_DETAIL_MOTION_TRAVEL).abs() < 0.001);
        let (settled_left, settled_alpha) = wallpaper_detail_motion(&slot, 1.0, 1.0);
        assert_eq!(settled_left, slot.left);
        assert_eq!(settled_alpha, slot.opacity);
    }

    #[test]
    fn detail_coverflow_has_seven_ordered_slots_inside_the_panel() {
        let panel = panel_1600();
        let center = wallpaper_detail_slot(panel, 0);
        assert!((center.width - WALLPAPER_DETAIL_WIDTH).abs() < 0.01);
        assert_eq!(center.width, 233.0);
        assert_eq!(center.height, 447.0);
        let center_axis = center.top + center.height * 0.5;
        let panel_axis = panel.top as f32 + panel.height as f32 * 0.5;
        assert!(
            (center_axis - panel_axis).abs() < 0.001,
            "cover-flow axis {center_axis} must equal panel center {panel_axis}"
        );
        assert_eq!(WALLPAPER_DETAIL_ORDER.len(), 7);
        for (depth, offset) in WALLPAPER_DETAIL_ORDER {
            let slot = wallpaper_detail_slot(panel, offset);
            assert_eq!(offset.unsigned_abs() as usize, depth);
            assert!(slot.width <= center.width + 0.01);
            assert!(slot.left >= panel.left as f32);
            assert!(slot.left + slot.width <= panel.right() as f32);
            assert!(slot.top >= panel.top as f32);
            assert!(slot.top + slot.height < panel.top as f32 + panel.height as f32);
            assert!(
                (slot.top + slot.height * 0.5 - center_axis).abs() < f32::EPSILON,
                "every cover-flow slot shares the central horizontal axis"
            );
            if depth > 0 {
                assert!(slot.width < center.width);
                assert!(slot.opacity < 1.0);
            }
        }
        assert_eq!((0usize + 1) % WALLPAPER_PHONE_PAGE_SIZE, 1);
        assert_eq!(
            (0usize + WALLPAPER_PHONE_PAGE_SIZE - 1) % WALLPAPER_PHONE_PAGE_SIZE,
            3
        );
        let (button_left, button_top) = wallpaper_detail_download_origin(&center);
        assert!(
            ((button_left + WALLPAPER_DOWNLOAD_BUTTON_SIZE * 0.5)
                - (center.left + center.width * 0.5))
                .abs()
                < 0.001
        );
        assert!(
            (button_top - (center.top + center.height + WALLPAPER_DOWNLOAD_BUTTON_GAP)).abs()
                < 0.001
        );
        assert!(
            button_top + WALLPAPER_DOWNLOAD_BUTTON_SIZE < panel.top as f32 + panel.height as f32
        );
        let title_center = WALLPAPER_DETAIL_TITLE_LINE_HEIGHT * 0.5;
        let back_center = (WALLPAPER_DETAIL_TITLE_LINE_HEIGHT - 42.0) * 0.5 + 42.0 * 0.5;
        assert!((title_center - back_center).abs() < f32::EPSILON);
        assert!((WALLPAPER_DETAIL_TITLE_SIZE - 50.0 * 2.0 / 3.0).abs() < 0.05);
        assert!(wallpaper_download_active(true, false, true));
        assert!(wallpaper_download_active(true, true, false));
        assert!(!wallpaper_download_active(false, false, true));
        assert!(!wallpaper_download_active(false, true, false));
    }

    #[test]
    fn detail_geometry_preserves_artwork_aspect_and_keeps_download_below_image() {
        for panel in [
            panel_1600(),
            layout::soft(1280.0, 760.0, false, false, 1.5).panel,
        ] {
            let area = detail_area(panel);
            assert!(area.top > panel.top as f32);
            assert!(area.top + area.height < panel.top as f32 + panel.height as f32);
            for (source_width, source_height) in
                [(1600.0, 900.0), (900.0, 1600.0), (3200.0, 1200.0)]
            {
                let geometry = detail_geometry(panel, source_width, source_height);
                assert!(
                    ((geometry.width / geometry.height) - (source_width / source_height)).abs()
                        < 0.001
                );
                assert!(geometry.left >= area.left - 0.001);
                assert!(geometry.left + geometry.width <= area.left + area.width + 0.001);
                assert!(geometry.top >= area.top - 0.001);
                assert!(geometry.top + geometry.height <= area.top + area.height + 0.001);
                assert!(
                    (geometry.download_top - (geometry.top + geometry.height + 22.0)).abs() < 0.001
                );
                let center_x = geometry.left + geometry.width * 0.5;
                let button_center = geometry.download_left + WALLPAPER_DOWNLOAD_BUTTON_SIZE * 0.5;
                assert!((center_x - button_center).abs() < 0.001);
                assert!(
                    geometry.download_top + WALLPAPER_DOWNLOAD_BUTTON_SIZE
                        < panel.top as f32 + panel.height as f32
                );
            }
        }
    }

    #[test]
    fn download_copies_original_bytes_and_never_overwrites_existing_files() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "still-wallpaper-download-test-{}-{nonce}",
            std::process::id()
        ));
        let entries = WallpaperLibrary::empty_at(directory.join("library")).entries();
        let first = copy_wallpaper_to_directory(&entries[0], &directory).expect("first download");
        let second = copy_wallpaper_to_directory(&entries[0], &directory).expect("second download");
        assert_eq!(first.file_name().unwrap(), "mountain-lake.jpg");
        assert_eq!(second.file_name().unwrap(), "mountain-lake (1).jpg");
        let source = super::super::photo_path(WALLPAPERS[0].file);
        let original = fs::read(source).expect("source bytes");
        assert_eq!(fs::read(&first).expect("first bytes"), original);
        assert_eq!(fs::read(&second).expect("second bytes"), original);

        // An unrelated pre-existing file must remain byte-for-byte intact even
        // when it already occupies the preferred wallpaper name.
        let owned = b"existing user file: never overwrite";
        fs::write(&first, owned).expect("replace fixture with user-owned bytes");
        let third = copy_wallpaper_to_directory(&entries[0], &directory).expect("third download");
        assert_eq!(third.file_name().unwrap(), "mountain-lake (2).jpg");
        assert_eq!(fs::read(&first).expect("preserved user file"), owned);
        assert_eq!(
            fs::read(&second).expect("preserved earlier download"),
            original
        );
        assert_eq!(fs::read(&third).expect("third download bytes"), original);
        fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn uploaded_wallpaper_persists_original_and_round_trips_unicode_names() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "still-wallpaper-upload-test-{}-{nonce}",
            std::process::id()
        ));
        let source_dir = root.join("source");
        fs::create_dir_all(&source_dir).expect("source directory");
        let source = source_dir.join("暮色 山湖.jpg");
        fs::copy(super::super::photo_path("mountain-lake.jpg"), &source).expect("fixture copy");
        let library_root = root.join("library");
        let mut library = WallpaperLibrary::empty_at(library_root.clone());
        assert_eq!(library.entries().len(), WALLPAPER_COUNT);

        let report = library.import_paths(std::slice::from_ref(&source));
        assert_eq!(report.frames.len(), 1);
        assert!(report.skipped.is_empty());
        let entries = library.entries();
        assert_eq!(entries.len(), WALLPAPER_COUNT + 1);
        assert_eq!(entries[WALLPAPER_COUNT].title, "暮色 山湖");
        assert!(entries[WALLPAPER_COUNT].phone_available);
        assert!(library_root.join("catalog-v1.txt").is_file());
        assert!(entries[WALLPAPER_COUNT].gallery_cache_path.is_file());
        assert!(entries[WALLPAPER_COUNT].ultrawide_cache_path.is_file());
        assert!(entries[WALLPAPER_COUNT].detail_cache_path.is_file());
        let original = fs::read(&source).expect("source bytes");
        assert_eq!(
            fs::read(&entries[WALLPAPER_COUNT].original_path).expect("managed original"),
            original
        );

        let reloaded = WallpaperLibrary::load_from(library_root.clone());
        let reloaded_entries = reloaded.entries();
        assert_eq!(reloaded_entries.len(), WALLPAPER_COUNT + 1);
        assert_eq!(reloaded_entries[WALLPAPER_COUNT].title, "暮色 山湖");
        assert_eq!(
            reloaded_entries[WALLPAPER_COUNT].caption,
            "本地收录 · 开发者上传"
        );
        let cached = decode_wallpaper_frame(&reloaded_entries[WALLPAPER_COUNT])
            .expect("reloaded uploaded frame from disk cache");
        assert_eq!(
            cached
                .gallery
                .as_bytes(0)
                .expect("cached gallery BGRA pixels"),
            report.frames[0]
                .gallery
                .as_bytes(0)
                .expect("fresh gallery BGRA pixels"),
            "gallery cache must preserve the composed rounded frame byte-for-byte"
        );
        assert_eq!(
            cached
                .ultrawide
                .as_bytes(0)
                .expect("cached ultrawide BGRA pixels"),
            report.frames[0]
                .ultrawide
                .as_bytes(0)
                .expect("fresh ultrawide BGRA pixels"),
            "ultrawide cache must preserve the composed rounded frame byte-for-byte"
        );
        assert_eq!(
            cached
                .detail
                .as_bytes(0)
                .expect("cached detail BGRA pixels"),
            report.frames[0]
                .detail
                .as_bytes(0)
                .expect("fresh detail BGRA pixels"),
            "detail cache must preserve the scrim-free rounded frame byte-for-byte"
        );
        assert_eq!(
            cached.detail.size(0).width.0,
            WALLPAPER_CARD_TEXTURE_WIDTH as i32
        );
        assert_eq!(
            cached.detail.size(0).height.0,
            WALLPAPER_CARD_TEXTURE_HEIGHT as i32
        );
        assert_eq!(
            cached.gallery.size(0).width.0,
            WALLPAPER_GALLERY_TEXTURE_WIDTH as i32
        );
        assert_eq!(
            cached.gallery.size(0).height.0,
            WALLPAPER_GALLERY_TEXTURE_HEIGHT as i32
        );
        assert_eq!(
            cached.ultrawide.size(0).width.0,
            WALLPAPER_ULTRAWIDE_TEXTURE_WIDTH as i32
        );
        assert_eq!(
            cached.ultrawide.size(0).height.0,
            WALLPAPER_ULTRAWIDE_TEXTURE_HEIGHT as i32
        );
        assert_ne!(
            cached.gallery.as_bytes(0).unwrap(),
            cached.detail.as_bytes(0).unwrap(),
            "wide desktop and tall phone/detail textures stay distinct"
        );
        assert_ne!(
            cached.gallery.as_bytes(0).unwrap(),
            cached.ultrawide.as_bytes(0).unwrap(),
            "16:9 and 21:9 desktop textures stay distinct"
        );
        fs::write(
            &reloaded_entries[WALLPAPER_COUNT].gallery_cache_path,
            b"damaged cache",
        )
        .expect("damage cache fixture");
        let recovered = decode_wallpaper_frame(&reloaded_entries[WALLPAPER_COUNT])
            .expect("corrupt cache falls back to immutable managed original");
        assert_eq!(
            recovered.gallery.size(0).width.0,
            WALLPAPER_GALLERY_TEXTURE_WIDTH as i32
        );
        assert_eq!(
            recovered.ultrawide.size(0).width.0,
            WALLPAPER_ULTRAWIDE_TEXTURE_WIDTH as i32
        );
        assert!(
            fs::metadata(&reloaded_entries[WALLPAPER_COUNT].gallery_cache_path)
                .expect("rebuilt cache metadata")
                .len()
                > 16
        );

        let chosen = root.join("用户选定目录");
        let copied = copy_wallpaper_to_directory(&reloaded_entries[WALLPAPER_COUNT], &chosen)
            .expect("download uploaded original");
        assert_eq!(copied.file_name().unwrap(), "暮色 山湖.jpg");
        assert_eq!(fs::read(&copied).expect("downloaded bytes"), original);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    fn desktop_pages_by_six_and_phone_pages_by_five_without_losing_devices() {
        let desktop = WallpaperDevice::Desktop;
        let phone = WallpaperDevice::Phone;
        assert_eq!(wallpaper_page_count(4, desktop), 1);
        assert_eq!(wallpaper_page_count(7, desktop), 2);
        assert_eq!(wallpaper_page_count(13, desktop), 3);
        assert_eq!(wallpaper_page_bounds(13, 0, desktop), (0, 6));
        assert_eq!(wallpaper_page_bounds(13, 1, desktop), (6, 12));
        assert_eq!(wallpaper_page_bounds(13, 2, desktop), (12, 13));
        assert_eq!(wallpaper_page_bounds(13, 99, desktop), (12, 13));

        assert_eq!(wallpaper_page_count(4, phone), 1);
        assert_eq!(wallpaper_page_count(5, phone), 2);
        assert_eq!(wallpaper_page_count(11, phone), 3);
        assert_eq!(wallpaper_page_bounds(11, 0, phone), (0, 4));
        assert_eq!(wallpaper_page_bounds(11, 1, phone), (4, 8));
        assert_eq!(wallpaper_page_bounds(11, 2, phone), (8, 11));
        assert_eq!(wallpaper_page_bounds(11, 99, phone), (8, 11));

        let entries =
            WallpaperLibrary::empty_at(std::env::temp_dir().join("still-page-test")).entries();
        assert_eq!(
            entries.iter().filter(|entry| entry.phone_available).count(),
            4
        );
        assert_eq!(
            wallpaper_indices_for(&entries, desktop, WallpaperSource::Curated),
            vec![0, 1, 2, 3]
        );
        assert_eq!(
            wallpaper_indices_for(&entries, phone, WallpaperSource::Curated),
            vec![0, 1, 2, 3]
        );
        assert!(wallpaper_indices_for(&entries, desktop, WallpaperSource::Online).is_empty());
        assert!(wallpaper_indices_for(&entries, phone, WallpaperSource::Online).is_empty());
    }
}
