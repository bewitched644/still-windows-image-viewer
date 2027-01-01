//! Shared blocking HTTP client construction for the wallpaper network layer.
//!
//! Reqwest on Windows does not consistently consume WinINet's per-user proxy
//! setting by itself, so the client builder honours the environment first and
//! then the current user's Internet Settings proxy. Workers call this from
//! background tasks only; no request runs on the UI thread.

use std::time::Duration;

use crate::i18n::tfmt;

pub(super) fn build_blocking_client(
    timeout_secs: u64,
    user_agent: &str,
) -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent(user_agent)
        .timeout(Duration::from_secs(timeout_secs));
    if let Some(proxy_url) = configured_proxy_url()
        && let Ok(proxy) = reqwest::Proxy::all(&proxy_url)
    {
        super::trace("online_wallpaper_proxy_configured source=system_or_environment");
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|error| tfmt("无法创建网络客户端：{error}", &[("error", &error)]))
}

#[cfg(windows)]
fn windows_registry_string(name: &str) -> Option<String> {
    let path: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(path.as_ptr()),
            PCWSTR::from_raw(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || !(2..=64 * 1024).contains(&size) {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(path.as_ptr()),
            PCWSTR::from_raw(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(bytes.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let units =
        unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<u16>(), bytes.len() / 2) };
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    String::from_utf16(&units[..end]).ok()
}

#[cfg(windows)]
fn windows_proxy_enabled() -> bool {
    let path: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let name: Vec<u16> = "ProxyEnable"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut enabled = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR::from_raw(path.as_ptr()),
            PCWSTR::from_raw(name.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut enabled as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status == ERROR_SUCCESS && enabled != 0
}

fn configured_proxy_url() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
        if let Ok(value) = std::env::var(key) {
            let value = value.trim();
            if !value.is_empty() {
                return Some(if value.contains("://") {
                    value.to_owned()
                } else {
                    format!("http://{value}")
                });
            }
        }
    }
    #[cfg(windows)]
    {
        if windows_proxy_enabled()
            && let Some(raw) = windows_registry_string("ProxyServer")
        {
            let selected = raw
                .split(';')
                .find_map(|entry| {
                    entry
                        .trim()
                        .strip_prefix("https=")
                        .or_else(|| entry.trim().strip_prefix("http="))
                })
                .unwrap_or(raw.as_str())
                .trim();
            if !selected.is_empty() {
                return Some(if selected.contains("://") {
                    selected.to_owned()
                } else {
                    format!("http://{selected}")
                });
            }
        }
    }
    None
}

#[cfg(windows)]
use windows::Win32::Foundation::ERROR_SUCCESS;
#[cfg(windows)]
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
#[cfg(windows)]
use windows::core::PCWSTR;
