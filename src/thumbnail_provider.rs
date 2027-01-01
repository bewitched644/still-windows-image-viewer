//! STILL's in-process Windows thumbnail handler for Photoshop documents.
//!
//! The streaming Photoshop reader is adapted from RustyFiles 1.3.3,
//! crates/rf-win/src/psd_thumb.rs:
//! Copyright (c) 2026 Özer Güzel (gelenmedya), MIT License.
//! This version reads from an IStream adapter, emits a centered ARGB HBITMAP,
//! and exposes the COM in-proc server used by Explorer and the desktop.
//!
//! Windows does not ship a PSD thumbnail provider. Photoshop files normally
//! contain a full-size merged composite at the end, and may also contain a
//! small JPEG thumbnail resource. The reader below samples only needed rows of
//! the merged image; it never parses layers. Unsupported modes fall back to the
//! embedded JPEG. A PSD saved without a usable composite or preview returns an
//! error so Explorer can keep its generic file icon.

#![cfg(windows)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};

use image::{RgbaImage, imageops::FilterType};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, E_UNEXPECTED, S_FALSE,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{
    IClassFactory, IClassFactory_Impl, IStream, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END,
    STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithStream, IInitializeWithStream_Impl,
};
use windows::Win32::UI::Shell::{
    IThumbnailProvider, IThumbnailProvider_Impl, WTS_ALPHATYPE, WTSAT_ARGB, WTSAT_UNKNOWN,
};
use windows::core::{BOOL, GUID, HRESULT, Interface, Ref, Result as WinResult, implement};

/// Stable per-user COM class for STILL's Photoshop thumbnail provider.
pub const THUMBNAIL_CLSID: GUID = GUID::from_u128(0xFACFC3C7_6508_4CBD_B6B9_B8CD21D355D7);
/// The shell's IThumbnailProvider handler slot.
pub const THUMBNAIL_HANDLER_IID: &str = "{E357FCCD-A995-4576-B01F-234630154E96}";
/// Photoshop-family extensions served by this handler. Opening support is
/// independent; this only controls who supplies Explorer's thumbnail.
pub const THUMBNAIL_EXTENSIONS: [&str; 3] = [".psd", ".psb", ".pdd"];

const RESOURCES_MAX: u64 = 64 << 20;
const PIXELS_MAX: u64 = 300_000 * 300_000;
const SIDE_MAX: u32 = 300_000;
const CHANNELS_MAX: u16 = 56;
const MAX_REQUESTED_SIDE: u32 = 1024;

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn read_u32(r: &mut impl Read) -> Option<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).ok()?;
    Some(u32::from_be_bytes(b))
}

fn read_u64(r: &mut impl Read) -> Option<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).ok()?;
    Some(u64::from_be_bytes(b))
}

struct Header {
    psb: bool,
    channels: u16,
    height: u32,
    width: u32,
    depth: u16,
    mode: u16,
}

fn read<R: Read + Seek>(mut r: R, size: u32) -> Option<RgbaImage> {
    let mut h = [0u8; 26];
    r.read_exact(&mut h).ok()?;
    if &h[0..4] != b"8BPS" {
        return None;
    }
    let version = be16(&h[4..6]);
    if version != 1 && version != 2 {
        return None;
    }
    let hd = Header {
        psb: version == 2,
        channels: be16(&h[12..14]),
        height: be32(&h[14..18]),
        width: be32(&h[18..22]),
        depth: be16(&h[22..24]),
        mode: be16(&h[24..26]),
    };
    if hd.width == 0
        || hd.height == 0
        || hd.width > SIDE_MAX
        || hd.height > SIDE_MAX
        || hd.channels > CHANNELS_MAX
        || hd.width as u64 * hd.height as u64 > PIXELS_MAX
    {
        return None;
    }

    // Colour mode data, then Image Resources (embedded thumbnail and
    // hasRealMergedData), then Layer and Mask Information.
    let len = read_u32(&mut r)? as i64;
    r.seek(SeekFrom::Current(len)).ok()?;
    let len = read_u32(&mut r)? as u64;
    let res = if len <= RESOURCES_MAX {
        let mut v = vec![0u8; len as usize];
        r.read_exact(&mut v).ok()?;
        Some(v)
    } else {
        r.seek(SeekFrom::Current(i64::try_from(len).ok()?)).ok()?;
        None
    };
    let res = res.as_deref().map(resources).unwrap_or_default();
    let len = if hd.psb {
        read_u64(&mut r)?
    } else {
        read_u32(&mut r)? as u64
    };
    r.seek(SeekFrom::Current(i64::try_from(len).ok()?)).ok()?;
    if res.merged != Some(false) {
        let start = r.stream_position().ok()?;
        if let Some(img) = merged(&mut r, start, &hd, size) {
            return Some(img);
        }
    }
    res.thumbnail
}

#[derive(Default)]
struct Resources {
    /// Resource 1057's hasRealMergedData; None when absent.
    merged: Option<bool>,
    thumbnail: Option<RgbaImage>,
}

fn resources(mut b: &[u8]) -> Resources {
    let mut out = Resources::default();
    while b.len() >= 12 && &b[0..4] == b"8BIM" {
        let id = be16(&b[4..6]);
        let name_len = b[6] as usize;
        let mut at = 6 + ((name_len + 2) & !1);
        if b.len() < at + 4 {
            break;
        }
        let size = be32(&b[at..at + 4]) as usize;
        at += 4;
        let Some(data) = b.get(at..at + size) else {
            break;
        };
        match id {
            1057 if data.len() >= 5 => out.merged = Some(data[4] != 0),
            1036 | 1033 => {
                if let Some(img) = thumbnail_resource(data, id == 1033) {
                    out.thumbnail = Some(img);
                }
            }
            _ => {}
        }
        let next = at + ((size + 1) & !1);
        b = b.get(next..).unwrap_or(&[]);
    }
    out
}

/// Resource 1036 (1033: the same in Photoshop 4, its JPEG in BGR order).
fn thumbnail_resource(d: &[u8], bgr: bool) -> Option<RgbaImage> {
    if d.len() < 28 || be32(&d[0..4]) != 1 {
        return None;
    }
    let mut img = image::load_from_memory_with_format(&d[28..], image::ImageFormat::Jpeg)
        .ok()?
        .to_rgba8();
    if bgr {
        for px in img.pixels_mut() {
            px.0.swap(0, 2);
        }
    }
    Some(img)
}

/// The merged image, sampled down to about twice size. Unsupported modes
/// return None so the embedded JPEG can be used instead.
fn merged<R: Read + Seek>(r: &mut R, start: u64, hd: &Header, size: u32) -> Option<RgbaImage> {
    let bytes = match hd.depth {
        8 => 1usize,
        16 => 2,
        _ => return None,
    };
    let planes: usize = match (hd.mode, hd.channels) {
        (1, c) if c >= 1 => 1, // grayscale
        (3, c) if c >= 3 => 3, // RGB
        (4, c) if c >= 4 => 4, // CMYK
        _ => return None,
    };
    let (w, h) = (hd.width as usize, hd.height as usize);
    let step = (w.max(h) / (size as usize * 2)).max(1);
    let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
    let row_bytes = w * bytes;

    r.seek(SeekFrom::Start(start)).ok()?;
    let mut c = [0u8; 2];
    r.read_exact(&mut c).ok()?;
    let compression = be16(&c);
    let data_at = start + 2;
    let channels = hd.channels as usize;
    let end = r.seek(SeekFrom::End(0)).ok()?;
    let left = end.saturating_sub(data_at);
    let rows: Box<dyn Fn(usize, usize) -> (u64, usize)> = match compression {
        0 => Box::new(move |p, y| (data_at + ((p * h + y) * row_bytes) as u64, row_bytes)),
        1 => {
            let entry = if hd.psb { 4 } else { 2 };
            let count = channels.checked_mul(h)?;
            let table_len = count.checked_mul(entry)?;
            if table_len as u64 > left {
                return None;
            }
            r.seek(SeekFrom::Start(data_at)).ok()?;
            let mut table = vec![0u8; table_len];
            r.read_exact(&mut table).ok()?;
            let lens: Vec<u32> = table
                .chunks_exact(entry)
                .map(|e| if entry == 4 { be32(e) } else { be16(e) as u32 })
                .collect();
            let mut offsets = Vec::with_capacity(planes * h);
            let mut at = data_at + table.len() as u64;
            for &len in lens.iter().take(planes * h) {
                offsets.push(at);
                at += len as u64;
            }
            Box::new(move |p, y| (offsets[p * h + y], lens[p * h + y] as usize))
        }
        _ => return None,
    };

    let mut out = vec![0u8; ow * oh * planes];
    let mut packed = Vec::new();
    let mut row = vec![0u8; row_bytes];
    for p in 0..planes {
        for oy in 0..oh {
            let y = oy * step;
            let (at, len) = rows(p, y);
            r.seek(SeekFrom::Start(at)).ok()?;
            if compression == 0 {
                r.read_exact(&mut row).ok()?;
            } else {
                if len as u64 > left {
                    return None;
                }
                packed.resize(len, 0);
                r.read_exact(&mut packed).ok()?;
                unpack_bits(&packed, &mut row)?;
            }
            for ox in 0..ow {
                out[(oy * ow + ox) * planes + p] = row[ox * step * bytes];
            }
        }
    }

    let mut img = RgbaImage::new(ow as u32, oh as u32);
    for (px, s) in img.pixels_mut().zip(out.chunks_exact(planes)) {
        px.0 = match planes {
            1 => [s[0], s[0], s[0], 255],
            3 => [s[0], s[1], s[2], 255],
            // CMYK is stored inverted. This cheap preview conversion is enough
            // for a desktop thumbnail; the main viewer keeps ICC handling.
            _ => {
                let k = s[3] as u32;
                [
                    (s[0] as u32 * k / 255) as u8,
                    (s[1] as u32 * k / 255) as u8,
                    (s[2] as u32 * k / 255) as u8,
                    255,
                ]
            }
        };
    }
    Some(img)
}

/// PackBits: n >= 0 means n+1 literals; n < 0 repeats one byte; -128 is a no-op.
fn unpack_bits(src: &[u8], dst: &mut [u8]) -> Option<()> {
    let (mut i, mut o) = (0usize, 0usize);
    while o < dst.len() && i < src.len() {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let n = n as usize + 1;
            let s = src.get(i..i + n)?;
            let room = (dst.len() - o).min(n);
            dst[o..o + room].copy_from_slice(&s[..room]);
            i += n;
            o += room;
        } else if n != -128 {
            let n = (1 - n as isize) as usize;
            let v = *src.get(i)?;
            i += 1;
            let room = (dst.len() - o).min(n);
            dst[o..o + room].fill(v);
            o += room;
        }
    }
    (o == dst.len()).then_some(())
}

/// Decode within a bounded side, never enlarging. The final bitmap gets a
/// square transparent canvas so Explorer keeps the document's real aspect.
fn thumbnail_image<R: Read + Seek>(reader: R, requested: u32) -> Option<RgbaImage> {
    let side = requested.clamp(1, MAX_REQUESTED_SIDE);
    let source = read(reader, side.max(16))?;
    let (w, h) = source.dimensions();
    let longest = w.max(h);
    if longest == 0 {
        return None;
    }
    if longest <= side {
        return Some(source);
    }
    let scale = side as f64 / longest as f64;
    let nw = ((w as f64 * scale).round() as u32).clamp(1, side);
    let nh = ((h as f64 * scale).round() as u32).clamp(1, side);
    Some(image::imageops::resize(
        &source,
        nw,
        nh,
        FilterType::Triangle,
    ))
}

/// 32-bit top-down DIB bytes: BGRA, opaque decoded pixels, transparent black
/// around the centered aspect-correct picture. This is also the exact memory
/// layout CreateDIBSection hands back for a 32-bit BI_RGB HBITMAP.
fn bitmap_bytes(image: &RgbaImage, side: u32) -> Vec<u8> {
    let side = side.clamp(1, MAX_REQUESTED_SIDE);
    let mut bytes = vec![0u8; side as usize * side as usize * 4];
    let (w, h) = image.dimensions();
    let x0 = side.saturating_sub(w) / 2;
    let y0 = side.saturating_sub(h) / 2;
    for y in 0..h.min(side) {
        for x in 0..w.min(side) {
            let src = ((y * w + x) * 4) as usize;
            let dst = (((y0 + y) * side + (x0 + x)) * 4) as usize;
            let px = image.as_raw();
            // RGBA -> DIB BGRA. Decoder outputs are opaque, including after
            // resampling; untouched canvas pixels remain fully transparent.
            bytes[dst] = px[src + 2];
            bytes[dst + 1] = px[src + 1];
            bytes[dst + 2] = px[src];
            bytes[dst + 3] = 255;
        }
    }
    bytes
}

/// Adapter so the borrowed streaming reader can seek directly in Explorer's
/// IStream without first copying a potentially huge PSD into memory.
struct ComStream(IStream);

impl Read for ComStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min(u32::MAX as usize) as u32;
        let mut got = 0u32;
        let hr = unsafe {
            self.0
                .Read(buf.as_mut_ptr().cast::<c_void>(), want, Some(&mut got))
        };
        if hr.0 < 0 {
            return Err(io::Error::other(format!("IStream::Read failed: {hr:?}")));
        }
        Ok(got as usize)
    }
}

impl Seek for ComStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let (offset, origin): (i64, STREAM_SEEK) = match pos {
            SeekFrom::Start(value) => (
                i64::try_from(value)
                    .map_err(|_| io::Error::new(ErrorKind::InvalidInput, "offset overflow"))?,
                STREAM_SEEK_SET,
            ),
            SeekFrom::Current(value) => (value, STREAM_SEEK_CUR),
            SeekFrom::End(value) => (value, STREAM_SEEK_END),
        };
        let mut new_pos = 0u64;
        unsafe { self.0.Seek(offset, origin, Some(&mut new_pos)) }
            .map_err(|error| io::Error::other(format!("IStream::Seek: {error}")))?;
        Ok(new_pos)
    }
}

fn bitmap_from_stream(stream: IStream, requested: u32) -> WinResult<HBITMAP> {
    let side = requested.clamp(1, MAX_REQUESTED_SIDE);
    let image = thumbnail_image(ComStream(stream), side)
        .ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    let pixels = bitmap_bytes(&image, side);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side as i32,
            // Negative height means top-down rows, matching bitmap_bytes.
            biHeight: -(side as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: pixels.len() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }?;
    if bits.is_null() {
        let _ = unsafe { windows::Win32::Graphics::Gdi::DeleteObject(bitmap.into()) };
        return Err(windows::core::Error::from(E_FAIL));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
    }
    Ok(bitmap)
}

#[implement(IInitializeWithStream, IThumbnailProvider)]
struct PsdThumbnailProvider {
    stream: RefCell<Option<IStream>>,
}

impl IInitializeWithStream_Impl for PsdThumbnailProvider_Impl {
    fn Initialize(&self, pstream: Ref<'_, IStream>, _grfmode: u32) -> WinResult<()> {
        match catch_unwind(AssertUnwindSafe(|| {
            let stream = pstream
                .cloned()
                .ok_or_else(|| windows::core::Error::from(E_POINTER))?;
            *self.stream.borrow_mut() = Some(stream);
            Ok(())
        })) {
            Ok(result) => result,
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }
}

impl IThumbnailProvider_Impl for PsdThumbnailProvider_Impl {
    fn GetThumbnail(
        &self,
        cx: u32,
        phbmp: *mut HBITMAP,
        pdwalpha: *mut WTS_ALPHATYPE,
    ) -> WinResult<()> {
        if phbmp.is_null() || pdwalpha.is_null() || cx == 0 {
            return Err(windows::core::Error::from(E_POINTER));
        }
        unsafe {
            *phbmp = HBITMAP::default();
            *pdwalpha = WTSAT_UNKNOWN;
        }
        match catch_unwind(AssertUnwindSafe(|| {
            let stream = self
                .stream
                .borrow()
                .clone()
                .ok_or_else(|| windows::core::Error::from(E_UNEXPECTED))?;
            let bitmap = bitmap_from_stream(stream, cx)?;
            unsafe {
                *phbmp = bitmap;
                *pdwalpha = WTSAT_ARGB;
            }
            Ok(())
        })) {
            Ok(result) => result,
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, windows::core::IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> WinResult<()> {
        if iid.is_null() || object.is_null() {
            return Err(windows::core::Error::from(E_POINTER));
        }
        unsafe { *object = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(windows::core::Error::from(CLASS_E_NOAGGREGATION));
        }
        let unknown: windows::core::IUnknown = PsdThumbnailProvider {
            stream: RefCell::new(None),
        }
        .into();
        unsafe { unknown.query(iid, object) }.ok()
    }

    fn LockServer(&self, _lock: BOOL) -> WinResult<()> {
        Ok(())
    }
}

/// COM in-proc server entry used by Explorer's thumbnail pipeline.
///
/// # Safety
/// COM supplies three valid pointers. The provider contains no unsafe state
/// beyond the COM calls guarded above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = std::ptr::null_mut() };
    if unsafe { *clsid } != THUMBNAIL_CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    unsafe { factory.query(iid, out) }
}

/// Kept loaded while Explorer has ever activated it, as is customary for tiny
/// thumbnail handlers; process exit reclaims it. This also avoids coarse
/// object bookkeeping races across shell worker threads.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn tiny_psd(merged_flag: Option<bool>) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"8BPS");
        v.extend_from_slice(&1u16.to_be_bytes());
        v.extend_from_slice(&[0; 6]);
        v.extend_from_slice(&3u16.to_be_bytes());
        v.extend_from_slice(&2u32.to_be_bytes());
        v.extend_from_slice(&3u32.to_be_bytes());
        v.extend_from_slice(&8u16.to_be_bytes());
        v.extend_from_slice(&3u16.to_be_bytes());
        v.extend_from_slice(&0u32.to_be_bytes());
        let mut res = Vec::new();
        if let Some(m) = merged_flag {
            res.extend_from_slice(b"8BIM");
            res.extend_from_slice(&1057u16.to_be_bytes());
            res.extend_from_slice(&[0, 0]);
            res.extend_from_slice(&6u32.to_be_bytes());
            res.extend_from_slice(&[0, 0, 0, 1, m as u8, 0]);
        }
        v.extend_from_slice(&(res.len() as u32).to_be_bytes());
        v.extend_from_slice(&res);
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(&1u16.to_be_bytes());
        let planes: [[[u8; 3]; 2]; 3] = [
            [[255, 0, 0], [10, 20, 30]],
            [[0, 255, 0], [40, 50, 60]],
            [[0, 0, 255], [70, 80, 90]],
        ];
        for _ in 0..6 {
            v.extend_from_slice(&4u16.to_be_bytes());
        }
        for p in planes {
            for row in p {
                v.push(2);
                v.extend_from_slice(&row);
            }
        }
        v
    }

    fn decode(bytes: &[u8]) -> Option<RgbaImage> {
        thumbnail_image(Cursor::new(bytes), 256)
    }

    #[test]
    fn packbits_matches_apple_reference() {
        let src = [
            0xFE, 0xAA, 0x02, 0x80, 0x00, 0x2A, 0xFD, 0xAA, 0x03, 0x80, 0x00, 0x2A, 0x22, 0xF7,
            0xAA,
        ];
        let want = [
            0xAA, 0xAA, 0xAA, 0x80, 0x00, 0x2A, 0xAA, 0xAA, 0xAA, 0xAA, 0x80, 0x00, 0x2A, 0x22,
            0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA,
        ];
        let mut dst = [0u8; 24];
        assert!(unpack_bits(&src, &mut dst).is_some());
        assert_eq!(dst, want);
    }

    #[test]
    fn merged_rle_rgb_uses_real_composite_pixels() {
        let img = decode(&tiny_psd(Some(true))).unwrap();
        assert_eq!(img.dimensions(), (3, 2));
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [0, 255, 0, 255]);
        assert_eq!(img.get_pixel(2, 1).0, [30, 60, 90, 255]);
    }

    #[test]
    fn no_real_merged_data_and_no_embedded_thumbnail_fails_cleanly() {
        assert!(decode(&tiny_psd(Some(false))).is_none());
        // No version resource means we may try the composite.
        assert!(decode(&tiny_psd(None)).is_some());
    }

    #[test]
    fn hostile_header_cannot_request_unbounded_buffers() {
        for (channels, height, width) in [
            (65_535u16, 1_000_000u32, 1u32),
            (56, 300_000, 300_000),
            (3, 1, 4_000_000_000),
        ] {
            let mut v = Vec::new();
            v.extend_from_slice(b"8BPS");
            v.extend_from_slice(&2u16.to_be_bytes());
            v.extend_from_slice(&[0; 6]);
            v.extend_from_slice(&channels.to_be_bytes());
            v.extend_from_slice(&height.to_be_bytes());
            v.extend_from_slice(&width.to_be_bytes());
            v.extend_from_slice(&8u16.to_be_bytes());
            v.extend_from_slice(&3u16.to_be_bytes());
            v.extend_from_slice(&[0; 4]);
            v.extend_from_slice(&[0; 4]);
            v.extend_from_slice(&[0; 8]);
            v.extend_from_slice(&1u16.to_be_bytes());
            v.extend_from_slice(&[0; 16]);
            assert!(decode(&v).is_none());
        }
    }

    #[test]
    fn square_bitmap_centers_portrait_and_pads_with_transparent_black() {
        let img = RgbaImage::from_raw(1, 2, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        let out = bitmap_bytes(&img, 4);
        assert_eq!(out.len(), 4 * 4 * 4);
        // First row is transparent padding.
        assert_eq!(&out[0..16], &[0u8; 16]);
        // 1x2 portrait occupies columns 1..2, rows 1..3, as BGRA.
        assert_eq!(&out[(4 + 1) * 4..(4 + 1) * 4 + 4], &[0, 0, 255, 255]);
        assert_eq!(&out[(8 + 1) * 4..(8 + 1) * 4 + 4], &[0, 255, 0, 255]);
        assert_eq!(&out[12..16], &[0u8; 4]);
    }

    #[test]
    fn embedded_photoshop_jpeg_resource_is_used_as_fallback() {
        let source = RgbaImage::from_pixel(32, 16, image::Rgba([24, 132, 204, 255]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode_image(&source)
            .unwrap();
        let mut resource = vec![0u8; 28];
        resource[0..4].copy_from_slice(&1u32.to_be_bytes());
        resource.extend_from_slice(&jpeg);
        let decoded = thumbnail_resource(&resource, false).unwrap();
        assert_eq!(decoded.dimensions(), (32, 16));
        let pixel = decoded.get_pixel(16, 8).0;
        assert!(pixel[2] > pixel[0] && pixel[1] > pixel[0]);
        assert_eq!(pixel[3], 255);
    }

    #[test]
    fn malformed_embedded_resource_is_ignored() {
        assert!(thumbnail_resource(&[0u8; 27], false).is_none());
        let mut wrong_type = vec![0u8; 40];
        wrong_type[0..4].copy_from_slice(&2u32.to_be_bytes());
        assert!(thumbnail_resource(&wrong_type, false).is_none());
    }
}
