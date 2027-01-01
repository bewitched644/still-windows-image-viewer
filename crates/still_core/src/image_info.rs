use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read, Seek, SeekFrom};

pub const FORMAT_UNKNOWN: u32 = 0;
pub const FORMAT_JPEG: u32 = 1;
pub const FORMAT_PNG: u32 = 2;
pub const FORMAT_WEBP: u32 = 3;
pub const FORMAT_GIF: u32 = 4;
pub const FORMAT_BMP: u32 = 5;
pub const FORMAT_TIFF: u32 = 6;
pub const FORMAT_QOI: u32 = 7;
pub const FORMAT_AVIF: u32 = 8;
pub const FORMAT_HEIF: u32 = 9;
pub const FORMAT_JXL: u32 = 10;
pub const FORMAT_PSD: u32 = 11;
pub const FORMAT_SVG: u32 = 12;
pub const FORMAT_RAW: u32 = 13;
pub const FORMAT_JPEG2000: u32 = 14;
/// Radiance RGBE（.hdr）：解码为线性 RGB32F 后色调映射显示。
pub const FORMAT_RADIANCE_HDR: u32 = 15;
/// OpenEXR（.exr）：首个非 deep RGB／RGBA 图层，半精度或浮点解码后色调映射显示。
pub const FORMAT_OPENEXR: u32 = 16;

pub const STILL_COLOR_MODEL_GRAY: u32 = 1;
pub const STILL_COLOR_MODEL_RGB: u32 = 2;
pub const STILL_COLOR_MODEL_RGBA: u32 = 3;
pub const STILL_COLOR_MODEL_INDEXED: u32 = 4;
pub const STILL_COLOR_MODEL_CMYK: u32 = 5;
pub const STILL_COLOR_MODEL_BGRA: u32 = 6;
pub const STILL_COLOR_MODEL_GRAY_ALPHA: u32 = 7;
pub const STILL_COLOR_MODEL_YUV_RGB: u32 = 8;

pub const IMAGE_FLAG_HAS_ALPHA: u32 = 1 << 0;
pub const IMAGE_FLAG_ORIENTATION_VALID: u32 = 1 << 1;

/// Dart FFI 读取的定长图片事实。字段只使用明确宽度，避免依赖平台 C 布局。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StillCoreImageInfo {
    pub format: u32,
    pub width: u32,
    pub height: u32,
    pub frame_count: u32,
    pub bits_per_channel: u32,
    pub color_model: u32,
    pub orientation: u32,
    pub flags: u32,
}

impl StillCoreImageInfo {
    #[allow(clippy::too_many_arguments)]
    fn new(
        format: u32,
        width: u32,
        height: u32,
        frame_count: u32,
        bits_per_channel: u32,
        color_model: u32,
        orientation: u32,
        has_alpha: bool,
    ) -> Result<Self, StillCoreProbeError> {
        if width == 0 || height == 0 || frame_count == 0 {
            return Err(StillCoreProbeError::InvalidData);
        }
        let mut flags = IMAGE_FLAG_ORIENTATION_VALID;
        if has_alpha {
            flags |= IMAGE_FLAG_HAS_ALPHA;
        }
        Ok(Self {
            format,
            width,
            height,
            frame_count,
            bits_per_channel,
            color_model,
            orientation: orientation.clamp(1, 8),
            flags,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StillCoreProbeError {
    InvalidPath,
    OpenFailed,
    ReadFailed,
    Unsupported,
    InvalidData,
}

impl StillCoreProbeError {
    pub const fn code(self) -> i32 {
        match self {
            Self::InvalidPath => -2,
            Self::OpenFailed => -3,
            Self::ReadFailed => -4,
            Self::Unsupported => -5,
            Self::InvalidData => -6,
        }
    }
}

impl From<std::io::Error> for StillCoreProbeError {
    fn from(_: std::io::Error) -> Self {
        Self::ReadFailed
    }
}

pub fn probe_path(path: &str) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    if path.is_empty() || path.contains('\0') {
        return Err(StillCoreProbeError::InvalidPath);
    }
    let path_obj = std::path::Path::new(path);
    let extension = path_obj
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "cr2"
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
    ) {
        return probe_raw_path(path);
    }
    let mut file = File::open(path).map_err(|_| StillCoreProbeError::OpenFailed)?;
    let mut header = [0u8; 32];
    let count = read_prefix(&mut file, &mut header)?;
    let bytes = &header[..count];
    file.seek(SeekFrom::Start(0))?;
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return parse_jpeg(&mut file);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return parse_png(&mut file);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return parse_webp(&mut file);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return parse_gif(&mut file);
    }
    if bytes.starts_with(b"BM") {
        return parse_bmp(&mut file);
    }
    if bytes.len() >= 4
        && ((bytes[0..4] == [b'I', b'I', 42, 0]) || (bytes[0..4] == [b'M', b'M', 0, 42]))
    {
        return parse_tiff(&mut file);
    }
    if bytes.starts_with(b"qoif") {
        return parse_qoi(bytes);
    }
    if is_radiance_hdr(bytes) {
        return probe_radiance_hdr(BufReader::new(file));
    }
    if is_openexr(bytes) {
        return probe_openexr(BufReader::new(file));
    }
    if bytes.starts_with(b"8BPS") {
        return parse_psd(bytes);
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return parse_iso_bmff_path(path_obj);
    }
    if bytes.starts_with(&[0xFF, 0x0A])
        || (bytes.len() >= 12 && &bytes[0..12] == b"\0\0\0\x0CJXL \r\n\x87\n")
    {
        return probe_jxl_path(path);
    }
    if extension == "svg" || extension == "svgz" {
        return probe_svg_path(path);
    }
    if is_jpeg2000(bytes) {
        return probe_jpeg2000_path(path);
    }
    if let Ok(raw) = flashraw::FlashRaw::open_path(path_obj) {
        return raw_info(&raw);
    }
    Err(StillCoreProbeError::Unsupported)
}

/// 与路径探测共用全部格式解析，只把输入换成调用方已经持有的编码字节。
/// 不写临时文件，不保留调用方切片。
pub fn probe_bytes(bytes: &[u8]) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    if bytes.is_empty() {
        return Err(StillCoreProbeError::InvalidData);
    }
    let mut cursor = Cursor::new(bytes);
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return parse_jpeg(&mut cursor);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return parse_png(&mut cursor);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return parse_webp(&mut cursor);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return parse_gif(&mut cursor);
    }
    if bytes.starts_with(b"BM") {
        return parse_bmp(&mut cursor);
    }
    if bytes.len() >= 4
        && ((bytes[0..4] == [b'I', b'I', 42, 0]) || (bytes[0..4] == [b'M', b'M', 0, 42]))
    {
        // DNG, CR2, NEF and several other camera RAW containers are TIFF
        // dialects. Give FlashRaw the first chance to claim a camera file;
        // an ordinary TIFF falls through to STILL's existing TIFF probe.
        if let Ok(raw) = flashraw::FlashRaw::open(bytes) {
            return raw_info(&raw);
        }
        return parse_tiff(&mut cursor);
    }
    if bytes.starts_with(b"qoif") {
        return parse_qoi(bytes);
    }
    if is_radiance_hdr(bytes) {
        return probe_radiance_hdr(Cursor::new(bytes));
    }
    if is_openexr(bytes) {
        return probe_openexr(Cursor::new(bytes));
    }
    if bytes.starts_with(b"8BPS") {
        return parse_psd(bytes);
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        if let Ok(info) = heifer::read_info(bytes) {
            return iso_info(info);
        }
    }
    if bytes.starts_with(&[0xFF, 0x0A])
        || (bytes.len() >= 12 && &bytes[0..12] == b"\0\0\0\x0CJXL \r\n\x87\n")
    {
        let image = jxl_oxide::JxlImage::builder()
            .read(Cursor::new(bytes))
            .map_err(|_| StillCoreProbeError::InvalidData)?;
        return StillCoreImageInfo::new(
            FORMAT_JXL,
            image.width(),
            image.height(),
            1,
            8,
            STILL_COLOR_MODEL_RGBA,
            1,
            true,
        );
    }
    if bytes
        .get(..bytes.len().min(4096))
        .is_some_and(|prefix| prefix.windows(4).any(|window| window == b"<svg"))
    {
        return probe_svg_bytes(bytes);
    }
    if is_jpeg2000(bytes) {
        return probe_jpeg2000(bytes);
    }
    if let Ok(raw) = flashraw::FlashRaw::open(bytes) {
        return raw_info(&raw);
    }
    Err(StillCoreProbeError::Unsupported)
}

fn parse_qoi(bytes: &[u8]) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    if bytes.len() < 14 {
        return Err(StillCoreProbeError::InvalidData);
    }
    let width = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let height = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let (model, alpha) = match bytes[12] {
        3 => (STILL_COLOR_MODEL_RGB, false),
        4 => (STILL_COLOR_MODEL_RGBA, true),
        _ => return Err(StillCoreProbeError::InvalidData),
    };
    StillCoreImageInfo::new(FORMAT_QOI, width, height, 1, 8, model, 1, alpha)
}

fn is_radiance_hdr(bytes: &[u8]) -> bool {
    bytes.starts_with(b"#?RADIANCE")
}

fn is_openexr(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01])
}

fn probe_radiance_hdr<R: BufRead>(reader: R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let decoder = image::codecs::hdr::HdrDecoder::new(reader)
        .map_err(|_| StillCoreProbeError::InvalidData)?;
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    // Radiance RGBE 解码器给出的显示帧固定为线性 RGB32F；RGBe 每通道
    // 是 8 位尾数加共享指数，不能把它误报成普通 8 位 SDR 像素。
    StillCoreImageInfo::new(
        FORMAT_RADIANCE_HDR,
        width,
        height,
        1,
        32,
        STILL_COLOR_MODEL_RGB,
        1,
        false,
    )
}

fn probe_openexr<R: BufRead + Seek>(reader: R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let decoder = image::codecs::openexr::OpenExrDecoder::new(reader)
        .map_err(|_| StillCoreProbeError::InvalidData)?;
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    let has_alpha = matches!(
        image::ImageDecoder::color_type(&decoder),
        image::ColorType::Rgba32F
    );
    StillCoreImageInfo::new(
        FORMAT_OPENEXR,
        width,
        height,
        1,
        32,
        if has_alpha {
            STILL_COLOR_MODEL_RGBA
        } else {
            STILL_COLOR_MODEL_RGB
        },
        1,
        has_alpha,
    )
}

fn raw_info(raw: &flashraw::FlashRaw<'_>) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let meta = raw.metadata();
    // flashraw's RGBA8 result has the EXIF orientation applied. Report the
    // display dimensions as already upright so STILL does not rotate twice.
    let (width, height) = if meta.orientation.swaps_dimensions() {
        (meta.height, meta.width)
    } else {
        (meta.width, meta.height)
    };
    StillCoreImageInfo::new(
        FORMAT_RAW,
        width,
        height,
        1,
        u32::from(meta.bits_per_sample.max(8)),
        STILL_COLOR_MODEL_RGB,
        1,
        false,
    )
}

fn probe_raw_path(path: &str) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let raw = flashraw::FlashRaw::open_path(path).map_err(|_| StillCoreProbeError::Unsupported)?;
    raw_info(&raw)
}

fn parse_psd(bytes: &[u8]) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    if bytes.len() < 26 || &bytes[0..4] != b"8BPS" {
        return Err(StillCoreProbeError::InvalidData);
    }
    let version = u16::from_be_bytes([bytes[4], bytes[5]]);
    let channels = u16::from_be_bytes([bytes[12], bytes[13]]);
    let height = u32::from_be_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
    let width = u32::from_be_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let depth = u32::from(u16::from_be_bytes([bytes[22], bytes[23]]));
    let mode = u16::from_be_bytes([bytes[24], bytes[25]]);
    if version != 1 || depth != 8 || mode != 3 {
        return Err(StillCoreProbeError::Unsupported);
    }
    // PSD 的 RGB 主合成图只有三通道 RGB 或四通道 RGBA。额外专色／
    // 蒙版通道不在这条静态看图路径的承诺内，也不能当成 alpha。
    if channels != 3 && channels != 4 {
        return Err(StillCoreProbeError::Unsupported);
    }
    let has_alpha = channels >= 4;
    StillCoreImageInfo::new(
        FORMAT_PSD,
        width,
        height,
        1,
        depth,
        if has_alpha {
            STILL_COLOR_MODEL_RGBA
        } else {
            STILL_COLOR_MODEL_RGB
        },
        1,
        has_alpha,
    )
}

fn iso_info(info: heifer::ImageInfo) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    if !info.has_primary_image {
        return Err(StillCoreProbeError::Unsupported);
    }
    let format = match info.kind {
        heifer::FileKind::Avif => FORMAT_AVIF,
        heifer::FileKind::Heic | heifer::FileKind::Heif => FORMAT_HEIF,
        _ => return Err(StillCoreProbeError::Unsupported),
    };
    StillCoreImageInfo::new(
        format,
        info.width,
        info.height,
        1,
        u32::from(info.bit_depth.max(8)),
        if info.has_alpha {
            STILL_COLOR_MODEL_RGBA
        } else {
            STILL_COLOR_MODEL_RGB
        },
        1,
        info.has_alpha,
    )
}

fn parse_iso_bmff_path(path: &std::path::Path) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let file = File::open(path).map_err(|_| StillCoreProbeError::OpenFailed)?;
    let info = heifer::read_info_reader(file).map_err(|_| StillCoreProbeError::InvalidData)?;
    iso_info(info)
}

fn probe_jxl_path(path: &str) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let image = jxl_oxide::JxlImage::builder()
        .open(path)
        .map_err(|_| StillCoreProbeError::InvalidData)?;
    StillCoreImageInfo::new(
        FORMAT_JXL,
        image.width(),
        image.height(),
        1,
        8,
        STILL_COLOR_MODEL_RGBA,
        1,
        true,
    )
}

fn probe_svg_bytes(bytes: &[u8]) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default())
        .map_err(|_| StillCoreProbeError::InvalidData)?;
    let width = tree.size().width().round().max(1.0) as u32;
    let height = tree.size().height().round().max(1.0) as u32;
    StillCoreImageInfo::new(
        FORMAT_SVG,
        width,
        height,
        1,
        8,
        STILL_COLOR_MODEL_RGBA,
        1,
        true,
    )
}

fn probe_svg_path(path: &str) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let bytes = std::fs::read(path).map_err(|_| StillCoreProbeError::ReadFailed)?;
    probe_svg_bytes(&bytes)
}

fn is_jpeg2000(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x00\x00\x00\x0CjP  \r\n\x87\n")
        || bytes.starts_with(&[0xFF, 0x4F, 0xFF, 0x51])
}

const MAX_JPEG2000_PROBE_BYTES: u64 = 512 * 1024 * 1024;

fn probe_jpeg2000_path(path: &str) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let metadata = std::fs::metadata(path).map_err(|_| StillCoreProbeError::OpenFailed)?;
    if metadata.len() == 0 || metadata.len() > MAX_JPEG2000_PROBE_BYTES {
        return Err(StillCoreProbeError::InvalidData);
    }
    let bytes = std::fs::read(path).map_err(|_| StillCoreProbeError::ReadFailed)?;
    probe_jpeg2000(&bytes)
}

fn probe_jpeg2000(bytes: &[u8]) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    use hayro_jpeg2000::ColorSpace;
    let image = hayro_jpeg2000::Image::new(bytes, &hayro_jpeg2000::DecodeSettings::default())
        .map_err(|_| StillCoreProbeError::InvalidData)?;
    let alpha = image.has_alpha();
    let color_model = match image.color_space() {
        ColorSpace::Gray if alpha => STILL_COLOR_MODEL_GRAY_ALPHA,
        ColorSpace::Gray => STILL_COLOR_MODEL_GRAY,
        _ if alpha => STILL_COLOR_MODEL_RGBA,
        _ => STILL_COLOR_MODEL_RGB,
    };
    StillCoreImageInfo::new(
        FORMAT_JPEG2000,
        image.width(),
        image.height(),
        1,
        u32::from(image.original_bit_depth().max(8)),
        color_model,
        1,
        alpha,
    )
}

fn read_prefix<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, StillCoreProbeError> {
    let mut count = 0;
    while count < buffer.len() {
        match reader.read(&mut buffer[count..]) {
            Ok(0) => break,
            Ok(read) => count += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(count)
}

fn read_u16_be<R: Read>(reader: &mut R) -> Result<u16, StillCoreProbeError> {
    let mut b = [0u8; 2];
    reader.read_exact(&mut b)?;
    Ok(u16::from_be_bytes(b))
}

fn read_u32_be<R: Read>(reader: &mut R) -> Result<u32, StillCoreProbeError> {
    let mut b = [0u8; 4];
    reader.read_exact(&mut b)?;
    Ok(u32::from_be_bytes(b))
}

fn read_u32_le<R: Read>(reader: &mut R) -> Result<u32, StillCoreProbeError> {
    let mut b = [0u8; 4];
    reader.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn parse_jpeg<R: Read + Seek>(reader: &mut R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    reader.seek(SeekFrom::Start(2))?;
    let mut orientation = 1u32;
    loop {
        let mut prefix = [0u8; 1];
        reader.read_exact(&mut prefix)?;
        if prefix[0] != 0xFF {
            continue;
        }
        let marker = loop {
            reader.read_exact(&mut prefix)?;
            if prefix[0] != 0xFF {
                break prefix[0];
            }
        };
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || marker == 0xD8 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let segment_length = usize::from(read_u16_be(reader)?);
        if segment_length < 2 {
            return Err(StillCoreProbeError::InvalidData);
        }
        let payload_length = segment_length - 2;
        let is_sof =
            (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC;
        if is_sof {
            if payload_length < 6 {
                return Err(StillCoreProbeError::InvalidData);
            }
            let mut frame = [0u8; 6];
            reader.read_exact(&mut frame)?;
            let precision = u32::from(frame[0]);
            let height = u32::from(u16::from_be_bytes([frame[1], frame[2]]));
            let width = u32::from(u16::from_be_bytes([frame[3], frame[4]]));
            let components = u32::from(frame[5]);
            let color_model = match components {
                1 => STILL_COLOR_MODEL_GRAY,
                3 => STILL_COLOR_MODEL_YUV_RGB,
                4 => STILL_COLOR_MODEL_CMYK,
                _ => return Err(StillCoreProbeError::Unsupported),
            };
            return StillCoreImageInfo::new(
                FORMAT_JPEG,
                width,
                height,
                1,
                precision,
                color_model,
                orientation,
                false,
            );
        }
        if marker == 0xE1 && payload_length <= 65_533 {
            let mut payload = vec![0u8; payload_length];
            reader.read_exact(&mut payload)?;
            if payload.len() > 14 && payload.starts_with(b"Exif\0\0") {
                if let Some(value) = parse_tiff_orientation(&payload[6..]) {
                    orientation = value;
                }
            }
        } else {
            reader.seek(SeekFrom::Current(payload_length as i64))?;
        }
    }
    Err(StillCoreProbeError::InvalidData)
}

fn parse_png<R: Read + Seek>(reader: &mut R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    reader.seek(SeekFrom::Start(8))?;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bits = 0u32;
    let mut color_model = 0u32;
    let mut frames = 1u32;
    let mut has_alpha = false;
    let mut orientation = 1u32;
    let mut saw_header = false;
    loop {
        let length = read_u32_be(reader)? as usize;
        let mut kind = [0u8; 4];
        reader.read_exact(&mut kind)?;
        match &kind {
            b"IHDR" => {
                if length != 13 {
                    return Err(StillCoreProbeError::InvalidData);
                }
                let mut data = [0u8; 13];
                reader.read_exact(&mut data)?;
                width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                bits = u32::from(data[8]);
                color_model = match data[9] {
                    0 => STILL_COLOR_MODEL_GRAY,
                    2 => STILL_COLOR_MODEL_RGB,
                    3 => STILL_COLOR_MODEL_INDEXED,
                    4 => {
                        has_alpha = true;
                        STILL_COLOR_MODEL_GRAY_ALPHA
                    }
                    6 => {
                        has_alpha = true;
                        STILL_COLOR_MODEL_RGBA
                    }
                    _ => return Err(StillCoreProbeError::Unsupported),
                };
                saw_header = true;
            }
            b"acTL" if length == 8 => {
                let declared = read_u32_be(reader)?;
                let _plays = read_u32_be(reader)?;
                if declared > 0 {
                    frames = declared;
                }
            }
            b"tRNS" => {
                has_alpha = true;
                reader.seek(SeekFrom::Current(length as i64))?;
            }
            b"eXIf" if length <= 16 * 1024 * 1024 => {
                let mut data = vec![0u8; length];
                reader.read_exact(&mut data)?;
                if let Some(value) = parse_tiff_orientation(&data) {
                    orientation = value;
                }
            }
            b"IDAT" | b"IEND" => break,
            _ => {
                reader.seek(SeekFrom::Current(length as i64))?;
            }
        }
        reader.seek(SeekFrom::Current(4))?; // CRC
    }
    if !saw_header {
        return Err(StillCoreProbeError::InvalidData);
    }
    StillCoreImageInfo::new(
        FORMAT_PNG,
        width,
        height,
        frames,
        bits,
        color_model,
        orientation,
        has_alpha,
    )
}

fn parse_webp<R: Read + Seek>(reader: &mut R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    reader.seek(SeekFrom::Start(12))?;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut has_alpha = false;
    let mut frame_count = 0u32;
    let mut saw_extended = false;
    let mut orientation = 1u32;
    loop {
        let mut fourcc = [0u8; 4];
        match reader.read_exact(&mut fourcc) {
            Ok(()) => {}
            Err(_) => break,
        }
        let size = read_u32_le(reader)? as usize;
        let padded = size + (size & 1);
        match &fourcc {
            b"VP8X" if size >= 10 => {
                let mut data = [0u8; 10];
                reader.read_exact(&mut data)?;
                saw_extended = true;
                has_alpha |= data[0] & 0x10 != 0;
                width =
                    1 + u32::from(data[4]) + (u32::from(data[5]) << 8) + (u32::from(data[6]) << 16);
                height =
                    1 + u32::from(data[7]) + (u32::from(data[8]) << 8) + (u32::from(data[9]) << 16);
                reader.seek(SeekFrom::Current((padded - 10) as i64))?;
            }
            b"VP8 " if size >= 10 => {
                let mut data = [0u8; 10];
                reader.read_exact(&mut data)?;
                if !saw_extended && data[3..6] == [0x9D, 0x01, 0x2A] {
                    width = u32::from(u16::from_le_bytes([data[6], data[7]]) & 0x3FFF);
                    height = u32::from(u16::from_le_bytes([data[8], data[9]]) & 0x3FFF);
                }
                reader.seek(SeekFrom::Current((padded - 10) as i64))?;
            }
            b"VP8L" if size >= 5 => {
                let mut data = [0u8; 5];
                reader.read_exact(&mut data)?;
                if !saw_extended && data[0] == 0x2F {
                    let bits = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
                    width = (bits & 0x3FFF) + 1;
                    height = ((bits >> 14) & 0x3FFF) + 1;
                    has_alpha |= ((bits >> 28) & 1) != 0;
                }
                reader.seek(SeekFrom::Current((padded - 5) as i64))?;
            }
            b"ANMF" => {
                frame_count = frame_count.saturating_add(1);
                reader.seek(SeekFrom::Current(padded as i64))?;
            }
            b"EXIF" if size <= 16 * 1024 * 1024 => {
                let mut data = vec![0u8; size];
                reader.read_exact(&mut data)?;
                if padded > size {
                    reader.seek(SeekFrom::Current((padded - size) as i64))?;
                }
                let tiff = if data.starts_with(b"Exif\0\0") {
                    &data[6..]
                } else {
                    data.as_slice()
                };
                if let Some(value) = parse_tiff_orientation(tiff) {
                    orientation = value;
                }
            }
            _ => {
                reader.seek(SeekFrom::Current(padded as i64))?;
            }
        }
    }
    StillCoreImageInfo::new(
        FORMAT_WEBP,
        width,
        height,
        frame_count.max(1),
        8,
        if has_alpha {
            STILL_COLOR_MODEL_RGBA
        } else {
            STILL_COLOR_MODEL_RGB
        },
        orientation,
        has_alpha,
    )
}

fn parse_gif<R: Read + Seek>(reader: &mut R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    reader.seek(SeekFrom::Start(6))?;
    let mut screen = [0u8; 7];
    reader.read_exact(&mut screen)?;
    let width = u32::from(u16::from_le_bytes([screen[0], screen[1]]));
    let height = u32::from(u16::from_le_bytes([screen[2], screen[3]]));
    let packed = screen[4];
    if packed & 0x80 != 0 {
        let colors = 3usize * (2usize << (packed & 0x07));
        reader.seek(SeekFrom::Current(colors as i64))?;
    }
    let mut frames = 0u32;
    loop {
        let mut introducer = [0u8; 1];
        reader.read_exact(&mut introducer)?;
        match introducer[0] {
            0x3B => break,
            0x21 => {
                let mut label = [0u8; 1];
                reader.read_exact(&mut label)?;
                if label[0] == 0xF9 {
                    let mut header = [0u8; 5];
                    reader.read_exact(&mut header)?;
                    let mut terminator = [0u8; 1];
                    reader.read_exact(&mut terminator)?;
                    if header[0] != 4 || terminator[0] != 0 {
                        return Err(StillCoreProbeError::InvalidData);
                    }
                } else {
                    skip_gif_blocks(reader)?;
                }
            }
            0x2C => {
                let mut descriptor = [0u8; 9];
                reader.read_exact(&mut descriptor)?;
                let image_packed = descriptor[8];
                if image_packed & 0x80 != 0 {
                    let colors = 3usize * (2usize << (image_packed & 0x07));
                    reader.seek(SeekFrom::Current(colors as i64))?;
                }
                reader.seek(SeekFrom::Current(1))?; // LZW minimum code size
                skip_gif_blocks(reader)?;
                frames = frames.saturating_add(1);
            }
            _ => return Err(StillCoreProbeError::InvalidData),
        }
    }
    StillCoreImageInfo::new(
        FORMAT_GIF,
        width,
        height,
        frames.max(1),
        8,
        STILL_COLOR_MODEL_INDEXED,
        1,
        true,
    )
}

fn skip_gif_blocks<R: Read + Seek>(reader: &mut R) -> Result<(), StillCoreProbeError> {
    loop {
        let mut size = [0u8; 1];
        reader.read_exact(&mut size)?;
        if size[0] == 0 {
            return Ok(());
        }
        reader.seek(SeekFrom::Current(i64::from(size[0])))?;
    }
}

fn parse_bmp<R: Read + Seek>(reader: &mut R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let mut data = [0u8; 30];
    reader.read_exact(&mut data)?;
    let dib_size = u32::from_le_bytes([data[14], data[15], data[16], data[17]]);
    if dib_size < 40 {
        return Err(StillCoreProbeError::Unsupported);
    }
    let width = i32::from_le_bytes([data[18], data[19], data[20], data[21]]).unsigned_abs();
    let height = i32::from_le_bytes([data[22], data[23], data[24], data[25]]).unsigned_abs();
    let bits = u32::from(u16::from_le_bytes([data[28], data[29]]));
    let (model, alpha) = if bits == 32 {
        (STILL_COLOR_MODEL_BGRA, true)
    } else if bits <= 8 {
        (STILL_COLOR_MODEL_INDEXED, false)
    } else {
        (STILL_COLOR_MODEL_RGB, false)
    };
    StillCoreImageInfo::new(FORMAT_BMP, width, height, 1, bits, model, 1, alpha)
}

fn parse_tiff<R: Read + Seek>(reader: &mut R) -> Result<StillCoreImageInfo, StillCoreProbeError> {
    let mut header = [0u8; 8];
    reader.seek(SeekFrom::Start(0))?;
    reader.read_exact(&mut header)?;
    let little = header[0..2] == *b"II";
    let first_ifd = if little {
        u32::from_le_bytes([header[4], header[5], header[6], header[7]])
    } else {
        u32::from_be_bytes([header[4], header[5], header[6], header[7]])
    };
    if first_ifd < 8 {
        return Err(StillCoreProbeError::InvalidData);
    }
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bits_values: Vec<u32> = Vec::new();
    let mut samples = 1u32;
    let mut orientation = 1u32;
    let mut extra_samples = 0u32;
    let mut current_ifd = first_ifd;
    let mut frames = 0u32;
    let mut visited = HashSet::new();
    while current_ifd != 0 && frames < 64 && visited.insert(current_ifd) {
        frames += 1;
        reader.seek(SeekFrom::Start(u64::from(current_ifd)))?;
        let count = if little {
            let mut b = [0u8; 2];
            reader.read_exact(&mut b)?;
            u16::from_le_bytes(b)
        } else {
            read_u16_be(reader)?
        };
        if count > 512 {
            return Err(StillCoreProbeError::InvalidData);
        }
        let mut entries = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let mut entry = [0u8; 12];
            reader.read_exact(&mut entry)?;
            entries.push(entry);
        }
        let mut next = [0u8; 4];
        reader.read_exact(&mut next)?;
        current_ifd = if little {
            u32::from_le_bytes(next)
        } else {
            u32::from_be_bytes(next)
        };
        if frames > 1 {
            continue;
        }
        for entry in entries {
            let tag = if little {
                u16::from_le_bytes([entry[0], entry[1]])
            } else {
                u16::from_be_bytes([entry[0], entry[1]])
            };
            let values = tiff_values(reader, little, &entry)?;
            match tag {
                256 => width = values.first().copied().unwrap_or(0),
                257 => height = values.first().copied().unwrap_or(0),
                258 => bits_values = values,
                274 => orientation = values.first().copied().unwrap_or(1),
                277 => samples = values.first().copied().unwrap_or(1),
                338 => extra_samples = values.first().copied().unwrap_or(0),
                _ => {}
            }
        }
    }
    let bits = if bits_values.is_empty() {
        0
    } else if bits_values.iter().all(|value| *value == bits_values[0]) {
        bits_values[0]
    } else {
        0
    };
    let (model, alpha) = match samples {
        0 | 1 => (STILL_COLOR_MODEL_GRAY, false),
        2 => (STILL_COLOR_MODEL_GRAY_ALPHA, true),
        3 => (STILL_COLOR_MODEL_RGB, false),
        _ => (STILL_COLOR_MODEL_RGBA, extra_samples > 0 || samples > 3),
    };
    StillCoreImageInfo::new(
        FORMAT_TIFF,
        width,
        height,
        frames.max(1),
        bits,
        model,
        orientation,
        alpha,
    )
}

fn tiff_values<R: Read + Seek>(
    reader: &mut R,
    little: bool,
    entry: &[u8; 12],
) -> Result<Vec<u32>, StillCoreProbeError> {
    let kind = if little {
        u16::from_le_bytes([entry[2], entry[3]])
    } else {
        u16::from_be_bytes([entry[2], entry[3]])
    };
    let count = if little {
        u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]])
    } else {
        u32::from_be_bytes([entry[4], entry[5], entry[6], entry[7]])
    };
    let unit = match kind {
        1 | 2 => 1usize,
        3 => 2,
        4 => 4,
        _ => return Ok(Vec::new()),
    };
    if count == 0 || count > 16 {
        return Ok(Vec::new());
    }
    let total = usize::try_from(count).unwrap_or(0) * unit;
    let data = if total <= 4 {
        entry[8..8 + total].to_vec()
    } else {
        let offset = if little {
            u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]])
        } else {
            u32::from_be_bytes([entry[8], entry[9], entry[10], entry[11]])
        };
        reader.seek(SeekFrom::Start(u64::from(offset)))?;
        let mut bytes = vec![0u8; total];
        reader.read_exact(&mut bytes)?;
        bytes
    };
    let mut values = Vec::with_capacity(count as usize);
    for chunk in data.chunks_exact(unit) {
        values.push(match (kind, unit) {
            (_, 1) => u32::from(chunk[0]),
            (_, 2) => u32::from(if little {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }),
            _ => {
                if little {
                    u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                } else {
                    u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])
                }
            }
        });
    }
    Ok(values)
}

fn parse_tiff_orientation(data: &[u8]) -> Option<u32> {
    let mut cursor = Cursor::new(data);
    let mut header = [0u8; 8];
    cursor.read_exact(&mut header).ok()?;
    let little = header[0..2] == *b"II";
    if !little && header[0..2] != *b"MM" {
        return None;
    }
    let magic = if little {
        u16::from_le_bytes([header[2], header[3]])
    } else {
        u16::from_be_bytes([header[2], header[3]])
    };
    if magic != 42 {
        return None;
    }
    let offset = if little {
        u32::from_le_bytes([header[4], header[5], header[6], header[7]])
    } else {
        u32::from_be_bytes([header[4], header[5], header[6], header[7]])
    };
    cursor.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    let count = if little {
        let mut b = [0u8; 2];
        cursor.read_exact(&mut b).ok()?;
        u16::from_le_bytes(b)
    } else {
        let mut b = [0u8; 2];
        cursor.read_exact(&mut b).ok()?;
        u16::from_be_bytes(b)
    };
    for _ in 0..count.min(512) {
        let mut entry = [0u8; 12];
        cursor.read_exact(&mut entry).ok()?;
        let tag = if little {
            u16::from_le_bytes([entry[0], entry[1]])
        } else {
            u16::from_be_bytes([entry[0], entry[1]])
        };
        if tag == 274 {
            let value = if little {
                u16::from_le_bytes([entry[8], entry[9]])
            } else {
                u16::from_be_bytes([entry[8], entry[9]])
            };
            return (1..=8).contains(&value).then_some(u32::from(value));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_1x2() -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&1u32.to_be_bytes());
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"IDAT");
        bytes.extend_from_slice(&[0; 4]);
        bytes
    }

    #[test]
    fn png_header_is_read_without_pixel_data() {
        let parsed = parse_png(&mut Cursor::new(png_1x2())).unwrap();
        assert_eq!(parsed.format, FORMAT_PNG);
        assert_eq!((parsed.width, parsed.height), (1, 2));
        assert_eq!(parsed.bits_per_channel, 8);
        assert_eq!(parsed.color_model, STILL_COLOR_MODEL_RGB);
        assert_eq!(parsed.frame_count, 1);
    }

    #[test]
    fn exif_orientation_is_read_in_both_tiff_endians() {
        let mut little = b"II*\0".to_vec();
        little.extend_from_slice(&8u32.to_le_bytes());
        little.extend_from_slice(&1u16.to_le_bytes());
        little.extend_from_slice(&274u16.to_le_bytes());
        little.extend_from_slice(&3u16.to_le_bytes());
        little.extend_from_slice(&1u32.to_le_bytes());
        little.extend_from_slice(&6u16.to_le_bytes());
        little.extend_from_slice(&[0; 2]);
        little.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(parse_tiff_orientation(&little), Some(6));

        let mut big = b"MM\0*".to_vec();
        big.extend_from_slice(&8u32.to_be_bytes());
        big.extend_from_slice(&1u16.to_be_bytes());
        big.extend_from_slice(&274u16.to_be_bytes());
        big.extend_from_slice(&3u16.to_be_bytes());
        big.extend_from_slice(&1u32.to_be_bytes());
        big.extend_from_slice(&8u16.to_be_bytes());
        big.extend_from_slice(&[0; 2]);
        big.extend_from_slice(&0u32.to_be_bytes());
        assert_eq!(parse_tiff_orientation(&big), Some(8));
    }

    #[test]
    fn bmp_negative_height_uses_absolute_dimensions() {
        let mut bytes = vec![0u8; 30];
        bytes[0..2].copy_from_slice(b"BM");
        bytes[14..18].copy_from_slice(&40u32.to_le_bytes());
        bytes[18..22].copy_from_slice(&320i32.to_le_bytes());
        bytes[22..26].copy_from_slice(&(-240i32).to_le_bytes());
        bytes[28..30].copy_from_slice(&24u16.to_le_bytes());
        let parsed = parse_bmp(&mut Cursor::new(bytes)).unwrap();
        assert_eq!((parsed.width, parsed.height), (320, 240));
        assert_eq!(parsed.color_model, STILL_COLOR_MODEL_RGB);
    }

    #[test]
    fn gif_global_color_table_uses_two_to_the_packed_size() {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(&[8, 0, 6, 0, 0xF7, 0, 0]);
        bytes.extend(std::iter::repeat_n(0u8, 3 * 256));
        bytes.extend_from_slice(&[0x21, 0xF9, 4, 1, 0, 0, 0, 0]);
        bytes.push(0x3B);
        let parsed = parse_gif(&mut Cursor::new(bytes)).unwrap();
        assert_eq!((parsed.width, parsed.height), (8, 6));
        assert_eq!(parsed.frame_count, 1);
        assert_eq!(parsed.color_model, STILL_COLOR_MODEL_INDEXED);
    }

    #[test]
    fn tiff_external_bits_array_does_not_break_later_ifd_entries() {
        let entries: [u16; 5] = [256, 257, 258, 274, 277];
        let mut tiff = b"II*\0".to_vec();
        tiff.extend_from_slice(&8u32.to_le_bytes());
        tiff.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        let mut push_entry = |tag: u16, kind: u16, count: u32, value: u32| {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&kind.to_le_bytes());
            tiff.extend_from_slice(&count.to_le_bytes());
            tiff.extend_from_slice(&value.to_le_bytes());
        };
        push_entry(256, 3, 1, 640);
        push_entry(257, 3, 1, 480);
        push_entry(258, 3, 3, 74);
        push_entry(274, 3, 1, 6);
        push_entry(277, 3, 1, 3);
        tiff.extend_from_slice(&0u32.to_le_bytes());
        for _ in 0..3 {
            tiff.extend_from_slice(&8u16.to_le_bytes());
        }
        let parsed = parse_tiff(&mut Cursor::new(tiff)).unwrap();
        assert_eq!((parsed.width, parsed.height), (640, 480));
        assert_eq!(parsed.bits_per_channel, 8);
        assert_eq!(parsed.orientation, 6);
        assert_eq!(parsed.color_model, STILL_COLOR_MODEL_RGB);
        assert_eq!(parsed.frame_count, 1);
    }
}
