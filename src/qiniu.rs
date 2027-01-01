//! Self-hosted wallpaper catalog distributed through online Kodo. Only reviewed
//! catalog URLs are accepted. Originals are pinned by exact byte length and
//! SHA-256 before they may be decoded or downloaded. Phone gallery pages use
//! separately uploaded, pinned JPEG preview objects under their own keys, so
//! browsing neither pulls source PNGs nor touches the originals' CDN URLs.

use crate::i18n::{tfmt, tr};
use crate::qiniu_catalog::{PHONE_CATEGORIES, PHONE_WALLPAPERS, PhoneWallpaperSpec};
use crate::qiniu_desktop_catalog::{DESKTOP_CATEGORIES, DESKTOP_WALLPAPERS, DesktopWallpaperSpec};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use gpui::RenderImage;
use rayon::prelude::*;
use sha2::{Digest, Sha256};

use super::wallpaper::{
    WALLPAPER_CARD_TEXTURE_HEIGHT, WALLPAPER_CARD_TEXTURE_WIDTH, WALLPAPER_PHONE_PAGE_SIZE,
    WallpaperDevice,
};
use super::{decode_photo, trace};

const USER_AGENT: &str = "STILL/0.1 online wallpaper catalog";
const QINIU_HOST: &str = "tqwrnjoqi.hb-bkt.clouddn.com";
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

const POPPY_URL: &str =
    "http://tqwrnjoqi.hb-bkt.clouddn.com/1922.4465%20-%20Poppy%20Field%20%28Giverny%29.jpg";
const POPPY_BYTES: usize = 2_066_120;
const POPPY_SHA256: &str = "32adf0f2bd984c982f7d87246653139c669d3eaa565888f4d0139a96391cb920";
static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct QiniuItem {
    pub(super) id: String,
    pub(super) title: String,
    /// Empty for phone catalog items: the upload did not provide authorship
    /// or creation-date metadata, and the client does not invent either.
    pub(super) artist: String,
    pub(super) date: String,
    pub(super) url: String,
    pub(super) file_name: String,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) file_size: u64,
    pub(super) file_type: String,
    pub(super) sha256: String,
    pub(super) preview_url: String,
    pub(super) preview_file_size: u64,
    pub(super) preview_sha256: String,
    pub(super) phone_category: Option<usize>,
}

pub(super) struct QiniuPayload {
    pub(super) items: Vec<QiniuItem>,
    pub(super) frames: Vec<Option<Arc<RenderImage>>>,
}

pub(super) struct QiniuOriginal {
    pub(super) image: Arc<RenderImage>,
    pub(super) bytes: Arc<Vec<u8>>,
}

pub(super) fn phone_categories() -> [&'static str; 5] {
    PHONE_CATEGORIES
}

pub(super) fn phone_category_count(category: usize) -> usize {
    PHONE_WALLPAPERS
        .iter()
        .filter(|item| item.category == category)
        .count()
}

fn desktop_item() -> QiniuItem {
    QiniuItem {
        id: "artic-1922.4465".to_owned(),
        title: "Poppy Field (Giverny)".to_owned(),
        artist: "Claude Monet".to_owned(),
        date: "1890–91".to_owned(),
        url: POPPY_URL.to_owned(),
        file_name: "Poppy Field (Giverny).jpg".to_owned(),
        width: 3000,
        height: 1948,
        file_size: POPPY_BYTES as u64,
        file_type: "image/jpeg".to_owned(),
        sha256: POPPY_SHA256.to_owned(),
        preview_url: POPPY_URL.to_owned(),
        preview_file_size: POPPY_BYTES as u64,
        preview_sha256: POPPY_SHA256.to_owned(),
        phone_category: None,
    }
}

fn phone_item(spec: &PhoneWallpaperSpec) -> QiniuItem {
    QiniuItem {
        id: spec.id.to_owned(),
        title: spec.title.to_owned(),
        artist: String::new(),
        date: String::new(),
        url: spec.url.to_owned(),
        file_name: spec.file_name.to_owned(),
        width: spec.width,
        height: spec.height,
        file_size: spec.file_size,
        file_type: "image/png".to_owned(),
        sha256: spec.sha256.to_owned(),
        preview_url: spec.preview_url.to_owned(),
        preview_file_size: spec.preview_file_size,
        preview_sha256: spec.preview_sha256.to_owned(),
        phone_category: Some(spec.category),
    }
}

fn desktop_wallpaper_item(spec: &DesktopWallpaperSpec) -> QiniuItem {
    QiniuItem {
        id: spec.id.to_owned(),
        title: spec.title.to_owned(),
        artist: String::new(),
        date: String::new(),
        url: spec.url.to_owned(),
        file_name: spec.file_name.to_owned(),
        width: spec.width,
        height: spec.height,
        file_size: spec.file_size,
        file_type: "image/png".to_owned(),
        sha256: spec.sha256.to_owned(),
        preview_url: spec.preview_url.to_owned(),
        preview_file_size: spec.preview_file_size,
        preview_sha256: spec.preview_sha256.to_owned(),
        phone_category: Some(spec.category),
    }
}

pub(super) fn desktop_categories() -> [&'static str; 5] {
    DESKTOP_CATEGORIES
}

pub(super) fn desktop_category_count(category: usize) -> usize {
    DESKTOP_WALLPAPERS
        .iter()
        .filter(|spec| spec.category == category)
        .count()
}

pub(super) fn desktop_catalog_for(category: usize) -> Vec<QiniuItem> {
    if category >= DESKTOP_CATEGORIES.len() {
        return Vec::new();
    }
    DESKTOP_WALLPAPERS
        .iter()
        .filter(|spec| spec.category == category)
        .map(desktop_wallpaper_item)
        .collect()
}

pub(super) fn catalog_for(device: WallpaperDevice, phone_category: usize) -> Vec<QiniuItem> {
    match device {
        WallpaperDevice::Desktop => vec![desktop_item()],
        WallpaperDevice::Phone if phone_category < PHONE_CATEGORIES.len() => PHONE_WALLPAPERS
            .iter()
            .filter(|spec| spec.category == phone_category)
            .map(phone_item)
            .collect(),
        WallpaperDevice::Phone => Vec::new(),
    }
}

fn reviewed_item(url: &str) -> Option<QiniuItem> {
    if url == POPPY_URL {
        return Some(desktop_item());
    }
    PHONE_WALLPAPERS
        .iter()
        .find(|spec| spec.url == url)
        .map(phone_item)
        .or_else(|| {
            DESKTOP_WALLPAPERS
                .iter()
                .find(|spec| spec.url == url)
                .map(desktop_wallpaper_item)
        })
}

/// The catalog qualifier stays stable while paging within one phone category.
/// The page suffix is appended by `query_key` and invalidates the in-memory
/// request cache without discarding the already displayed metadata.
pub(super) fn catalog_key(device: WallpaperDevice, phone_category: usize) -> String {
    match device {
        WallpaperDevice::Desktop => "qiniu-selfhost-v3/desktop".to_owned(),
        WallpaperDevice::Phone => {
            format!("qiniu-selfhost-v3/phone/category-{phone_category}")
        }
    }
}

pub(super) fn query_key(device: WallpaperDevice, phone_category: usize, page: usize) -> String {
    format!("{}/page={page}", catalog_key(device, phone_category))
}

pub(super) fn phone_home_key() -> &'static str {
    "qiniu-selfhost-v4/phone/home"
}

pub(super) fn phone_carousel_key(phone_category: usize, center: usize) -> String {
    format!(
        "{}/carousel={center}",
        catalog_key(WallpaperDevice::Phone, phone_category)
    )
}

pub(super) fn desktop_home_key() -> &'static str {
    "qiniu-selfhost-v5/desktop/home"
}

pub(super) fn desktop_catalog_key(category: usize) -> String {
    format!("qiniu-selfhost-v5/desktop/category-{category}")
}

pub(super) fn desktop_carousel_key(category: usize, center: usize) -> String {
    format!("{}/carousel={center}", desktop_catalog_key(category))
}

fn validate_catalog_url(url: &str) -> Result<(), String> {
    if reviewed_item(url).is_none() {
        return Err(tr("拒绝下载未列入在线壁纸目录的地址。").to_owned());
    }
    let parsed = reqwest::Url::parse(url).map_err(|_| tr("在线壁纸地址无效。").to_owned())?;
    if parsed.scheme() != "http"
        || parsed.host_str() != Some(QINIU_HOST)
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(tr("拒绝下载非白名单在线壁纸测试域名的资源。").to_owned());
    }
    Ok(())
}

fn verify_pinned_bytes(
    bytes: &[u8],
    expected_size: u64,
    expected_hash: &str,
) -> Result<(), String> {
    if bytes.len() as u64 != expected_size {
        return Err(tfmt(
            "在线壁纸图片大小发生变化：期望 {expected} 字节，实际 {actual} 字节。",
            &[("expected", &expected_size), ("actual", &bytes.len())],
        ));
    }
    let digest = Sha256::digest(bytes);
    let actual: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    if actual != expected_hash {
        return Err(tr("在线壁纸图片校验失败：下载内容与已审核原图不一致。").to_owned());
    }
    Ok(())
}

fn verify_item_bytes(item: &QiniuItem, bytes: &[u8]) -> Result<(), String> {
    verify_pinned_bytes(bytes, item.file_size, &item.sha256)
}

fn fetch_url_bytes(url: &str, accept: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let client = super::http_client::build_blocking_client(30, USER_AGENT)?;
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, accept)
        .send()
        .map_err(|error| tfmt("无法连接在线壁纸图库：{error}", &[("error", &error)]))?;
    let status = response.status();
    if !status.is_success() {
        return Err(tfmt(
            "在线壁纸图库返回 HTTP {}",
            &[("", &(status.as_u16()))],
        ));
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes)
    {
        return Err(tr("在线壁纸图片超过 64 MiB 上限。").to_owned());
    }
    let bytes = response
        .bytes()
        .map_err(|error| tfmt("读取在线壁纸图片失败：{error}", &[("error", &error)]))?;
    if bytes.len() as u64 > max_bytes {
        return Err(tr("在线壁纸图片超过 64 MiB 上限。").to_owned());
    }
    Ok(bytes.to_vec())
}

/// Fetch a small separately uploaded JPEG preview for the phone gallery. It is
/// a distinct reviewed object, pinned by its own size and SHA-256. It is never
/// accepted as an original or downloaded as the user's wallpaper.
fn fetch_preview_bytes(item: &QiniuItem) -> Result<Vec<u8>, String> {
    let reviewed = reviewed_item(&item.url)
        .ok_or_else(|| tr("拒绝下载未列入在线壁纸目录的地址。").to_owned())?;
    validate_catalog_url(&reviewed.url)?;
    let bytes = fetch_url_bytes(&reviewed.preview_url, "image/jpeg", MAX_IMAGE_BYTES)?;
    verify_pinned_bytes(&bytes, reviewed.preview_file_size, &reviewed.preview_sha256)?;
    trace(&format!(
        "qiniu_preview_bytes_verified id={} bytes={} sha256={}",
        reviewed.id,
        bytes.len(),
        reviewed.preview_sha256
    ));
    Ok(bytes)
}

fn original_extension(item: &QiniuItem) -> &'static str {
    match item.file_type.as_str() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "img",
    }
}

fn temporary_image_path(extension: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "still-qiniu-{}-{}.{}",
        std::process::id(),
        TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed),
        extension
    ))
}

fn decode_bytes(
    bytes: &[u8],
    extension: &str,
    max_width: u32,
    max_height: u32,
) -> Result<Arc<RenderImage>, String> {
    let temporary = temporary_image_path(extension);
    let decoded = fs::write(&temporary, bytes)
        .map_err(|error| tfmt("无法保存临时壁纸：{error}", &[("error", &error)]))
        .and_then(|_| {
            decode_photo(&temporary, max_width, max_height, None)
                .map(|(image, _, _)| image)
                .map_err(|error| tfmt("无法解析壁纸：{error}", &[("error", &error)]))
        });
    let _ = fs::remove_file(&temporary);
    decoded
}

fn load_phone_preview_frame(item: &QiniuItem) -> Result<Arc<RenderImage>, String> {
    let bytes = fetch_preview_bytes(item)?;
    let decoded = decode_bytes(
        &bytes,
        "jpg",
        WALLPAPER_CARD_TEXTURE_WIDTH,
        WALLPAPER_CARD_TEXTURE_HEIGHT,
    )?;
    super::wallpaper::round_qiniu_wallpaper_frame(&decoded)
        .ok_or_else(|| tr("无法从图片生成手机壁纸预览").to_owned())
}

/// Five category covers, each using the first reviewed wallpaper of its group.
pub(super) fn fetch_phone_home() -> Result<QiniuPayload, String> {
    let mut items = Vec::with_capacity(PHONE_CATEGORIES.len());
    let mut frames = Vec::with_capacity(PHONE_CATEGORIES.len());
    for category in 0..PHONE_CATEGORIES.len() {
        let item = catalog_for(WallpaperDevice::Phone, category)
            .into_iter()
            .next()
            .ok_or_else(|| tr("在线壁纸目录为空。").to_owned())?;
        items.push(item);
    }
    frames.extend(
        items
            .par_iter()
            .map(load_phone_preview_frame)
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .map(Some),
    );
    trace("qiniu_phone_home_ready categories=5 loaded=5");
    Ok(QiniuPayload { items, frames })
}

/// Load the seven preview textures visible around the active carousel item.
/// Rotating to a side card requests the next shifted window while keeping the
/// already resident centre frame on screen.
pub(super) fn fetch_phone_carousel(
    phone_category: usize,
    center: usize,
    already_loaded: &[bool],
) -> Result<QiniuPayload, String> {
    let items = catalog_for(WallpaperDevice::Phone, phone_category);
    if items.is_empty() {
        return Err(tr("在线壁纸目录为空。").to_owned());
    }
    let center = center.min(items.len() - 1);
    let mut frames: Vec<Option<Arc<RenderImage>>> = (0..items.len()).map(|_| None).collect();
    let mut pending = Vec::new();
    for offset in [0isize, 1, -1, 2, -2, 3, -3] {
        let position = (center as isize + offset).rem_euclid(items.len() as isize) as usize;
        if pending.contains(&position) || already_loaded.get(position).copied().unwrap_or(false) {
            continue;
        }
        pending.push(position);
    }
    let decoded = pending
        .par_iter()
        .map(|&position| load_phone_preview_frame(&items[position]).map(|frame| (position, frame)))
        .collect::<Result<Vec<_>, String>>()?;
    for (position, frame) in &decoded {
        frames[*position] = Some(frame.clone());
    }
    trace(&format!(
        "qiniu_phone_carousel_ready category={phone_category} center={center} items={} newly_loaded={} cached={}",
        items.len(),
        decoded.len(),
        already_loaded.iter().filter(|&&ready| ready).count()
    ));
    Ok(QiniuPayload { items, frames })
}

fn load_desktop_preview_frame(item: &QiniuItem) -> Result<Arc<RenderImage>, String> {
    let bytes = fetch_preview_bytes(item)?;
    let decoded = decode_bytes(&bytes, "jpg", 1280, 720)?;
    super::wallpaper::round_qiniu_desktop_wallpaper_frame(&decoded)
        .ok_or_else(|| tr("无法从图片生成电脑壁纸预览").to_owned())
}

pub(super) fn fetch_desktop_home() -> Result<QiniuPayload, String> {
    let mut items = Vec::with_capacity(DESKTOP_CATEGORIES.len());
    for category in 0..DESKTOP_CATEGORIES.len() {
        let item = desktop_catalog_for(category)
            .into_iter()
            .next()
            .ok_or_else(|| tr("在线壁纸目录为空。").to_owned())?;
        items.push(item);
    }
    let frames = items
        .par_iter()
        .map(load_desktop_preview_frame)
        .collect::<Result<Vec<_>, String>>()?
        .into_iter()
        .map(Some)
        .collect();
    trace("qiniu_desktop_home_ready categories=5 loaded=5");
    Ok(QiniuPayload { items, frames })
}

pub(super) fn fetch_desktop_carousel(
    category: usize,
    center: usize,
    already_loaded: &[bool],
) -> Result<QiniuPayload, String> {
    let items = desktop_catalog_for(category);
    if items.is_empty() {
        return Err(tr("在线壁纸目录为空。").to_owned());
    }
    let center = center.min(items.len() - 1);
    let mut frames: Vec<Option<Arc<RenderImage>>> = (0..items.len()).map(|_| None).collect();
    let mut pending = Vec::new();
    for offset in [0isize, 1, -1, 2, -2, 3, -3] {
        let position = (center as isize + offset).rem_euclid(items.len() as isize) as usize;
        if pending.contains(&position) || already_loaded.get(position).copied().unwrap_or(false) {
            continue;
        }
        pending.push(position);
    }
    let decoded = pending
        .par_iter()
        .map(|&position| {
            load_desktop_preview_frame(&items[position]).map(|frame| (position, frame))
        })
        .collect::<Result<Vec<_>, String>>()?;
    for (position, frame) in &decoded {
        frames[*position] = Some(frame.clone());
    }
    trace(&format!(
        "qiniu_desktop_carousel_ready category={category} center={center} items={} newly_loaded={} cached={}",
        items.len(),
        decoded.len(),
        already_loaded.iter().filter(|&&ready| ready).count()
    ));
    Ok(QiniuPayload { items, frames })
}

/// Fetch the currently requested shelf page. Desktop keeps the single Monet
/// original and pinned verification. Phone pages download only the five JPEG
/// preview objects that can be displayed in the current category page.
pub(super) fn fetch_view(
    device: WallpaperDevice,
    phone_category: usize,
    page: usize,
) -> Result<QiniuPayload, String> {
    let items = catalog_for(device, phone_category);
    if items.is_empty() {
        return Err(tr("在线壁纸目录为空。").to_owned());
    }
    let mut frames: Vec<Option<Arc<RenderImage>>> = (0..items.len()).map(|_| None).collect();
    match device {
        WallpaperDevice::Desktop => {
            let bytes = fetch_original_bytes(&items[0])?;
            let frame = decode_bytes(&bytes, "jpg", 1200, 900)?;
            frames[0] = Some(frame);
            trace("qiniu_view_ready items=1 frames=1");
        }
        WallpaperDevice::Phone => {
            let pages = items.len().div_ceil(WALLPAPER_PHONE_PAGE_SIZE).max(1);
            let page = page.min(pages - 1);
            let start = page * WALLPAPER_PHONE_PAGE_SIZE;
            let end = (start + WALLPAPER_PHONE_PAGE_SIZE).min(items.len());
            for (position, item) in items.iter().enumerate().take(end).skip(start) {
                frames[position] = Some(load_phone_preview_frame(item)?);
            }
            trace(&format!(
                "qiniu_phone_view_ready category={phone_category} page={}/{} items={} loaded={}",
                page + 1,
                pages,
                items.len(),
                end - start
            ));
        }
    }
    Ok(QiniuPayload { items, frames })
}

pub(super) fn fetch_original(item: &QiniuItem) -> Result<QiniuOriginal, String> {
    let reviewed = reviewed_item(&item.url)
        .ok_or_else(|| tr("拒绝下载未列入在线壁纸目录的地址。").to_owned())?;
    let bytes = fetch_original_bytes(&reviewed)?;
    let image = decode_bytes(bytes.as_slice(), original_extension(&reviewed), 1800, 1600)?;
    trace(&format!(
        "qiniu_detail_decoded id={} bytes={} texture={}x{}",
        reviewed.id,
        bytes.len(),
        image.size(0).width.0,
        image.size(0).height.0
    ));
    Ok(QiniuOriginal { image, bytes })
}

pub(super) fn fetch_original_bytes(item: &QiniuItem) -> Result<Arc<Vec<u8>>, String> {
    let reviewed = reviewed_item(&item.url)
        .ok_or_else(|| tr("拒绝下载未列入在线壁纸目录的地址。").to_owned())?;
    validate_catalog_url(&reviewed.url)?;
    let bytes = fetch_url_bytes(&reviewed.url, &reviewed.file_type, MAX_IMAGE_BYTES)?;
    verify_item_bytes(&reviewed, &bytes)?;
    trace(&format!(
        "qiniu_image_bytes_verified bytes={} sha256={}",
        bytes.len(),
        reviewed.sha256
    ));
    Ok(Arc::new(bytes))
}

fn safe_stem(value: &str) -> String {
    let stem: String = value
        .chars()
        .filter(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '(' | ')' | '.' | '+'))
        .collect();
    let trimmed = stem.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        "still-wallpaper".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Save the verified original bytes with create-new naming. Existing files are
/// never overwritten; collisions become `name (1).png` or `.jpg`.
pub(super) fn save_original_to_directory(
    bytes: &[u8],
    item: &QiniuItem,
    directory: &Path,
) -> Result<PathBuf, String> {
    let reviewed = reviewed_item(&item.url)
        .ok_or_else(|| tr("拒绝下载未列入在线壁纸目录的地址。").to_owned())?;
    verify_item_bytes(&reviewed, bytes)?;
    fs::create_dir_all(directory)
        .map_err(|error| tfmt("无法创建壁纸下载目录：{error}", &[("error", &error)]))?;
    let original = Path::new(&reviewed.file_name);
    let stem = safe_stem(
        original
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("still-wallpaper"),
    );
    let extension = original
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_else(|| original_extension(&reviewed));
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
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(tfmt("无法创建壁纸文件：{error}", &[("error", &error)])),
        };
        if let Err(error) = output.write_all(bytes).and_then(|_| output.sync_all()) {
            drop(output);
            let _ = fs::remove_file(&target);
            return Err(tfmt("写入壁纸文件失败：{error}", &[("error", &error)]));
        }
        return Ok(target);
    }
    Err(tr("下载目录中同名壁纸过多").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn desktop_catalog_is_exact_and_rejects_unreviewed_or_downgraded_variants() {
        let items = catalog_for(WallpaperDevice::Desktop, 0);
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.title, "Poppy Field (Giverny)");
        assert_eq!(item.artist, "Claude Monet");
        assert_eq!((item.width, item.height), (3000, 1948));
        assert_eq!(item.file_size, 2_066_120);
        assert_eq!(item.phone_category, None);
        validate_catalog_url(&item.url).expect("reviewed catalog URL");
        for bad in [
            POPPY_URL.replace("http://", "https://").as_str(),
            "http://evil.example/1922.4465.jpg",
            "http://tqwrnjoqi.hb-bkt.clouddn.com/other.jpg",
            "http://tqwrnjoqi.hb-bkt.clouddn.com:8080/1922.4465%20-%20Poppy%20Field%20%28Giverny%29.jpg",
            "http://user@tqwrnjoqi.hb-bkt.clouddn.com/1922.4465%20-%20Poppy%20Field%20%28Giverny%29.jpg",
        ] {
            assert!(validate_catalog_url(bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn phone_catalog_has_five_reviewed_categories_with_complete_metadata() {
        assert_eq!(
            phone_categories(),
            ["古风建筑", "几何花卉", "简约留白", "人文记事", "自然风景"]
        );
        let mut ids = HashSet::new();
        let mut urls = HashSet::new();
        let mut total = 0;
        for (category, expected) in [19usize, 35, 79, 19, 60].into_iter().enumerate() {
            let items = catalog_for(WallpaperDevice::Phone, category);
            assert_eq!(items.len(), expected, "category {category}");
            assert_eq!(phone_category_count(category), expected);
            total += items.len();
            for item in items {
                assert_eq!(item.phone_category, Some(category));
                assert_eq!(item.file_type, "image/png");
                assert!(item.file_name.ends_with(".png"));
                assert_eq!(item.sha256.len(), 64);
                assert!(item.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()));
                assert!(item.width > 0 && item.height > 0 && item.file_size > 0);
                assert!(ids.insert(item.id.clone()), "duplicate id {}", item.id);
                assert!(urls.insert(item.url.clone()), "duplicate url {}", item.url);
                validate_catalog_url(&item.url).expect("reviewed phone URL");
                assert!(validate_catalog_url(&format!("{}?imageView2/2/w/496", item.url)).is_err());
                assert!(item.preview_file_size > 0);
                assert_eq!(item.preview_sha256.len(), 64);
                assert!(
                    item.preview_sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit())
                );
                assert_ne!(item.preview_url, item.url);
                assert!(
                    item.preview_url.starts_with(
                        "http://tqwrnjoqi.hb-bkt.clouddn.com/wallpaper-previews/mobile/"
                    )
                );
                assert!(item.preview_url.ends_with(&format!("/{}.jpg", item.id)));
                assert!(!urls.contains(&item.preview_url));
            }
        }
        assert_eq!(total, 212);
        assert_eq!(phone_category_count(5), 0);
        assert!(catalog_for(WallpaperDevice::Phone, 5).is_empty());
    }

    #[test]
    fn request_keys_separate_desktop_phone_categories_and_pages() {
        assert_ne!(
            query_key(WallpaperDevice::Desktop, 0, 0),
            query_key(WallpaperDevice::Phone, 0, 0)
        );
        assert_ne!(
            query_key(WallpaperDevice::Phone, 0, 0),
            query_key(WallpaperDevice::Phone, 1, 0)
        );
        assert_ne!(
            query_key(WallpaperDevice::Phone, 0, 0),
            query_key(WallpaperDevice::Phone, 0, 1)
        );
        assert_eq!(
            catalog_key(WallpaperDevice::Phone, 2),
            "qiniu-selfhost-v3/phone/category-2"
        );
        assert_eq!(phone_home_key(), "qiniu-selfhost-v4/phone/home");
        assert_ne!(phone_carousel_key(0, 0), phone_carousel_key(0, 1));
        assert_ne!(phone_carousel_key(0, 0), phone_carousel_key(1, 0));
        assert!(phone_carousel_key(2, 7).starts_with("qiniu-selfhost-v3/phone/category-2/"));
        assert_eq!(desktop_home_key(), "qiniu-selfhost-v5/desktop/home");
        assert_ne!(desktop_carousel_key(0, 0), desktop_carousel_key(0, 1));
        assert_ne!(desktop_carousel_key(0, 0), desktop_carousel_key(1, 0));
    }

    #[test]
    fn desktop_catalog_has_five_reviewed_categories_and_16x9_previews() {
        assert_eq!(
            desktop_categories(),
            ["几何花卉", "简约留白", "梦幻卡通", "人文纪事", "自然风景"]
        );
        let mut ids = HashSet::new();
        let mut total = 0;
        for (category, expected) in [4usize, 11, 11, 1, 36].into_iter().enumerate() {
            let items = desktop_catalog_for(category);
            assert_eq!(items.len(), expected);
            assert_eq!(desktop_category_count(category), expected);
            total += items.len();
            for item in items {
                assert_eq!(item.phone_category, Some(category));
                assert_eq!(item.file_type, "image/png");
                assert!(item.file_name.ends_with(".png"));
                assert!(ids.insert(item.id.clone()));
                validate_catalog_url(&item.url).expect("reviewed desktop original");
                assert!(item.preview_url.contains("wallpaper-previews/desktop/"));
                assert!(item.preview_file_size > 0);
                assert_eq!(item.preview_sha256.len(), 64);
            }
        }
        assert_eq!(total, 63);
        assert!(desktop_catalog_for(5).is_empty());
    }

    #[test]
    fn original_save_is_create_new_and_keeps_reviewed_name() {
        let root = std::env::temp_dir().join(format!(
            "still-qiniu-save-test-{}-{}",
            std::process::id(),
            TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let item = catalog_for(WallpaperDevice::Desktop, 0).remove(0);
        let bytes = vec![0u8; POPPY_BYTES];
        // The save routine performs the real hash check; invalid bytes must be
        // rejected before even creating the target directory.
        assert_eq!(safe_stem("Poppy Field (Giverny)"), "Poppy Field (Giverny)");
        assert_eq!(safe_stem(" .. / "), "still-wallpaper");
        assert!(save_original_to_directory(&bytes, &item, &root).is_err());
        assert!(!root.exists(), "invalid bytes must not create output files");
    }
}
