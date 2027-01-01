//! Windows clipboard payloads used by the photo context menu.

#[cfg(target_os = "windows")]
mod imp {
    use std::path::Path;

    use crate::i18n::{tfmt, tr};

    use windows::Win32::{
        Foundation::HANDLE,
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
    };

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;

    fn publish(format: u32, bytes: &[u8]) -> Result<(), String> {
        unsafe {
            OpenClipboard(None).map_err(|e| tfmt("无法打开剪贴板：{e}", &[("e", &e)]))?;
            let result = (|| {
                EmptyClipboard().map_err(|e| tfmt("无法清空剪贴板：{e}", &[("e", &e)]))?;
                let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
                    .map_err(|e| tfmt("无法分配剪贴板内存：{e}", &[("e", &e)]))?;
                let target = GlobalLock(memory) as *mut u8;
                if target.is_null() {
                    return Err(tr("无法锁定剪贴板内存").to_owned());
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
                let _ = GlobalUnlock(memory);
                SetClipboardData(format, Some(HANDLE(memory.0)))
                    .map_err(|e| tfmt("无法写入剪贴板：{e}", &[("e", &e)]))?;
                Ok(())
            })();
            let _ = CloseClipboard();
            result
        }
    }

    pub fn copy_text(text: &str) -> Result<(), String> {
        let mut bytes = Vec::with_capacity((text.len() + 1) * 2);
        for unit in text.encode_utf16().chain(std::iter::once(0)) {
            bytes.extend_from_slice(&unit.to_ne_bytes());
        }
        publish(CF_UNICODETEXT, &bytes)
    }

    pub fn copy_file(path: &Path) -> Result<(), String> {
        let text = path.to_string_lossy();
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        // DROPFILES { pFiles=20, pt={0,0}, fNC=0, fWide=1 } + NUL-terminated
        // wide path + extra NUL terminating the file list.
        let mut bytes = vec![0u8; 20];
        bytes[0..4].copy_from_slice(&20u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&1i32.to_le_bytes());
        for unit in units.into_iter().chain(std::iter::once(0)) {
            bytes.extend_from_slice(&unit.to_ne_bytes());
        }
        publish(CF_HDROP, &bytes)
    }

    /// Copies the current display-oriented BGRA frame as a standard opaque
    /// 32-bit DIB. HDR originals remain untouched on disk; "copy file" is the
    /// lossless path for the original container.
    pub fn copy_bgra_image(width: u32, height: u32, bgra: &[u8]) -> Result<(), String> {
        let expected = width as usize * height as usize * 4;
        if width == 0 || height == 0 || bgra.len() != expected {
            return Err(tr("当前画面尚未准备完成").to_owned());
        }
        let mut bytes = Vec::with_capacity(40 + expected);
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&(width as i32).to_le_bytes());
        bytes.extend_from_slice(&(height as i32).to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&(expected as u32).to_le_bytes());
        bytes.resize(40, 0);
        let stride = width as usize * 4;
        for y in (0..height as usize).rev() {
            let row = &bgra[y * stride..(y + 1) * stride];
            for pixel in row.as_chunks::<4>().0 {
                bytes.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        publish(CF_DIB, &bytes)
    }
}

#[cfg(target_os = "windows")]
pub(super) use imp::{copy_bgra_image, copy_file, copy_text};

#[cfg(not(target_os = "windows"))]
pub(super) fn copy_text(_: &str) -> Result<(), String> {
    Err(tr("当前平台剪贴板后端尚未接入").to_owned())
}

#[cfg(not(target_os = "windows"))]
pub(super) fn copy_file(_: &std::path::Path) -> Result<(), String> {
    Err(tr("当前平台剪贴板后端尚未接入").to_owned())
}

#[cfg(not(target_os = "windows"))]
pub(super) fn copy_bgra_image(_: u32, _: u32, _: &[u8]) -> Result<(), String> {
    Err(tr("当前平台剪贴板后端尚未接入").to_owned())
}
