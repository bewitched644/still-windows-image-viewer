//! Cross-platform Motion Photo / Live Photo inspection and lossless video extraction.
//!
//! The container work is pure Rust (`livmo-core`, MIT): JPEG/HEIC embedded MP4
//! trailers for Google/Pixel, Samsung, Huawei/Honor and vivo/iQOO, plus Apple
//! Live Photo still+paired MOV identification. Platform video playback belongs
//! to a separate backend; this module never links FFmpeg or GStreamer.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use livmo_core::mov::inspect_mov;
use livmo_core::{
    find_live_photo_video_pair, ImageFormat, InspectReport, MediaKind, MotionPhotoVersion,
};

/// Motion photos larger than this are ignored by the lightweight local probe so
/// inspecting an ordinary multi-hundred-megabyte still never copies the whole
/// file into memory. Camera motion clips are normally a few to tens of MiB.
pub const MAX_MOTION_PHOTO_PROBE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_EMBEDDED_VIDEO_INSPECT_BYTES: u64 = 128 * 1024 * 1024;
const XMP_SCAN_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionPhotoKind {
    /// Still image with an appended video trailer in the same file.
    EmbeddedVideo,
    /// Apple Live Photo still with a paired `.mov` / `.mp4` sibling.
    LivePhotoPair,
    /// A standalone Live Photo motion video component.
    LivePhotoVideo,
}

impl MotionPhotoKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::EmbeddedVideo => "内嵌动态视频",
            Self::LivePhotoPair => "Apple Live Photo 配对",
            Self::LivePhotoVideo => "Apple Live Photo 视频",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MotionPhotoFacts {
    pub kind: MotionPhotoKind,
    pub container: &'static str,
    pub version_code: Option<&'static str>,
    pub version_label: &'static str,
    pub storage: &'static str,
    pub paired_video: Option<PathBuf>,
    pub asset_id: Option<String>,
    pub video_offset: Option<u64>,
    pub video_length: Option<u64>,
    pub video_duration_ms: Option<u64>,
    pub presentation_timestamp_us: Option<i64>,
    pub file_size: u64,
}

fn allowed_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "heic" | "heif" | "mov" | "mp4"
            )
        })
}

fn container_label(report: &InspectReport) -> &'static str {
    match report.image_format {
        Some(ImageFormat::Jpeg) => "JPEG",
        Some(ImageFormat::Heic) => "HEIC",
        None => {
            let extension = report
                .path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or_default();
            if extension.eq_ignore_ascii_case("mov") {
                "MOV"
            } else if extension.eq_ignore_ascii_case("mp4") {
                "MP4"
            } else {
                "VIDEO"
            }
        }
    }
}

fn version_label(kind: MotionPhotoKind, version: Option<MotionPhotoVersion>) -> &'static str {
    match version {
        Some(MotionPhotoVersion::V1) => "Google Motion Photo v1",
        Some(MotionPhotoVersion::LegacyMicroVideo) => "Legacy Google MicroVideo",
        Some(MotionPhotoVersion::SamsungMotionPhotoData) => "Samsung Motion Photo",
        Some(MotionPhotoVersion::HuaweiLive) => "Huawei / Honor Live Photo",
        Some(MotionPhotoVersion::VivoLive) => "vivo / iQOO Live Photo",
        Some(MotionPhotoVersion::TrailingMp4Fallback) => "Trailing MP4 Motion Photo",
        None => match kind {
            MotionPhotoKind::EmbeddedVideo => "Motion Photo",
            MotionPhotoKind::LivePhotoPair => "Apple Live Photo 配对",
            MotionPhotoKind::LivePhotoVideo => "Apple Live Photo 视频",
        },
    }
}

fn duration_from_mov_bytes(bytes: &[u8]) -> Option<u64> {
    let duration_us = inspect_mov(bytes).ok()?.duration_us?;
    (duration_us > 0).then(|| ((duration_us as u128 + 500) / 1000).min(u64::MAX as u128) as u64)
}

fn embedded_duration(path: &Path, report: &InspectReport) -> Option<u64> {
    let (offset, length) = (report.video_offset?, report.video_length?);
    if length == 0 || length > MAX_EMBEDDED_VIDEO_INSPECT_BYTES {
        return None;
    }
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = Vec::with_capacity(usize::try_from(length).ok()?);
    file.take(length).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == length)
        .then(|| duration_from_mov_bytes(&bytes))
        .flatten()
}

fn paired_duration(path: &Path) -> Option<u64> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() == 0 || metadata.len() > MAX_EMBEDDED_VIDEO_INSPECT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    duration_from_mov_bytes(&bytes)
}

fn xmp_attribute_value<'a>(xml: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut from = 0usize;
    while let Some(relative) = xml
        .get(from..)?
        .windows(name.len())
        .position(|part| part == name)
    {
        let start = from + relative;
        let before = start
            .checked_sub(1)
            .and_then(|index| xml.get(index))
            .copied();
        let mut cursor = start + name.len();
        if !matches!(before, None | Some(b' ' | b'\t' | b'\r' | b'\n' | b'<')) {
            from = cursor;
            continue;
        }
        while xml.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let value_start = if xml.get(cursor) == Some(&b'=') {
            cursor += 1;
            while xml.get(cursor).is_some_and(u8::is_ascii_whitespace) {
                cursor += 1;
            }
            let quote = *xml.get(cursor)?;
            if quote != b'"' && quote != b'\'' {
                from = cursor + 1;
                continue;
            }
            cursor + 1
        } else if xml.get(cursor) == Some(&b'>') {
            // Also accept the equivalent element form, e.g. <GCamera:MotionPhoto>1</...>.
            cursor + 1
        } else {
            from = cursor;
            continue;
        };
        let quote = xml[value_start - 1];
        let terminator = if quote == b'>' { b'<' } else { quote };
        let length = xml
            .get(value_start..)?
            .iter()
            .position(|&byte| byte == terminator)?;
        return Some(&xml[value_start..value_start + length]);
    }
    None
}

fn xmp_u64_attribute(xml: &[u8], name: &[u8]) -> Option<u64> {
    let value = xmp_attribute_value(xml, name)?;
    std::str::from_utf8(value).ok()?.trim().parse().ok()
}

fn xmp_i64_attribute(xml: &[u8], name: &[u8]) -> Option<i64> {
    let value = xmp_attribute_value(xml, name)?;
    std::str::from_utf8(value).ok()?.trim().parse().ok()
}

fn has_mp4_ftyp_at(path: &Path, offset: u64) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut header = [0u8; 12];
    file.seek(SeekFrom::Start(offset)).is_ok()
        && file.read_exact(&mut header).is_ok()
        && &header[4..8] == b"ftyp"
}

/// Some phones write `GCamera:MotionPhoto="1"` plus a raw
/// `GCamera:MotionPhotoOffset` byte count instead of the newer Container
/// Directory. Keep this additional Google-compatible variant usable.
fn inspect_motion_photo_offset(
    path: &Path,
    header: &[u8],
    file_size: u64,
) -> Option<MotionPhotoFacts> {
    if !header.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let header = &header[..header.len().min(XMP_SCAN_BYTES)];
    // Requiring the real Google camera namespace keeps a random string in an
    // image's compressed pixel data from ever being treated as Motion Photo.
    if !header
        .windows(b"http://ns.google.com/photos/1.0/camera/".len())
        .any(|part| part == b"http://ns.google.com/photos/1.0/camera/")
    {
        return None;
    }
    if xmp_u64_attribute(header, b"GCamera:MotionPhoto") != Some(1) {
        return None;
    }
    let video_length = xmp_u64_attribute(header, b"GCamera:MotionPhotoOffset")?;
    if video_length == 0 || video_length > file_size {
        return None;
    }
    let video_offset = file_size.checked_sub(video_length)?;
    if video_offset < 12 || !has_mp4_ftyp_at(path, video_offset) {
        return None;
    }
    let facts = MotionPhotoFacts {
        kind: MotionPhotoKind::EmbeddedVideo,
        container: "JPEG",
        version_code: Some("motion_photo_offset"),
        version_label: "Google Motion Photo (GCamera offset)",
        storage: "同一文件内嵌 MP4",
        paired_video: None,
        asset_id: None,
        video_offset: Some(video_offset),
        video_length: Some(video_length),
        video_duration_ms: None,
        presentation_timestamp_us: xmp_i64_attribute(
            header,
            b"GCamera:MotionPhotoPresentationTimestampUs",
        ),
        file_size,
    };
    let duration_bytes = if video_length <= MAX_EMBEDDED_VIDEO_INSPECT_BYTES {
        usize::try_from(video_length)
            .ok()
            .and_then(|length| read_range(path, video_offset, length))
    } else {
        None
    };
    Some(MotionPhotoFacts {
        video_duration_ms: duration_bytes.as_deref().and_then(duration_from_mov_bytes),
        ..facts
    })
}

fn read_range(path: &Path, offset: u64, length: usize) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0u8; length];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// Detect whether a local still photo is a Motion Photo or Apple Live Photo
/// still. Returns `None` for ordinary images, unsupported files, or containers
/// above the lightweight probe size bound.
pub fn probe_motion_photo_path(path: &Path) -> Option<MotionPhotoFacts> {
    if !allowed_extension(path) {
        return None;
    }
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() == 0 || metadata.len() > MAX_MOTION_PHOTO_PROBE_BYTES {
        return None;
    }
    let report = match livmo_core::inspect_path(path) {
        Ok(report) => report,
        Err(_) => {
            let header = read_range(
                path,
                0,
                usize::try_from(metadata.len().min(XMP_SCAN_BYTES as u64)).ok()?,
            )?;
            return inspect_motion_photo_offset(path, &header, metadata.len());
        }
    };
    let base = |kind: MotionPhotoKind,
                version: Option<MotionPhotoVersion>,
                storage: &'static str| MotionPhotoFacts {
        kind,
        container: container_label(&report),
        version_code: version.map(|version| version.as_str()),
        version_label: version_label(kind, version),
        storage,
        paired_video: None,
        asset_id: report.asset_id.clone(),
        video_offset: report.video_offset,
        video_length: report.video_length,
        video_duration_ms: None,
        presentation_timestamp_us: report.presentation_timestamp_us,
        file_size: report.file_size,
    };
    match report.kind {
        MediaKind::MotionPhoto => {
            let mut facts = base(
                MotionPhotoKind::EmbeddedVideo,
                report.motion_version,
                "同一文件内嵌 MP4",
            );
            facts.video_duration_ms = embedded_duration(path, &report);
            Some(facts)
        }
        MediaKind::LivePhotoImage => {
            let paired = find_live_photo_video_pair(path);
            let mut facts = base(MotionPhotoKind::LivePhotoPair, None, "与同名 MOV／MP4 配对");
            facts.video_duration_ms = paired.as_deref().and_then(paired_duration);
            facts.video_length = paired
                .as_deref()
                .and_then(|video| std::fs::metadata(video).ok())
                .map(|video| video.len())
                .or(facts.video_length);
            facts.paired_video = paired;
            Some(facts)
        }
        MediaKind::LivePhotoVideo => {
            let bytes = std::fs::read(path).ok()?;
            let mut facts = base(MotionPhotoKind::LivePhotoVideo, None, "独立 QuickTime MOV");
            facts.video_duration_ms = duration_from_mov_bytes(&bytes);
            Some(facts)
        }
        _ if report.kind == MediaKind::StillImage => {
            let header = read_range(
                path,
                0,
                usize::try_from(metadata.len().min(XMP_SCAN_BYTES as u64)).ok()?,
            )?;
            inspect_motion_photo_offset(path, &header, metadata.len())
        }
        _ => None,
    }
}

/// Extract the embedded video, or remux a paired Live Photo MOV, into a clean
/// standalone `.mp4`. Video streams are copied without re-encoding.
pub fn extract_motion_photo_video(input: &Path, output_mp4: &Path) -> Result<u64, String> {
    match livmo_core::extract_motion_video(input, output_mp4) {
        Ok(written) => Ok(written),
        Err(error) => {
            let file_size = std::fs::metadata(input)
                .map_err(|_| error.to_string())?
                .len();
            let header = read_range(
                input,
                0,
                usize::try_from(file_size.min(XMP_SCAN_BYTES as u64))
                    .map_err(|_| error.to_string())?,
            )
            .ok_or_else(|| error.to_string())?;
            let facts = inspect_motion_photo_offset(input, &header, file_size)
                .ok_or_else(|| error.to_string())?;
            let offset = usize::try_from(facts.video_offset.ok_or_else(|| error.to_string())?)
                .map_err(|_| error.to_string())?;
            let length = usize::try_from(facts.video_length.ok_or_else(|| error.to_string())?)
                .map_err(|_| error.to_string())?;
            let raw = read_range(input, offset as u64, length).ok_or_else(|| error.to_string())?;
            let normalized =
                livmo_core::mov::mov_to_motion_mp4(&raw).unwrap_or_else(|_| raw.to_vec());
            if let Some(parent) = output_mp4.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|write| write.to_string())?;
                }
            }
            std::fs::write(output_mp4, &normalized).map_err(|write| write.to_string())?;
            Ok(normalized.len() as u64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_pixel_motion_photo_offset_variant_is_detected() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/motion_photo_pixel_synth.jpg");
        let facts = probe_motion_photo_path(&fixture).expect("motion photo facts");
        assert_eq!(facts.kind, MotionPhotoKind::EmbeddedVideo);
        assert_eq!(facts.container, "JPEG");
        assert_eq!(facts.version_code, Some("motion_photo_offset"));
        assert_eq!(facts.version_label, "Google Motion Photo (GCamera offset)");
        assert!(facts.video_offset.is_some());
        assert!(facts.video_length.unwrap_or(0) > 0);

        let output = std::env::temp_dir().join(format!(
            "still-core-synthetic-offset-{}.mp4",
            std::process::id()
        ));
        let extracted = extract_motion_photo_video(&fixture, &output);
        let bytes = std::fs::read(&output).unwrap_or_default();
        let _ = std::fs::remove_file(&output);
        assert!(extracted.is_ok(), "extract failed: {extracted:?}");
        assert!(extracted.unwrap() > 2_000);
        assert!(inspect_mov(&bytes).is_ok());
    }

    #[test]
    #[ignore = "manual validation against the real Pixel Motion Photo sample in 参考项目"]
    fn real_pixel_motion_photo_extracts_normalized_mp4() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../../参考项目/可复用-宽松许可/MotionExtract/tests/MotionExtract.Tests/CameraFiles/PXL_20220613_003727701.MP.jpg",
        );
        let facts = probe_motion_photo_path(&fixture).expect("real Pixel motion photo facts");
        assert_eq!(facts.kind, MotionPhotoKind::EmbeddedVideo);
        assert_eq!(facts.version_code, Some("v1"));
        assert_eq!(facts.version_label, "Google Motion Photo v1");
        assert!(facts.video_duration_ms.unwrap_or(0) > 0);

        let output =
            std::env::temp_dir().join(format!("still-core-real-motion-{}.mp4", std::process::id()));
        let result = extract_motion_photo_video(&fixture, &output);
        let output_bytes = std::fs::read(&output).unwrap_or_default();
        let _ = std::fs::remove_file(&output);
        assert!(result.is_ok(), "extract failed: {result:?}");
        assert!(result.unwrap() > 1_000_000);
        assert!(livmo_core::mov::inspect_mov(&output_bytes).is_ok());
    }

    #[test]
    fn ordinary_jpeg_is_not_classified_as_motion_photo() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/photos/ocean.jpg");
        assert!(probe_motion_photo_path(&fixture).is_none());
    }
}
