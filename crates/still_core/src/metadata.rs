use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use exif::{Exif, In, Tag, Value};

const TEXT_BYTES: usize = 96;
const DATE_BYTES: usize = 32;
const COLOR_TEXT_BYTES: usize = 96;

/// 单个 ICC profile 与 PNG 元数据读取共用的内存硬上限。它是防御资源耗尽的
/// 边界，不代表支持 PNG 解码预算内的任意超大 ICC 色彩管线。
pub const MAX_COLOR_PROFILE_BYTES: usize = 4 * 1024 * 1024;
pub const COLOR_FLAG_ICC_VALID: u32 = 1 << 0;
pub const COLOR_FLAG_ICC_DESCRIPTION: u32 = 1 << 1;
pub const COLOR_FLAG_CICP: u32 = 1 << 2;
pub const COLOR_FLAG_DIRECT_SRGB_SAFE: u32 = 1 << 3;

/// ABI v1 的 PNG／WebP 色彩只读事实。全部字段定长、按值复制，不携带原生指针。
/// cICP 四字段保存容器原值；未出现该块时四字段均为 0 且 flags 不含 CICP。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StillCoreColorFacts {
    pub flags: u32,
    pub icc_description: [u8; COLOR_TEXT_BYTES],
    pub cicp_primaries: u8,
    pub cicp_transfer: u8,
    pub cicp_matrix: u8,
    pub cicp_full_range: u8,
    pub display_label: [u8; COLOR_TEXT_BYTES],
}

impl StillCoreColorFacts {
    pub const fn empty() -> Self {
        Self {
            flags: 0,
            icc_description: [0; COLOR_TEXT_BYTES],
            cicp_primaries: 0,
            cicp_transfer: 0,
            cicp_matrix: 0,
            cicp_full_range: 0,
            display_label: [0; COLOR_TEXT_BYTES],
        }
    }
}

/// ABI v1 的新可选只读符号输出。固定宽度数组避免分配器所有权跨 FFI；未出现的
/// 文本清空、数值清0，flags bit0 表示读到了容器 EXIF。
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StillCoreExifFacts {
    pub flags: u32,
    pub orientation: u32,
    pub iso: u32,
    pub focal_length_35mm: u32,
    pub color_space: u32,
    pub exposure_num: u32,
    pub exposure_den: u32,
    pub fnumber_num: u32,
    pub fnumber_den: u32,
    pub focal_num: u32,
    pub focal_den: u32,
    pub exposure_bias_num: i32,
    pub exposure_bias_den: u32,
    pub make: [u8; TEXT_BYTES],
    pub model: [u8; TEXT_BYTES],
    pub lens_model: [u8; TEXT_BYTES],
    pub software: [u8; TEXT_BYTES],
    pub date_time_original: [u8; DATE_BYTES],
}

impl StillCoreExifFacts {
    const fn empty() -> Self {
        Self {
            flags: 0,
            orientation: 0,
            iso: 0,
            focal_length_35mm: 0,
            color_space: 0,
            exposure_num: 0,
            exposure_den: 0,
            fnumber_num: 0,
            fnumber_den: 0,
            focal_num: 0,
            focal_den: 0,
            exposure_bias_num: 0,
            exposure_bias_den: 0,
            make: [0; TEXT_BYTES],
            model: [0; TEXT_BYTES],
            lens_model: [0; TEXT_BYTES],
            software: [0; TEXT_BYTES],
            date_time_original: [0; DATE_BYTES],
        }
    }
}

fn field(exif: &Exif, tag: Tag, ifd: In) -> Option<&Value> {
    exif.get_field(tag, ifd).map(|field| &field.value)
}

fn unsigned(exif: &Exif, tag: Tag, ifd: In) -> u32 {
    field(exif, tag, ifd)
        .and_then(|value| value.get_uint(0))
        .unwrap_or(0)
}

fn unsigned_rational(exif: &Exif, tag: Tag, ifd: In) -> (u32, u32) {
    match field(exif, tag, ifd) {
        Some(Value::Rational(values)) => values
            .first()
            .map(|value| (value.num, value.denom))
            .unwrap_or((0, 0)),
        Some(Value::SRational(values)) => values
            .first()
            .filter(|value| value.num >= 0 && value.denom >= 0)
            .map(|value| (value.num as u32, value.denom as u32))
            .unwrap_or((0, 0)),
        _ => (0, 0),
    }
}

fn signed_rational(exif: &Exif, tag: Tag, ifd: In) -> (i32, u32) {
    match field(exif, tag, ifd) {
        Some(Value::SRational(values)) => values
            .first()
            .filter(|value| value.denom >= 0)
            .map(|value| (value.num, value.denom as u32))
            .unwrap_or((0, 0)),
        Some(Value::Rational(values)) => values
            .first()
            .map(|value| (value.num as i32, value.denom))
            .unwrap_or((0, 0)),
        _ => (0, 0),
    }
}

fn ascii_field(exif: &Exif, tag: Tag, ifd: In) -> Option<String> {
    let Value::Ascii(values) = field(exif, tag, ifd)? else {
        return None;
    };
    let bytes = values.first()?;
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    let text = String::from_utf8_lossy(&bytes[..end]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn put_text<const N: usize>(target: &mut [u8; N], text: Option<String>) {
    if let Some(text) = text {
        let bytes = text.as_bytes();
        let count = bytes.len().min(N.saturating_sub(1));
        target[..count].copy_from_slice(&bytes[..count]);
    }
}

fn fill(exif: &Exif) -> StillCoreExifFacts {
    let mut facts = StillCoreExifFacts::empty();
    facts.flags = 1;
    facts.orientation = unsigned(exif, Tag::Orientation, In::PRIMARY);
    facts.iso = unsigned(exif, Tag::PhotographicSensitivity, In::PRIMARY);
    facts.focal_length_35mm = unsigned(exif, Tag::FocalLengthIn35mmFilm, In::PRIMARY);
    facts.color_space = unsigned(exif, Tag::ColorSpace, In::PRIMARY);
    (facts.exposure_num, facts.exposure_den) =
        unsigned_rational(exif, Tag::ExposureTime, In::PRIMARY);
    (facts.fnumber_num, facts.fnumber_den) = unsigned_rational(exif, Tag::FNumber, In::PRIMARY);
    (facts.focal_num, facts.focal_den) = unsigned_rational(exif, Tag::FocalLength, In::PRIMARY);
    (facts.exposure_bias_num, facts.exposure_bias_den) =
        signed_rational(exif, Tag::ExposureBiasValue, In::PRIMARY);
    put_text(&mut facts.make, ascii_field(exif, Tag::Make, In::PRIMARY));
    put_text(&mut facts.model, ascii_field(exif, Tag::Model, In::PRIMARY));
    put_text(
        &mut facts.lens_model,
        ascii_field(exif, Tag::LensModel, In::PRIMARY),
    );
    put_text(
        &mut facts.software,
        ascii_field(exif, Tag::Software, In::PRIMARY),
    );
    put_text(
        &mut facts.date_time_original,
        ascii_field(exif, Tag::DateTimeOriginal, In::PRIMARY),
    );
    facts
}

/// 只读容器 EXIF；没有 EXIF、损坏或不支持容器返回 None，由旧 Dart 读取器回退。
pub fn read_exif_path(path: &str) -> Option<StillCoreExifFacts> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    let mut signature = [0u8; 4];
    if file.read_exact(&mut signature).is_ok()
        && skip_unbounded_tiff_exif_scan(&signature, file_len)
    {
        return None;
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut reader = BufReader::new(file);
    let exif = exif::Reader::new().read_from_container(&mut reader).ok()?;
    Some(fill(&exif))
}

/// `kamadak-exif` reads an entire TIFF container into memory looking for
/// EXIF fields. Multi-gigabyte scans are image documents, not camera EXIF
/// carriers; skip that copy above 64 MiB and keep bounded preview opening.
fn skip_unbounded_tiff_exif_scan(signature: &[u8], file_len: u64) -> bool {
    const MAX_TIFF_EXIF_SCAN_BYTES: u64 = 64 * 1024 * 1024;
    let tiff = signature == [0x49, 0x49, 0x2a, 0x00] || signature == [0x4d, 0x4d, 0x00, 0x2a];
    tiff && file_len > MAX_TIFF_EXIF_SCAN_BYTES
}

/// # Safety
/// path_utf8 为 NUL 结尾 UTF-8；out 至少有完整 StillCoreExifFacts 可写空间。
#[no_mangle]
pub unsafe extern "C" fn still_core_read_exif_path(
    path_utf8: *const std::ffi::c_char,
    out: *mut StillCoreExifFacts,
) -> i32 {
    if path_utf8.is_null() || out.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    out.write(StillCoreExifFacts::empty());
    let Ok(path) = std::ffi::CStr::from_ptr(path_utf8).to_str() else {
        return -2;
    };
    match std::panic::catch_unwind(|| read_exif_path(path)) {
        Ok(Some(facts)) => {
            out.write(facts);
            crate::STILL_CORE_OK
        }
        Ok(None) => -3,
        Err(_) => crate::raster::STILL_CORE_PANIC_GUARDED,
    }
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<usize> {
    let value = bytes.get(offset..offset + 4)?;
    Some(u32::from_be_bytes(value.try_into().ok()?) as usize)
}

fn icc_description(profile: &[u8]) -> Option<String> {
    if profile.len() < 132 {
        return None;
    }
    let count = be_u32(profile, 128)?.min(256);
    for index in 0..count {
        let entry = 132 + index * 12;
        if entry + 12 > profile.len() {
            break;
        }
        if &profile[entry..entry + 4] != b"desc" {
            continue;
        }
        let start = be_u32(profile, entry + 4)?;
        let size = be_u32(profile, entry + 8)?;
        if size < 12 || start.checked_add(size)? > profile.len() {
            continue;
        }
        let result = if &profile[start..start + 4] == b"desc" {
            let length = be_u32(profile, start + 8)?;
            if length > 0 && start + 12 + length <= profile.len() {
                let bytes = &profile[start + 12..start + 12 + length - 1];
                Some(
                    bytes
                        .iter()
                        .map(|&byte| char::from(byte))
                        .collect::<String>(),
                )
            } else {
                None
            }
        } else if &profile[start..start + 4] == b"mluc" && be_u32(profile, start + 8)? > 0 {
            let length = be_u32(profile, start + 20)?;
            let text_offset = be_u32(profile, start + 24)?;
            let text_start = start.checked_add(text_offset)?;
            if length > 0 && text_start.checked_add(length)? <= profile.len() {
                let units: Vec<u16> = profile[text_start..text_start + length]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect();
                String::from_utf16(&units).ok()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(text) = result {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// 只扫描 JPEG APP2 ICC_PROFILE 分段并解析 desc／mluc 文本；不解码像素。
pub fn read_jpeg_icc_description_path(path: &str) -> Option<String> {
    let mut reader = BufReader::new(File::open(path).ok()?);
    let mut signature = [0u8; 2];
    reader.read_exact(&mut signature).ok()?;
    if signature != [0xff, 0xd8] {
        return None;
    }
    let mut chunks: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    let mut expected = None;
    loop {
        let mut prefix = [0u8; 1];
        reader.read_exact(&mut prefix).ok()?;
        if prefix[0] != 0xff {
            return None;
        }
        let mut marker = [0xffu8; 1];
        loop {
            reader.read_exact(&mut marker).ok()?;
            if marker[0] != 0xff {
                break;
            }
        }
        match marker[0] {
            0xd9 | 0xda => break,
            0x01 | 0xd0..=0xd8 => continue,
            _ => {}
        }
        let mut length_bytes = [0u8; 2];
        reader.read_exact(&mut length_bytes).ok()?;
        let length = usize::from(u16::from_be_bytes(length_bytes));
        if length < 2 {
            return None;
        }
        let payload_len = length - 2;
        if marker[0] == 0xe2 && payload_len >= 14 {
            let mut payload = vec![0u8; payload_len];
            reader.read_exact(&mut payload).ok()?;
            if payload.starts_with(b"ICC_PROFILE\0") {
                let sequence = payload[12];
                let count = payload[13];
                if sequence == 0 || count == 0 || sequence > count {
                    return None;
                }
                if expected.replace(count).is_some_and(|old| old != count) {
                    return None;
                }
                if payload_len > 14 {
                    chunks.insert(sequence, payload[14..].to_vec());
                }
            }
        } else {
            reader.seek(SeekFrom::Current(payload_len as i64)).ok()?;
        }
        if let Some(count) = expected {
            if chunks.len() == usize::from(count)
                && (1..=count).all(|sequence| chunks.contains_key(&sequence))
            {
                let total: usize = chunks.values().map(Vec::len).sum();
                if total > 16 * 1024 * 1024 {
                    return None;
                }
                let mut profile = Vec::with_capacity(total);
                for sequence in 1..=count {
                    profile.extend_from_slice(&chunks[&sequence]);
                }
                return icc_description(&profile);
            }
        }
    }
    None
}

/// # Safety
/// path_utf8 为 NUL 结尾 UTF-8；out_text 至少可写 out_len 字节。
#[no_mangle]
pub unsafe extern "C" fn still_core_read_jpeg_icc_path(
    path_utf8: *const std::ffi::c_char,
    out_text: *mut u8,
    out_len: usize,
) -> i32 {
    if path_utf8.is_null() || out_text.is_null() || out_len == 0 {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    let Ok(path) = std::ffi::CStr::from_ptr(path_utf8).to_str() else {
        return -2;
    };
    match std::panic::catch_unwind(|| read_jpeg_icc_description_path(path)) {
        Ok(Some(text)) => {
            let bytes = text.as_bytes();
            if bytes.len() >= out_len {
                return -7;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_text, bytes.len());
            out_text.add(bytes.len()).write(0);
            bytes.len() as i32
        }
        Ok(None) => -3,
        Err(_) => crate::raster::STILL_CORE_PANIC_GUARDED,
    }
}

fn fixed_color_text(text: &str) -> Option<[u8; COLOR_TEXT_BYTES]> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() >= COLOR_TEXT_BYTES {
        return None;
    }
    let mut output = [0; COLOR_TEXT_BYTES];
    output[..bytes.len()].copy_from_slice(bytes);
    Some(output)
}

/// ICC 头部、声明长度与 tag table 的结构校验。这里不解释色彩空间变换，
/// 只确认 profile 足够完整，适合把描述文本作为只读事实交给 UI。
fn icc_profile_valid(profile: &[u8]) -> bool {
    if !(132..=MAX_COLOR_PROFILE_BYTES).contains(&profile.len()) || &profile[36..40] != b"acsp" {
        return false;
    }
    let Some(declared) = be_u32(profile, 0) else {
        return false;
    };
    if declared < 132 || declared > profile.len() {
        return false;
    }
    let Some(count) = be_u32(profile, 128) else {
        return false;
    };
    count <= 256 && 132 + count * 12 <= declared
}

/// 与 Dart `_colorSpaceLabel` 的 ICC 文本规则保持一致；只有明确的 sRGB
/// 描述才能作为直接按 sRGB 显示的保守依据。
fn icc_display_label(description: &str) -> String {
    let lower = description.to_ascii_lowercase();
    if lower.contains("srgb") {
        "sRGB".to_owned()
    } else if lower.contains("display p3") || lower.contains("p3") {
        "Display P3".to_owned()
    } else if lower.contains("adobe rgb") {
        "Adobe RGB".to_owned()
    } else {
        description.to_owned()
    }
}

fn icc_color_facts(profile: &[u8]) -> Option<StillCoreColorFacts> {
    if !icc_profile_valid(profile) {
        return None;
    }
    let declared = be_u32(profile, 0)?;
    let mut facts = StillCoreColorFacts::empty();
    facts.flags = COLOR_FLAG_ICC_VALID;
    let Some(description) = icc_description(&profile[..declared]) else {
        return Some(facts);
    };
    if let Some(text) = fixed_color_text(&description) {
        facts.flags |= COLOR_FLAG_ICC_DESCRIPTION;
        facts.icc_description = text;
    }
    let label = icc_display_label(&description);
    if let Some(text) = fixed_color_text(&label) {
        facts.display_label = text;
    }
    if label == "sRGB" {
        facts.flags |= COLOR_FLAG_DIRECT_SRGB_SAFE;
    }
    Some(facts)
}

#[derive(Clone, Copy)]
struct Cicp {
    primaries: u8,
    transfer: u8,
    matrix: u8,
    full_range: u8,
}

/// 仅凭“原色 1”不能说明传递曲线是 sRGB。这里要求 ITU-T H.273 的
/// BT.709 原色、IEC 61966-2-1（sRGB）传递曲线、RGB 单位矩阵与全范围同时成立。
fn cicp_is_safe_srgb(cicp: Cicp) -> bool {
    (cicp.primaries, cicp.transfer, cicp.matrix, cicp.full_range) == (1, 13, 0, 1)
}

fn cicp_display_label(cicp: Cicp) -> Option<&'static str> {
    if cicp_is_safe_srgb(cicp) {
        return Some("sRGB（CICP）");
    }
    match cicp.primaries {
        12 => Some("Display P3（CICP）"),
        9 => Some("BT.2020（CICP）"),
        _ => None,
    }
}

fn apply_cicp(facts: &mut StillCoreColorFacts, cicp: Cicp) {
    facts.flags |= COLOR_FLAG_CICP;
    facts.cicp_primaries = cicp.primaries;
    facts.cicp_transfer = cicp.transfer;
    facts.cicp_matrix = cicp.matrix;
    facts.cicp_full_range = cicp.full_range;
    // cICP 是 PNG 规范中优先级最高的色彩块；存在时不能把 ICC 描述标签或
    // 安全结论继续当成当前显示依据。
    facts.flags &= !COLOR_FLAG_DIRECT_SRGB_SAFE;
    facts.display_label = [0; COLOR_TEXT_BYTES];
    if let Some(label) = cicp_display_label(cicp) {
        if let Some(text) = fixed_color_text(label) {
            facts.display_label = text;
        }
    }
    if cicp_is_safe_srgb(cicp) {
        facts.flags |= COLOR_FLAG_DIRECT_SRGB_SAFE;
    }
}

/// 只读 PNG 元数据直到图像数据边界。`png` crate 使用有上限的 inflate，
/// 文本块忽略；不对 IDAT 解压像素。
fn read_png_color_facts_path(path: &str) -> Option<StillCoreColorFacts> {
    let file = File::open(path).ok()?;
    let mut decoder = png::Decoder::new_with_limits(
        BufReader::new(file),
        png::Limits {
            bytes: MAX_COLOR_PROFILE_BYTES,
        },
    );
    decoder.set_ignore_text_chunk(true);
    let reader = decoder.read_info().ok()?;
    let info = reader.info();
    let mut facts = StillCoreColorFacts::empty();
    if let Some(profile) = info.icc_profile.as_deref() {
        if let Some(icc) = icc_color_facts(profile) {
            facts = icc;
        }
    }
    if let Some(cicp) = info.coding_independent_code_points {
        apply_cicp(
            &mut facts,
            Cicp {
                primaries: cicp.color_primaries,
                transfer: cicp.transfer_function,
                matrix: cicp.matrix_coefficients,
                full_range: u8::from(cicp.is_video_full_range_image),
            },
        );
    }
    (facts.flags & (COLOR_FLAG_ICC_VALID | COLOR_FLAG_CICP) != 0).then_some(facts)
}

/// 按 RIFF 声明长度逐块跳过像素数据，只把有上限的顶层 ICCP 块读入内存。
fn read_webp_color_facts_path(path: &str) -> Option<StillCoreColorFacts> {
    let file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    let mut reader = BufReader::new(file);
    let mut header = [0u8; 12];
    reader.read_exact(&mut header).ok()?;
    if &header[..4] != b"RIFF" || &header[8..12] != b"WEBP" {
        return None;
    }
    let riff_size = u64::from(u32::from_le_bytes(header[4..8].try_into().ok()?));
    if riff_size < 4 || 8u64.checked_add(riff_size)? != file_len {
        return None;
    }
    let mut position = 12u64;
    let mut profile = None;
    while position < file_len {
        if file_len - position < 8 {
            return None;
        }
        let mut chunk_header = [0u8; 8];
        reader.read_exact(&mut chunk_header).ok()?;
        position += 8;
        let chunk_size = u64::from(u32::from_le_bytes(chunk_header[4..8].try_into().ok()?));
        let padded_size = chunk_size.checked_add(chunk_size & 1)?;
        if padded_size > file_len - position {
            return None;
        }
        let mut skip = padded_size;
        if &chunk_header[..4] == b"ICCP" {
            if profile.is_some() || chunk_size == 0 || chunk_size > MAX_COLOR_PROFILE_BYTES as u64 {
                return None;
            }
            let mut bytes = vec![0u8; chunk_size as usize];
            reader.read_exact(&mut bytes).ok()?;
            profile = Some(bytes);
            skip = padded_size - chunk_size;
        }
        if skip != 0 {
            reader.seek(SeekFrom::Current(skip as i64)).ok()?;
        }
        position += padded_size;
    }
    icc_color_facts(&profile?)
}

/// 读取 PNG／WebP 的 ICC 描述、cICP 原值与保守显示事实；其他容器、没有
/// 可确认事实或解析失败返回 None，由 Dart 旧读取器无损保留。
pub fn read_color_facts_path(path: &str) -> Option<StillCoreColorFacts> {
    let mut file = File::open(path).ok()?;
    let mut signature = [0u8; 12];
    file.read_exact(&mut signature[..8]).ok()?;
    if signature[..8] == [137, 80, 78, 71, 13, 10, 26, 10] {
        return read_png_color_facts_path(path);
    }
    if &signature[..4] == b"RIFF" {
        file.read_exact(&mut signature[8..12]).ok()?;
        if &signature[8..12] == b"WEBP" {
            return read_webp_color_facts_path(path);
        }
    }
    None
}

/// # Safety
/// path_utf8 为 NUL 结尾 UTF-8；out 至少有完整 StillCoreColorFacts 可写空间。
#[no_mangle]
pub unsafe extern "C" fn still_core_read_color_facts_path(
    path_utf8: *const std::ffi::c_char,
    out: *mut StillCoreColorFacts,
) -> i32 {
    if path_utf8.is_null() || out.is_null() {
        return crate::STILL_CORE_ERROR_NULL_POINTER;
    }
    out.write(StillCoreColorFacts::empty());
    let Ok(path) = std::ffi::CStr::from_ptr(path_utf8).to_str() else {
        return -2;
    };
    match std::panic::catch_unwind(|| read_color_facts_path(path)) {
        Ok(Some(facts)) => {
            out.write(facts);
            crate::STILL_CORE_OK
        }
        Ok(None) => -3,
        Err(_) => crate::raster::STILL_CORE_PANIC_GUARDED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static FIXTURE_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn put_be_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn icc_desc_profile(description: &str) -> Vec<u8> {
        let text = description.as_bytes();
        let total = 156 + text.len() + 1;
        let mut profile = vec![0u8; total];
        put_be_u32(&mut profile, 0, total as u32);
        profile[36..40].copy_from_slice(b"acsp");
        put_be_u32(&mut profile, 128, 1);
        profile[132..136].copy_from_slice(b"desc");
        put_be_u32(&mut profile, 136, 144);
        put_be_u32(&mut profile, 140, (total - 144) as u32);
        profile[144..148].copy_from_slice(b"desc");
        put_be_u32(&mut profile, 152, (text.len() + 1) as u32);
        profile[156..156 + text.len()].copy_from_slice(text);
        profile
    }

    fn icc_mluc_profile(description: &str) -> Vec<u8> {
        let units: Vec<u16> = description.encode_utf16().collect();
        let text_len = units.len() * 2;
        let total = 172 + text_len;
        let mut profile = vec![0u8; total];
        put_be_u32(&mut profile, 0, total as u32);
        profile[36..40].copy_from_slice(b"acsp");
        put_be_u32(&mut profile, 128, 1);
        profile[132..136].copy_from_slice(b"desc");
        put_be_u32(&mut profile, 136, 144);
        put_be_u32(&mut profile, 140, (total - 144) as u32);
        profile[144..148].copy_from_slice(b"mluc");
        put_be_u32(&mut profile, 152, 1);
        put_be_u32(&mut profile, 156, 12);
        profile[160..162].copy_from_slice(b"en");
        profile[162..164].copy_from_slice(b"US");
        put_be_u32(&mut profile, 164, text_len as u32);
        put_be_u32(&mut profile, 168, 28);
        for (index, unit) in units.into_iter().enumerate() {
            profile[172 + index * 2..174 + index * 2].copy_from_slice(&unit.to_be_bytes());
        }
        profile
    }

    fn encode_png(profile: Option<&[u8]>, cicp: Option<[u8; 4]>) -> Vec<u8> {
        let mut info = png::Info::with_size(2, 2);
        info.color_type = png::ColorType::Rgba;
        info.bit_depth = png::BitDepth::Eight;
        info.icc_profile = profile.map(std::borrow::Cow::Borrowed);
        let mut output = Vec::new();
        {
            let encoder = png::Encoder::with_info(&mut output, info).unwrap();
            let mut writer = encoder.write_header().unwrap();
            if let Some(bytes) = cicp {
                writer.write_chunk(png::chunk::cICP, &bytes).unwrap();
            }
            writer.write_image_data(&[255; 16]).unwrap();
            writer.finish().unwrap();
        }
        output
    }

    fn write_fixture(label: &str, bytes: &[u8]) -> PathBuf {
        let id = FIXTURE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "still-core-color-{}-{}-{label}",
            std::process::id(),
            id
        ));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn fixed_str(bytes: &[u8]) -> &str {
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        std::str::from_utf8(&bytes[..end]).unwrap()
    }

    fn append_riff_chunk(output: &mut Vec<u8>, fourcc: &[u8; 4], data: &[u8]) {
        output.extend_from_slice(fourcc);
        output.extend_from_slice(&(data.len() as u32).to_le_bytes());
        output.extend_from_slice(data);
        if data.len() & 1 == 1 {
            output.push(0);
        }
    }

    fn riff_webp(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        for (fourcc, data) in chunks {
            append_riff_chunk(&mut body, fourcc, data);
        }
        let mut output = b"RIFF".to_vec();
        output.extend_from_slice(&(body.len() as u32).to_le_bytes());
        output.extend_from_slice(&body);
        output
    }

    #[test]
    fn reads_png_icc_description_and_validity_with_bounded_fallback() {
        let profile = icc_desc_profile("sRGB IEC61966-2.1");
        let bytes = encode_png(Some(&profile), None);
        let path = write_fixture("srgb.png", &bytes);
        let facts = read_color_facts_path(path.to_str().unwrap()).unwrap();
        assert_eq!(
            facts.flags,
            COLOR_FLAG_ICC_VALID | COLOR_FLAG_ICC_DESCRIPTION | COLOR_FLAG_DIRECT_SRGB_SAFE
        );
        assert_eq!(fixed_str(&facts.icc_description), "sRGB IEC61966-2.1");
        assert_eq!(fixed_str(&facts.display_label), "sRGB");
        assert_eq!(facts.cicp_primaries, 0);
        let _ = std::fs::remove_file(&path);

        let mut corrupt = bytes.clone();
        let iccp = corrupt
            .windows(4)
            .position(|window| window == b"iCCP")
            .unwrap();
        corrupt[iccp + 8] ^= 0x40;
        let path = write_fixture("corrupt.png", &corrupt);
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);

        let mut huge = vec![0u8; MAX_COLOR_PROFILE_BYTES + 1];
        put_be_u32(&mut huge, 0, (MAX_COLOR_PROFILE_BYTES + 1) as u32);
        huge[36..40].copy_from_slice(b"acsp");
        let path = write_fixture("oversized.png", &encode_png(Some(&huge), None));
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);

        let path = write_fixture("plain.png", &encode_png(None, None));
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn giant_tiff_skips_unbounded_exif_container_scan() {
        let limit = 64 * 1024 * 1024;
        assert!(skip_unbounded_tiff_exif_scan(
            &[0x49, 0x49, 0x2a, 0x00],
            limit + 1
        ));
        assert!(skip_unbounded_tiff_exif_scan(
            &[0x4d, 0x4d, 0x00, 0x2a],
            limit + 1
        ));
        assert!(!skip_unbounded_tiff_exif_scan(
            &[0x49, 0x49, 0x2a, 0x00],
            limit
        ));
        assert!(!skip_unbounded_tiff_exif_scan(
            &[0xff, 0xd8, 0xff, 0xe1],
            limit + 1
        ));
    }

    #[test]
    fn png_cicp_preserves_raw_values_and_only_srgb_transfer_is_safe() {
        for (raw, label, safe) in [
            ([1, 13, 0, 1], Some("sRGB（CICP）"), true),
            ([9, 16, 0, 1], Some("BT.2020（CICP）"), false),
            ([9, 18, 0, 1], Some("BT.2020（CICP）"), false),
            ([12, 16, 0, 1], Some("Display P3（CICP）"), false),
            ([1, 16, 0, 1], None, false),
            ([1, 13, 0, 0], None, false),
        ] {
            let bytes = encode_png(None, Some(raw));
            let path = write_fixture(
                &format!("cicp-{}-{}-{}-{}.png", raw[0], raw[1], raw[2], raw[3]),
                &bytes,
            );
            let facts = read_color_facts_path(path.to_str().unwrap()).unwrap();
            assert_eq!(facts.flags & COLOR_FLAG_CICP, COLOR_FLAG_CICP);
            assert_eq!(facts.flags & COLOR_FLAG_ICC_VALID, 0);
            assert_eq!(
                [
                    facts.cicp_primaries,
                    facts.cicp_transfer,
                    facts.cicp_matrix,
                    facts.cicp_full_range
                ],
                raw
            );
            assert_eq!(
                (facts.flags & COLOR_FLAG_DIRECT_SRGB_SAFE != 0),
                safe,
                "{raw:?}"
            );
            assert_eq!(
                (label.is_some()).then(|| fixed_str(&facts.display_label)),
                label,
                "{raw:?}"
            );
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn reads_webp_riff_icc_and_rejects_duplicate_or_out_of_bounds_chunks() {
        let profile = icc_mluc_profile("Display P3");
        assert!(icc_profile_valid(&profile));
        assert_eq!(icc_description(&profile).as_deref(), Some("Display P3"));
        let junk = [1u8, 2, 3];
        let bytes = riff_webp(&[(b"JUNK", &junk), (b"ICCP", &profile)]);
        let path = write_fixture("display-p3.webp", &bytes);
        let facts = read_color_facts_path(path.to_str().unwrap()).unwrap();
        assert_eq!(
            facts.flags,
            COLOR_FLAG_ICC_VALID | COLOR_FLAG_ICC_DESCRIPTION
        );
        assert_eq!(fixed_str(&facts.icc_description), "Display P3");
        assert_eq!(fixed_str(&facts.display_label), "Display P3");
        let _ = std::fs::remove_file(&path);

        let duplicate = riff_webp(&[(b"ICCP", &profile), (b"ICCP", &profile)]);
        let path = write_fixture("duplicate.webp", &duplicate);
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);

        let mut wrong_size = bytes.clone();
        let declared = u32::from_le_bytes(wrong_size[4..8].try_into().unwrap());
        wrong_size[4..8].copy_from_slice(&(declared - 2).to_le_bytes());
        let path = write_fixture("wrong-riff-size.webp", &wrong_size);
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);

        let mut chunk_overflow = bytes.clone();
        let iccp = chunk_overflow
            .windows(4)
            .position(|window| window == b"ICCP")
            .unwrap();
        chunk_overflow[iccp + 4..iccp + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        let path = write_fixture("chunk-overflow.webp", &chunk_overflow);
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);

        let plain = riff_webp(&[(b"VP8 ", &[0u8; 4])]);
        let path = write_fixture("plain.webp", &plain);
        assert!(read_color_facts_path(path.to_str().unwrap()).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    #[ignore = "manual check against the generated iPhone-like EXIF fixture"]
    fn inspect_generated_exif_fixture() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for relative in [
            "build/benchmark/exif-test.jpg",
            "build/benchmark/kamadak-exif.jpg",
            "build/benchmark/Canon_40D.jpg",
            "assets/photos/ocean.jpg",
            "assets/photos/architecture2.jpg",
            "assets/photos/forest.jpg",
            "assets/photos/mountain-lake.jpg",
            "assets/photos/starry-peak.jpg",
            "assets/photos/abstract.jpg",
        ] {
            let mut reader = BufReader::new(File::open(root.join(relative)).unwrap());
            let parsed = exif::Reader::new().read_from_container(&mut reader);
            match parsed {
                Ok(exif) => println!("{relative}: facts={:?}", fill(&exif)),
                Err(error) => println!("{relative}: parse_error={error}"),
            }
        }
    }
}
