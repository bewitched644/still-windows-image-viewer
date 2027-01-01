//! Durable local library for folder imports.
//!
//! The catalog is a small versioned UTF-8 text file beside STILL's settings.
//! Decoded previews and album covers live as validated raw BGRA records in a
//! cache directory. Only covers are loaded while the library is dormant; a
//! restored album's previews are read from disk when its salon is opened.

use crate::i18n::{tfmt, tr};
use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui::RenderImage;

use crate::album::{ImportedAlbum, ImportedPhoto};
use crate::model::PhotoSpec;
use crate::trace;
use crate::wall::render_image_from_bgra;

const LIBRARY_VERSION: &str = "1";
const CATALOG_NAME: &str = "catalog-v1.txt";
const BLOB_MAGIC: &[u8; 8] = b"STCACH01";
const BLOB_HEADER_BYTES: usize = 16;
const MAX_BLOB_SIDE: u32 = 8192;
const MAX_BLOB_BYTES: usize = 256 * 1024 * 1024;
const MAX_CATALOG_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ALBUMS: usize = 16_384;
const MAX_PHOTOS_PER_ALBUM: usize = 1_000_000;

#[derive(Clone, Debug)]
pub(super) struct CachedImage {
    pub(super) path: PathBuf,
    pub(super) width: u32,
    pub(super) height: u32,
}

#[derive(Default)]
pub(super) struct LoadedLibrary {
    pub(super) albums: Vec<ImportedAlbum>,
    pub(super) max_id: u64,
}

fn library_root() -> Result<PathBuf, String> {
    if let Some(override_dir) = std::env::var_os("STILL_LIBRARY_DIR") {
        return Ok(PathBuf::from(override_dir));
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .ok_or_else(|| tr("找不到可写图库目录").to_owned())?;
    Ok(base.join("STILL").join("library-v1"))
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
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    fn nibble(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    for pair in bytes.as_chunks::<2>().0 {
        let high = nibble(pair[0]).ok_or_else(|| tr("十六进制字段含非法字符").to_owned())?;
        let low = nibble(pair[1]).ok_or_else(|| tr("十六进制字段含非法字符").to_owned())?;
        decoded.push((high << 4) | low);
    }
    String::from_utf8(decoded).map_err(|_| tr("十六进制字段不是 UTF-8").to_owned())
}

fn path_text(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| tfmt("路径包含无法持久化的字符：{}", &[("", &(path.display()))]))
}

fn cache_key(path: &Path) -> u64 {
    // FNV-1a is only a stable directory name. The full canonical root is kept
    // in the catalog and compared by callers when re-importing.
    let mut hash = 0xcbf29ce484222325u64;
    let text = path_text(path).unwrap_or("");
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn album_cache_dir(root: &Path, album_root: &Path) -> PathBuf {
    root.join("cache")
        .join(format!("album-{:016x}", cache_key(album_root)))
}

fn cover_path(root: &Path, album_root: &Path) -> PathBuf {
    album_cache_dir(root, album_root).join("cover.bgra")
}

fn thumb_path(root: &Path, album_root: &Path, index: usize) -> PathBuf {
    album_cache_dir(root, album_root).join(format!("thumb-{index:06}.bgra"))
}

fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), String>,
) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| tr("缓存文件没有父目录").to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| tfmt("无法创建缓存目录：{error}", &[("error", &error)]))?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let file = File::create(&temporary)
        .map_err(|error| tfmt("无法创建缓存临时文件：{error}", &[("error", &error)]))?;
    let mut writer = BufWriter::new(file);
    if let Err(error) = write(&mut writer) {
        drop(writer);
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    writer
        .flush()
        .map_err(|error| tfmt("无法刷新缓存临时文件：{error}", &[("error", &error)]))?;
    drop(writer);
    // std::fs::rename replaces an existing destination on Windows via
    // MoveFileExW(MOVEFILE_REPLACE_EXISTING), so the old file is never removed
    // in a separate step before the new one is committed.
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        tfmt("无法提交缓存文件：{error}", &[("error", &error)])
    })
}

pub(super) fn write_cached_image(path: &Path, image: &RenderImage) -> Result<CachedImage, String> {
    let size = image.size(0);
    let width = u32::try_from(size.width.0).map_err(|_| tr("缓存纹理宽度非法").to_owned())?;
    let height = u32::try_from(size.height.0).map_err(|_| tr("缓存纹理高度非法").to_owned())?;
    if width == 0 || height == 0 || width > MAX_BLOB_SIDE || height > MAX_BLOB_SIDE {
        return Err(tfmt(
            "缓存纹理尺寸超出范围：{width}×{height}",
            &[("width", &width), ("height", &height)],
        ));
    }
    let pixels = image
        .as_bytes(0)
        .ok_or_else(|| tr("解码纹理没有 CPU 像素").to_owned())?;
    let expected = width as usize * height as usize * 4;
    if pixels.len() != expected || expected > MAX_BLOB_BYTES {
        return Err(tfmt(
            "缓存纹素长度不符：{}，应为 {expected}",
            &[("", &pixels.len()), ("expected", &expected)],
        ));
    }
    write_atomic(path, |writer| {
        writer
            .write_all(BLOB_MAGIC)
            .and_then(|_| writer.write_all(&width.to_le_bytes()))
            .and_then(|_| writer.write_all(&height.to_le_bytes()))
            .and_then(|_| writer.write_all(pixels))
            .map_err(|error| tfmt("写入预览缓存失败：{error}", &[("error", &error)]))
    })?;
    Ok(CachedImage {
        path: path.to_owned(),
        width,
        height,
    })
}

fn read_blob_header(file: &mut File) -> Result<(u32, u32), String> {
    let mut header = [0u8; BLOB_HEADER_BYTES];
    file.read_exact(&mut header)
        .map_err(|error| tfmt("读取缓存头失败：{error}", &[("error", &error)]))?;
    if &header[..8] != BLOB_MAGIC {
        return Err(tr("缓存文件标识不符").to_owned());
    }
    let width = u32::from_le_bytes(header[8..12].try_into().unwrap());
    let height = u32::from_le_bytes(header[12..16].try_into().unwrap());
    if width == 0 || height == 0 || width > MAX_BLOB_SIDE || height > MAX_BLOB_SIDE {
        return Err(tfmt(
            "缓存尺寸超出范围：{width}×{height}",
            &[("width", &width), ("height", &height)],
        ));
    }
    let bytes = width as usize * height as usize * 4;
    if bytes > MAX_BLOB_BYTES {
        return Err(tr("缓存像素长度超出上限").to_owned());
    }
    Ok((width, height))
}

fn inspect_cached_image(path: &Path) -> Result<CachedImage, String> {
    let mut file = File::open(path).map_err(|error| {
        tfmt(
            "无法打开缓存「{}」：{error}",
            &[("", &path.display()), ("error", &error)],
        )
    })?;
    let (width, height) = read_blob_header(&mut file)?;
    let expected = BLOB_HEADER_BYTES + width as usize * height as usize * 4;
    let actual = file
        .metadata()
        .map_err(|error| tfmt("无法读取缓存大小：{error}", &[("error", &error)]))?
        .len();
    if actual != expected as u64 {
        return Err(tfmt(
            "缓存「{}」大小为{actual}，应为{expected}",
            &[
                ("", &path.display()),
                ("actual", &actual),
                ("expected", &expected),
            ],
        ));
    }
    Ok(CachedImage {
        path: path.to_owned(),
        width,
        height,
    })
}

pub(super) fn read_cached_image(path: &Path) -> Result<Arc<RenderImage>, String> {
    let mut file = File::open(path).map_err(|error| {
        tfmt(
            "无法打开缓存「{}」：{error}",
            &[("", &path.display()), ("error", &error)],
        )
    })?;
    let (width, height) = read_blob_header(&mut file)?;
    let expected = width as usize * height as usize * 4;
    let mut pixels = Vec::with_capacity(expected);
    file.read_to_end(&mut pixels)
        .map_err(|error| tfmt("读取缓存像素失败：{error}", &[("error", &error)]))?;
    if pixels.len() != expected {
        return Err(tfmt(
            "缓存「{}」像素长度为{}，应为{expected}",
            &[
                ("", &path.display()),
                ("", &pixels.len()),
                ("expected", &expected),
            ],
        ));
    }
    Ok(render_image_from_bgra(
        width as usize,
        height as usize,
        pixels,
    ))
}

fn cache_imported_album_at(root: &Path, album: &ImportedAlbum) -> Result<Vec<CachedImage>, String> {
    if album.thumbs.len() != album.photos.len() {
        return Err(tr("导入纹理数量与照片数量不符").to_owned());
    }
    let mut cached = Vec::with_capacity(album.thumbs.len());
    for (index, thumb) in album.thumbs.iter().enumerate() {
        cached.push(write_cached_image(
            &thumb_path(root, &album.root, index),
            thumb,
        )?);
    }
    write_cached_image(&cover_path(root, &album.root), &album.cover)?;
    Ok(cached)
}

pub(super) fn cache_imported_album(album: &ImportedAlbum) -> Result<Vec<CachedImage>, String> {
    cache_imported_album_at(&library_root()?, album)
}

fn push_hex(line: &mut String, key: &str, value: &str) {
    line.push_str(key);
    line.push('=');
    line.push_str(&encode_hex(value));
    line.push('\n');
}

fn serialize_catalog(albums: &[ImportedAlbum]) -> Result<String, String> {
    let mut out = format!("version={LIBRARY_VERSION}\nalbums={}\n", albums.len());
    for album in albums {
        out.push_str("album_begin=1\n");
        out.push_str(&format!("id={}\n", album.id));
        push_hex(&mut out, "name", &album.name);
        push_hex(&mut out, "root", path_text(&album.root)?);
        out.push_str(&format!("skipped={}\n", album.skipped));
        out.push_str(&format!("photos={}\n", album.photos.len()));
        for photo in &album.photos {
            out.push_str("photo_begin=1\n");
            push_hex(&mut out, "path", path_text(&photo.path)?);
            let spec = &photo.spec;
            out.push_str(&format!(
                "width={}\nheight={}\nbytes={}\n",
                spec.width, spec.height, spec.bytes
            ));
            push_hex(&mut out, "format", spec.format.as_ref());
            out.push_str(&format!(
                "bits={}\nalpha={}\nframes={}\nphoto_end=1\n",
                spec.bits_per_channel,
                u8::from(spec.has_alpha),
                spec.frames
            ));
        }
        out.push_str("album_end=1\n");
    }
    Ok(out)
}

fn take_field<'a>(lines: &'a [&'a str], at: &mut usize, key: &str) -> Result<&'a str, String> {
    let line = lines
        .get(*at)
        .ok_or_else(|| tfmt("图库清单提前结束，缺少{key}", &[("key", &key)]))?;
    *at += 1;
    let (actual, value) = line
        .split_once('=')
        .ok_or_else(|| tfmt("图库清单字段格式错误：{line}", &[("line", &line)]))?;
    if actual != key {
        return Err(tfmt(
            "图库清单期望{key}，实际为{actual}",
            &[("key", &key), ("actual", &actual)],
        ));
    }
    Ok(value)
}

fn take_number<T: std::str::FromStr>(
    lines: &[&str],
    at: &mut usize,
    key: &str,
) -> Result<T, String> {
    take_field(lines, at, key)?
        .parse::<T>()
        .map_err(|_| tfmt("图库清单数字字段无效：{key}", &[("key", &key)]))
}

struct ParsedPhoto {
    path: PathBuf,
    width: u32,
    height: u32,
    bytes: u64,
    format: String,
    bits: u32,
    has_alpha: bool,
    frames: u32,
}

struct ParsedAlbum {
    id: u64,
    name: String,
    root: PathBuf,
    skipped: usize,
    photos: Vec<ParsedPhoto>,
}

fn parse_catalog(text: &str) -> Result<Vec<ParsedAlbum>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0usize;
    if take_field(&lines, &mut at, "version")? != LIBRARY_VERSION {
        return Err(tr("图库清单版本不受支持").to_owned());
    }
    let album_count: usize = take_number(&lines, &mut at, "albums")?;
    if album_count > MAX_ALBUMS {
        return Err(tr("图库相册数量超出上限").to_owned());
    }
    let mut albums = Vec::with_capacity(album_count);
    for _ in 0..album_count {
        take_field(&lines, &mut at, "album_begin")?;
        let id: u64 = take_number(&lines, &mut at, "id")?;
        let name = decode_hex(take_field(&lines, &mut at, "name")?)?;
        let root = PathBuf::from(decode_hex(take_field(&lines, &mut at, "root")?)?);
        let skipped: usize = take_number(&lines, &mut at, "skipped")?;
        let photo_count: usize = take_number(&lines, &mut at, "photos")?;
        if photo_count > MAX_PHOTOS_PER_ALBUM {
            return Err(tr("图库照片数量超出上限").to_owned());
        }
        let mut photos = Vec::with_capacity(photo_count);
        for _ in 0..photo_count {
            take_field(&lines, &mut at, "photo_begin")?;
            let path = PathBuf::from(decode_hex(take_field(&lines, &mut at, "path")?)?);
            let width = take_number(&lines, &mut at, "width")?;
            let height = take_number(&lines, &mut at, "height")?;
            let bytes = take_number(&lines, &mut at, "bytes")?;
            let format = decode_hex(take_field(&lines, &mut at, "format")?)?;
            let bits = take_number(&lines, &mut at, "bits")?;
            let alpha: u8 = take_number(&lines, &mut at, "alpha")?;
            let frames = take_number(&lines, &mut at, "frames")?;
            take_field(&lines, &mut at, "photo_end")?;
            if alpha > 1 || format.is_empty() || format.len() > 16 {
                return Err(tr("图库照片事实字段无效").to_owned());
            }
            photos.push(ParsedPhoto {
                path,
                width,
                height,
                bytes,
                format,
                bits,
                has_alpha: alpha != 0,
                frames,
            });
        }
        take_field(&lines, &mut at, "album_end")?;
        if albums
            .iter()
            .any(|album: &ParsedAlbum| album.id == id || album.root == root)
        {
            return Err(tr("图库清单包含重复相册").to_owned());
        }
        albums.push(ParsedAlbum {
            id,
            name,
            root,
            skipped,
            photos,
        });
    }
    if at != lines.len() {
        return Err(tr("图库清单末尾存在多余内容").to_owned());
    }
    Ok(albums)
}

fn restore_photo(photo: ParsedPhoto) -> ImportedPhoto {
    let file = photo
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_owned());
    let title = photo
        .path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Local image".to_owned());
    ImportedPhoto {
        path: photo.path,
        spec: PhotoSpec {
            file: Cow::Owned(file),
            title: Cow::Owned(title),
            badge: Cow::Borrowed("LOCAL FILE · ORIGINAL"),
            location: Cow::Borrowed("LOCAL IMAGE"),
            width: photo.width,
            height: photo.height,
            bytes: photo.bytes,
            format: Cow::Owned(photo.format),
            bits_per_channel: photo.bits.max(8),
            has_alpha: photo.has_alpha,
            frames: photo.frames,
        },
    }
}

fn load_library_from(root: &Path) -> Result<Option<LoadedLibrary>, String> {
    let catalog = root.join(CATALOG_NAME);
    let metadata = match fs::metadata(&catalog) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(tfmt("无法读取图库清单：{error}", &[("error", &error)])),
    };
    if metadata.len() > MAX_CATALOG_BYTES {
        return Err(tr("图库清单超出大小上限").to_owned());
    }
    let text = fs::read_to_string(&catalog)
        .map_err(|error| tfmt("无法读取图库清单：{error}", &[("error", &error)]))?;
    let parsed = parse_catalog(&text)?;
    let mut albums = Vec::with_capacity(parsed.len());
    let mut max_id = 0u64;
    for parsed_album in parsed {
        let cover = match read_cached_image(&cover_path(root, &parsed_album.root)) {
            Ok(cover) => cover,
            Err(error) => {
                trace(&format!(
                    "imported_library_skip album={} reason={error}",
                    parsed_album.name
                ));
                continue;
            }
        };
        let mut photos = Vec::with_capacity(parsed_album.photos.len());
        let mut cached_thumbs = Vec::with_capacity(parsed_album.photos.len());
        for (index, photo) in parsed_album.photos.into_iter().enumerate() {
            let path = thumb_path(root, &parsed_album.root, index);
            match inspect_cached_image(&path) {
                Ok(cached) => {
                    photos.push(restore_photo(photo));
                    cached_thumbs.push(cached);
                }
                Err(error) => trace(&format!(
                    "imported_library_skip photo={} reason={error}",
                    photo.path.display()
                )),
            }
        }
        if photos.is_empty() {
            trace(&format!(
                "imported_library_skip album={} reason=no_valid_previews",
                parsed_album.name
            ));
            continue;
        }
        max_id = max_id.max(parsed_album.id);
        albums.push(ImportedAlbum {
            id: parsed_album.id,
            name: parsed_album.name,
            root: parsed_album.root,
            photos,
            thumbs: Vec::new(),
            cached_thumbs,
            cover,
            skipped: parsed_album.skipped,
        });
    }
    Ok(Some(LoadedLibrary { albums, max_id }))
}

pub(super) fn load_imported_library() -> LoadedLibrary {
    let root = match library_root() {
        Ok(root) => root,
        Err(error) => {
            trace(&format!("imported_library_unavailable reason={error}"));
            return LoadedLibrary::default();
        }
    };
    match load_library_from(&root) {
        Ok(Some(library)) => {
            let previews: usize = library
                .albums
                .iter()
                .map(|album| album.cached_thumbs.len())
                .sum();
            trace(&format!(
                "imported_library_loaded albums={} photos={} cached_previews={} dormant_thumbs=true",
                library.albums.len(),
                previews,
                previews
            ));
            library
        }
        Ok(None) => {
            trace("imported_library_loaded albums=0 photos=0 found=false");
            LoadedLibrary::default()
        }
        Err(error) => {
            trace(&format!("imported_library_invalid reason={error}"));
            LoadedLibrary::default()
        }
    }
}

fn save_library_to(root: &Path, albums: &[ImportedAlbum]) -> Result<(), String> {
    let text = serialize_catalog(albums)?;
    write_atomic(&root.join(CATALOG_NAME), |writer| {
        writer
            .write_all(text.as_bytes())
            .map_err(|error| tfmt("写入图库清单失败：{error}", &[("error", &error)]))
    })
}

pub(super) fn save_imported_library(albums: &[ImportedAlbum]) -> Result<(), String> {
    save_library_to(&library_root()?, albums)
}

/// Removes only STILL's own derived cache directory for an imported album.
/// The source directory stored in `album.root` is never joined, opened for
/// writing or removed here; user photographs remain exactly where they are.
fn discard_imported_album_cache_at(root: &Path, album: &ImportedAlbum) -> Result<(), String> {
    let cache = album_cache_dir(root, &album.root);
    match fs::remove_dir_all(&cache) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(tfmt("清理相册墙缓存失败：{error}", &[("error", &error)])),
    }
}

pub(super) fn discard_imported_album_cache(album: &ImportedAlbum) -> Result<(), String> {
    discard_imported_album_cache_at(&library_root()?, album)
}

pub(super) fn hydrate_imported_album(album: &mut ImportedAlbum) -> Result<(), String> {
    if album.thumbs.len() == album.photos.len() && !album.thumbs.is_empty() {
        return Ok(());
    }
    if album.cached_thumbs.len() != album.photos.len() {
        return Err(tfmt(
            "「{}」有{}张照片，但只有{}张本地预览",
            &[
                ("", &(album.name)),
                ("", &(album.photos.len())),
                ("", &(album.cached_thumbs.len())),
            ],
        ));
    }
    let started = Instant::now();
    let mut loaded = Vec::with_capacity(album.cached_thumbs.len());
    for cached in &album.cached_thumbs {
        let image = read_cached_image(&cached.path)?;
        let size = image.size(0);
        if size.width.0 as u32 != cached.width || size.height.0 as u32 != cached.height {
            return Err(tfmt(
                "缓存「{}」尺寸与清单不符",
                &[("", &(cached.path.display()))],
            ));
        }
        loaded.push(image);
    }
    album.thumbs = loaded;
    trace(&format!(
        "imported_library_hydrated id={} name={} previews={} elapsed_ms={:.3}",
        album.id,
        album.name,
        album.thumbs.len(),
        started.elapsed().as_secs_f64() * 1000.0
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |value| value.as_nanos());
        std::env::temp_dir().join(format!(
            "still-library-test-{label}-{}-{}",
            std::process::id(),
            nonce
        ))
    }

    fn texture(width: usize, height: usize, seed: u8) -> Arc<RenderImage> {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for index in 0..width * height {
            let value = seed.wrapping_add((index % 251) as u8);
            pixels.extend_from_slice(&[value, value.wrapping_add(17), value.wrapping_add(39), 255]);
        }
        render_image_from_bgra(width, height, pixels)
    }

    fn imported_album(id: u64) -> ImportedAlbum {
        let root = std::env::temp_dir().join(format!("still-library-source-{id}"));
        let photos = vec![
            ImportedPhoto {
                path: root.join("第一张 · lake.jpg"),
                spec: PhotoSpec {
                    file: Cow::Borrowed("第一张 · lake.jpg"),
                    title: Cow::Borrowed("第一张 · lake"),
                    badge: Cow::Borrowed("LOCAL FILE · ORIGINAL"),
                    location: Cow::Borrowed("LOCAL IMAGE"),
                    width: 2400,
                    height: 1600,
                    bytes: 12345,
                    format: Cow::Borrowed("JPEG"),
                    bits_per_channel: 8,
                    has_alpha: false,
                    frames: 1,
                },
            },
            ImportedPhoto {
                path: root.join("photo=2.png"),
                spec: PhotoSpec {
                    file: Cow::Borrowed("photo=2.png"),
                    title: Cow::Borrowed("photo=2"),
                    badge: Cow::Borrowed("LOCAL FILE · ORIGINAL"),
                    location: Cow::Borrowed("LOCAL IMAGE"),
                    width: 800,
                    height: 600,
                    bytes: 6789,
                    format: Cow::Borrowed("PNG"),
                    bits_per_channel: 8,
                    has_alpha: true,
                    frames: 1,
                },
            },
        ];
        let thumbs = vec![texture(5, 3, 7), texture(4, 4, 31)];
        ImportedAlbum {
            id,
            name: "旅途 = 夏日\n相册".to_owned(),
            root,
            photos,
            thumbs,
            cached_thumbs: Vec::new(),
            cover: texture(6, 8, 91),
            skipped: 2,
        }
    }

    #[test]
    fn library_round_trip_restores_metadata_cover_and_lazy_previews() {
        let root = temp_root("roundtrip");
        let mut album = imported_album(7);
        album.cached_thumbs = cache_imported_album_at(&root, &album).expect("cache album");
        let expected_thumb = album.thumbs[1].as_bytes(0).unwrap().to_vec();
        let expected_cover = album.cover.as_bytes(0).unwrap().to_vec();
        save_library_to(&root, std::slice::from_ref(&album)).expect("save catalog");

        let loaded = load_library_from(&root)
            .expect("parse")
            .expect("library exists");
        assert_eq!(loaded.max_id, 7);
        assert_eq!(loaded.albums.len(), 1);
        let mut restored = loaded.albums.into_iter().next().unwrap();
        assert_eq!(restored.name, album.name);
        assert_eq!(restored.root, album.root);
        assert_eq!(restored.skipped, 2);
        assert_eq!(restored.photos.len(), 2);
        assert_eq!(restored.photos[0].spec.title, "第一张 · lake");
        assert_eq!(restored.photos[1].spec.format, "PNG");
        assert!(
            restored.thumbs.is_empty(),
            "restored thumbs must stay dormant"
        );
        assert_eq!(restored.cached_thumbs.len(), 2);
        assert_eq!(
            restored.cover.as_bytes(0).unwrap(),
            expected_cover.as_slice()
        );

        hydrate_imported_album(&mut restored).expect("hydrate previews");
        assert_eq!(restored.thumbs.len(), 2);
        assert_eq!(
            restored.thumbs[1].as_bytes(0).unwrap(),
            expected_thumb.as_slice()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_catalog_or_missing_cover_falls_back_without_loading_partial_album() {
        let root = temp_root("corrupt");
        let mut album = imported_album(3);
        album.cached_thumbs = cache_imported_album_at(&root, &album).expect("cache album");
        save_library_to(&root, std::slice::from_ref(&album)).expect("save catalog");
        fs::remove_file(cover_path(&root, &album.root)).expect("remove cover");
        let loaded = load_library_from(&root)
            .expect("load")
            .expect("catalog exists");
        assert!(loaded.albums.is_empty());

        fs::write(root.join(CATALOG_NAME), b"version=999\nalbums=1\n").unwrap();
        assert!(load_library_from(&root).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn discarding_an_imported_album_cache_never_touches_source_photos() {
        let root = temp_root("discard-cache");
        let source = root.join("user-library");
        fs::create_dir_all(&source).unwrap();
        let original = source.join("keep-me.jpg");
        fs::write(&original, b"original-user-photo").unwrap();
        let mut album = imported_album(91);
        album.root = source;
        album.photos[0].path = original.clone();
        album.cached_thumbs = cache_imported_album_at(&root, &album).expect("cache album");
        let cache = album_cache_dir(&root, &album.root);
        assert!(cache.is_dir());

        discard_imported_album_cache_at(&root, &album).expect("discard derived cache");

        assert!(!cache.exists(), "STILL cache is removed");
        assert_eq!(fs::read(&original).unwrap(), b"original-user-photo");
        assert!(album.photos.iter().any(|photo| photo.path == original));
        assert!(original.is_file());
        let _ = fs::remove_dir_all(root);
    }
}
