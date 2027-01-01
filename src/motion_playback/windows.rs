use crate::i18n::{tfmt, tr};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSample, IMFSourceReader, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFAudioFormat_PCM, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video,
    MFSTARTUP_FULL, MFShutdown, MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::PCWSTR;

use super::{Shared, create_bgra_image};

const MAX_AUDIO_BYTES: usize = 32 * 1024 * 1024;

pub(super) const AVAILABLE: bool = true;

struct MediaFoundationGuard {
    co_initialized: bool,
}

impl MediaFoundationGuard {
    fn start() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let co_initialized = hr.is_ok();
        if let Err(error) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) } {
            if co_initialized {
                unsafe { CoUninitialize() };
            }
            return Err(tfmt(
                "Media Foundation 初始化失败：{error}",
                &[("error", &error)],
            ));
        }
        Ok(Self { co_initialized })
    }
}

impl Drop for MediaFoundationGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.co_initialized {
                CoUninitialize();
            }
        }
    }
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

unsafe fn create_reader(path: &Path) -> Result<IMFSourceReader, String> {
    let mut attributes: Option<IMFAttributes> = None;
    unsafe { MFCreateAttributes(&mut attributes, 2) }
        .map_err(|error| format!("MFCreateAttributes：{error}"))?;
    let attributes =
        attributes.ok_or_else(|| tr("MFCreateAttributes 未返回属性对象").to_owned())?;
    unsafe {
        attributes
            .SetUINT32(&windows_mf_video_processing_guid(), 1)
            .map_err(|error| tfmt("启用视频处理失败：{error}", &[("error", &error)]))?;
    }
    let path = wide_path(path);
    unsafe { MFCreateSourceReaderFromURL(PCWSTR(path.as_ptr()), &attributes) }
        .map_err(|error| tfmt("无法打开视频：{error}", &[("error", &error)]))
}

/// Keep the Media Foundation constant in one place without leaking the
/// platform-crate type into the common playback controller.
pub(super) fn windows_mf_video_processing_guid() -> windows::core::GUID {
    windows::Win32::Media::MediaFoundation::MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING
}

fn first_video_stream() -> u32 {
    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32
}

fn first_audio_stream() -> u32 {
    MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32
}

fn all_streams() -> u32 {
    MF_SOURCE_READER_ALL_STREAMS.0 as u32
}

unsafe fn configure_video(reader: &IMFSourceReader) -> Result<(u32, u32, i32, u32), String> {
    let stream = first_video_stream();
    unsafe {
        reader
            .SetStreamSelection(all_streams(), false)
            .map_err(|error| tfmt("选择视频流失败：{error}", &[("error", &error)]))?;
        reader
            .SetStreamSelection(stream, true)
            .map_err(|error| tfmt("启用视频流失败：{error}", &[("error", &error)]))?;
    }
    let native = unsafe { reader.GetNativeMediaType(stream, 0).ok() };
    let native_rotation = native
        .as_ref()
        .and_then(|media_type| unsafe { media_type.GetUINT32(&MF_MT_VIDEO_ROTATION).ok() })
        .unwrap_or(0);
    let output_type =
        unsafe { MFCreateMediaType() }.map_err(|error| format!("MFCreateMediaType：{error}"))?;
    unsafe {
        output_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|error| tfmt("设置视频主类型失败：{error}", &[("error", &error)]))?;
        output_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|error| tfmt("设置 RGB32 输出失败：{error}", &[("error", &error)]))?;
        // 原生视频帧直接交显示层；不为了降低播放内存偷偷降分辨率。
        // 每帧纹理在替换时显式从图集回收，保留清晰度同时控制常驻量。
        reader
            .SetCurrentMediaType(stream, None, &output_type)
            .map_err(|error| tfmt("系统无法把视频转换为 RGB32：{error}", &[("error", &error)]))?;
    }
    let current = unsafe { reader.GetCurrentMediaType(stream) }
        .map_err(|error| tfmt("读取视频输出格式失败：{error}", &[("error", &error)]))?;
    let packed = unsafe { current.GetUINT64(&MF_MT_FRAME_SIZE) }
        .map_err(|error| tfmt("读取视频帧尺寸失败：{error}", &[("error", &error)]))?;
    let (width, height) = unpack_frame_size(packed);
    let stride = unsafe { current.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
        .map(|value| value as i32)
        .unwrap_or_else(|_| -(width as i32).saturating_mul(4));
    let rotation = unsafe {
        current
            .GetUINT32(&MF_MT_VIDEO_ROTATION)
            .unwrap_or(native_rotation)
            % 360
    };
    if width == 0 || height == 0 {
        return Err(tr("视频输出尺寸为 0").to_owned());
    }
    Ok((width, height, stride, rotation))
}

fn unpack_frame_size(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, (packed & 0xffff_ffff) as u32)
}

unsafe fn configure_audio(reader: &IMFSourceReader) -> Result<bool, String> {
    let stream = first_audio_stream();
    unsafe {
        reader
            .SetStreamSelection(all_streams(), false)
            .map_err(|error| tfmt("选择音频流失败：{error}", &[("error", &error)]))?;
        if reader.SetStreamSelection(stream, true).is_err() {
            return Ok(false);
        }
    }
    let output_type = unsafe { MFCreateMediaType() }
        .map_err(|error| format!("MFCreateMediaType(audio)：{error}"))?;
    unsafe {
        output_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|error| tfmt("设置音频主类型失败：{error}", &[("error", &error)]))?;
        output_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
            .map_err(|error| tfmt("设置 PCM 输出失败：{error}", &[("error", &error)]))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)
            .map_err(|error| tfmt("设置音频声道失败：{error}", &[("error", &error)]))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)
            .map_err(|error| tfmt("设置音频采样率失败：{error}", &[("error", &error)]))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(|error| tfmt("设置音频位深失败：{error}", &[("error", &error)]))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)
            .map_err(|error| tfmt("设置音频块对齐失败：{error}", &[("error", &error)]))?;
        output_type
            .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192_000)
            .map_err(|error| tfmt("设置音频码率失败：{error}", &[("error", &error)]))?;
        reader
            .SetCurrentMediaType(stream, None, &output_type)
            .map_err(|error| tfmt("系统无法转换音频为 PCM：{error}", &[("error", &error)]))?;
    }
    Ok(true)
}

unsafe fn read_audio_pcm(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let reader = unsafe { create_reader(path) }?;
    if !unsafe { configure_audio(&reader) }? {
        return Ok(None);
    }
    let stream = first_audio_stream();
    let mut pcm = Vec::new();
    loop {
        let mut flags = 0u32;
        let mut timestamp = 0i64;
        let mut sample: Option<IMFSample> = None;
        unsafe {
            reader
                .ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags as *mut u32),
                    Some(&mut timestamp as *mut i64),
                    Some(&mut sample as *mut Option<IMFSample>),
                )
                .map_err(|error| tfmt("读取音频帧失败：{error}", &[("error", &error)]))?;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else {
            continue;
        };
        let buffer = unsafe { sample.ConvertToContiguousBuffer() }
            .map_err(|error| tfmt("读取音频缓冲失败：{error}", &[("error", &error)]))?;
        let length = unsafe { buffer.GetCurrentLength() }
            .map_err(|error| tfmt("读取音频长度失败：{error}", &[("error", &error)]))?
            as usize;
        if pcm.len().saturating_add(length) > MAX_AUDIO_BYTES {
            return Ok(None);
        }
        let mut pointer = null_mut::<u8>();
        unsafe {
            buffer
                .Lock(&mut pointer, None, None)
                .map_err(|error| tfmt("锁定音频缓冲失败：{error}", &[("error", &error)]))?;
        }
        if !pointer.is_null() && length > 0 {
            let bytes = unsafe { std::slice::from_raw_parts(pointer, length) };
            pcm.extend_from_slice(bytes);
        }
        let _ = unsafe { buffer.Unlock() };
    }
    if pcm.is_empty() {
        return Ok(None);
    }
    Ok(Some(pcm_wav(pcm)))
}

fn pcm_wav(mut pcm: Vec<u8>) -> Vec<u8> {
    const HEADER_LEN: usize = 44;
    let data_len = pcm.len().min(u32::MAX as usize - HEADER_LEN) as u32;
    pcm.truncate(data_len as usize);
    let mut wav = Vec::with_capacity(HEADER_LEN + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&2u16.to_le_bytes()); // stereo
    wav.extend_from_slice(&48_000u32.to_le_bytes());
    wav.extend_from_slice(&192_000u32.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

fn start_audio(wav: &[u8]) -> bool {
    let flags = SND_ASYNC | SND_MEMORY | SND_NODEFAULT;
    unsafe { PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, flags) }.as_bool()
}

pub(super) fn interrupt_audio() {
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
    }
}

fn rotate_bgra(source: Vec<u8>, width: u32, height: u32, rotation: u32) -> (Vec<u8>, u32, u32) {
    match rotation % 360 {
        90 => rotate_clockwise_90(source, width as usize, height as usize),
        180 => rotate_180(source, width as usize, height as usize),
        270 => rotate_counterclockwise_90(source, width as usize, height as usize),
        _ => (source, width, height),
    }
}

fn rotate_clockwise_90(source: Vec<u8>, width: usize, height: usize) -> (Vec<u8>, u32, u32) {
    let mut output = vec![0u8; source.len()];
    let new_width = height;
    for y in 0..height {
        for x in 0..width {
            let source_offset = (y * width + x) * 4;
            let target_x = height - 1 - y;
            let target_y = x;
            let target_offset = (target_y * new_width + target_x) * 4;
            output[target_offset..target_offset + 4]
                .copy_from_slice(&source[source_offset..source_offset + 4]);
        }
    }
    (output, height as u32, width as u32)
}

fn rotate_counterclockwise_90(source: Vec<u8>, width: usize, height: usize) -> (Vec<u8>, u32, u32) {
    let mut output = vec![0u8; source.len()];
    let new_width = height;
    for y in 0..height {
        for x in 0..width {
            let source_offset = (y * width + x) * 4;
            let target_x = y;
            let target_y = width - 1 - x;
            let target_offset = (target_y * new_width + target_x) * 4;
            output[target_offset..target_offset + 4]
                .copy_from_slice(&source[source_offset..source_offset + 4]);
        }
    }
    (output, height as u32, width as u32)
}

fn rotate_180(source: Vec<u8>, width: usize, height: usize) -> (Vec<u8>, u32, u32) {
    let mut output = Vec::with_capacity(source.len());
    for pixel in source.as_chunks::<4>().0.iter().rev() {
        output.extend_from_slice(pixel);
    }
    (output, width as u32, height as u32)
}

unsafe fn sample_to_bgra(
    sample: &IMFSample,
    width: u32,
    height: u32,
    stride: i32,
    rotation: u32,
) -> Result<(Arc<gpui::RenderImage>, u32, u32), String> {
    let buffer = unsafe { sample.ConvertToContiguousBuffer() }
        .map_err(|error| tfmt("视频帧转连续缓冲失败：{error}", &[("error", &error)]))?;
    let length = unsafe { buffer.GetCurrentLength() }
        .map_err(|error| tfmt("读取视频帧长度失败：{error}", &[("error", &error)]))?
        as usize;
    let mut pointer = null_mut::<u8>();
    unsafe {
        buffer
            .Lock(&mut pointer, None, None)
            .map_err(|error| tfmt("锁定视频帧失败：{error}", &[("error", &error)]))?;
    }
    let copied = (|| {
        if pointer.is_null() {
            return Err(tr("视频帧缓冲为空").to_owned());
        }
        let row_bytes = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| tr("视频行字节溢出").to_owned())?;
        let bottom_up = stride < 0;
        let absolute_stride = stride.unsigned_abs() as usize;
        let row_stride = if absolute_stride >= row_bytes {
            absolute_stride
        } else {
            row_bytes
        };
        let required = row_stride
            .checked_mul(height.saturating_sub(1) as usize)
            .and_then(|value| value.checked_add(row_bytes))
            .ok_or_else(|| tr("视频帧跨度溢出").to_owned())?;
        if length < required {
            return Err(tfmt(
                "视频帧缓冲过短：{length} < {required}（{}×{} stride={}）",
                &[
                    ("length", &length),
                    ("required", &required),
                    ("", &width),
                    ("", &height),
                    ("", &row_stride),
                ],
            ));
        }
        let bytes = unsafe { std::slice::from_raw_parts(pointer, length) };
        let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height as usize {
            let source_y = if bottom_up {
                height as usize - 1 - y
            } else {
                y
            };
            let start = source_y * row_stride;
            bgra.extend_from_slice(&bytes[start..start + row_bytes]);
        }
        let (bgra, display_width, display_height) = rotate_bgra(bgra, width, height, rotation);
        let image = create_bgra_image(display_width, display_height, bgra)?;
        Ok((image, display_width, display_height))
    })();
    let _ = unsafe { buffer.Unlock() };
    copied
}

struct VideoReader {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    stride: i32,
    rotation: u32,
}

struct DecodedVideoFrame {
    pts_100ns: i64,
    duration_100ns: i64,
    image: Arc<gpui::RenderImage>,
    display_width: u32,
    display_height: u32,
}

impl VideoReader {
    unsafe fn open(path: &Path) -> Result<Self, String> {
        let reader = unsafe { create_reader(path) }?;
        let (width, height, stride, rotation) = unsafe { configure_video(&reader) }?;
        Ok(Self {
            reader,
            width,
            height,
            stride,
            rotation,
        })
    }

    unsafe fn next_frame(&self) -> Result<Option<DecodedVideoFrame>, String> {
        let stream = first_video_stream();
        loop {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample: Option<IMFSample> = None;
            unsafe {
                self.reader
                    .ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags as *mut u32),
                        Some(&mut timestamp as *mut i64),
                        Some(&mut sample as *mut Option<IMFSample>),
                    )
                    .map_err(|error| tfmt("读取视频帧失败：{error}", &[("error", &error)]))?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                continue;
            };
            let pts = unsafe { sample.GetSampleTime() }.unwrap_or(timestamp);
            let duration = unsafe { sample.GetSampleDuration() }.unwrap_or(333_333);
            let (image, display_width, display_height) = unsafe {
                sample_to_bgra(&sample, self.width, self.height, self.stride, self.rotation)?
            };
            return Ok(Some(DecodedVideoFrame {
                pts_100ns: pts,
                duration_100ns: duration,
                image,
                display_width,
                display_height,
            }));
        }
    }
}

fn duration_from_100ns(value: i64) -> Duration {
    let nanos = (value.max(0) as u128).saturating_mul(100);
    Duration::from_nanos(nanos.min(u64::MAX as u128) as u64)
}

fn wait_until(deadline: Instant, shared: &Shared) {
    while !shared.is_stopped() {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(4)));
    }
}

pub(super) fn run(media: &Path, shared: Arc<Shared>) -> Result<(), String> {
    let _mf = MediaFoundationGuard::start()?;
    let audio_wav = unsafe { read_audio_pcm(media) }.unwrap_or(None);
    if shared.is_stopped() {
        return Ok(());
    }
    let video = unsafe { VideoReader::open(media) }?;
    let source_rotation = video.rotation;
    let source_stride = video.stride;
    let mut first_pts: Option<i64> = None;
    let mut playback_start: Option<Instant> = None;
    let mut last_end_relative = 0i64;
    let mut audio_started = false;
    loop {
        if shared.is_stopped() {
            break;
        }
        let Some(frame) = unsafe { video.next_frame() }? else {
            break;
        };
        if shared.is_stopped() {
            break;
        }
        let pts = frame.pts_100ns;
        let sample_duration = frame.duration_100ns;
        let image = frame.image;
        let display_width = frame.display_width;
        let display_height = frame.display_height;
        let first = *first_pts.get_or_insert(pts);
        let relative_pts = pts.saturating_sub(first).max(0);
        if let Some(start) = playback_start {
            wait_until(start + duration_from_100ns(relative_pts), &shared);
            if shared.is_stopped() {
                break;
            }
        } else {
            let start = Instant::now();
            playback_start = Some(start);
            if let Some(wav) = audio_wav.as_deref() {
                audio_started = start_audio(wav);
            }
            shared.set_video_info(
                display_width,
                display_height,
                source_stride,
                source_rotation,
                audio_started,
            );
        }
        shared.publish(pts, image);
        let duration = if sample_duration > 0 {
            sample_duration
        } else {
            333_333
        };
        last_end_relative = relative_pts.saturating_add(duration);
    }
    if let Some(start) = playback_start {
        if !shared.is_stopped() {
            wait_until(start + duration_from_100ns(last_end_relative), &shared);
        }
        if audio_started {
            interrupt_audio();
        }
        Ok(())
    } else if shared.is_stopped() {
        Ok(())
    } else {
        Err(tr("视频没有可解码的画面帧").to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_foundation_frame_size_is_big_endian_pair() {
        let packed = ((1440u64) << 32) | 1920;
        assert_eq!(unpack_frame_size(packed), (1440, 1920));
    }

    #[test]
    fn rotation_maps_bgra_pixels_and_swaps_dimensions() {
        let source = vec![1, 2, 3, 255, 4, 5, 6, 255];
        let (clockwise, width, height) = rotate_bgra(source.clone(), 2, 1, 90);
        assert_eq!((width, height), (1, 2));
        assert_eq!(
            clockwise,
            vec![1, 2, 3, 255, 4, 5, 6, 255],
            "left pixel becomes top pixel"
        );
        let (counterclockwise, width, height) = rotate_bgra(source.clone(), 2, 1, 270);
        assert_eq!((width, height), (1, 2));
        assert_eq!(counterclockwise, vec![4, 5, 6, 255, 1, 2, 3, 255]);
        let (half, width, height) = rotate_bgra(source.clone(), 2, 1, 180);
        assert_eq!((width, height), (2, 1));
        assert_eq!(half, vec![4, 5, 6, 255, 1, 2, 3, 255]);
    }

    #[test]
    fn opaque_playback_frame_keeps_bgra_order() {
        let image = create_bgra_image(1, 1, vec![10, 20, 30, 0]).unwrap();
        assert_eq!(image.as_bytes(0), Some([10, 20, 30, 255].as_slice()));
    }
}
