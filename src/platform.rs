//! Thin Win32 adapters for commands GPUI 0.3.0 does not expose directly.
//!
//! There is deliberately no region/window-shape code here. Visual silhouettes
//! belong to `still_presentation`; this module only identifies the native
//! window and performs restore, native drag and non-client-frame cleanup.

use gpui::Window;
#[cfg(target_os = "windows")]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[cfg(target_os = "windows")]
fn windows_hwnd(window: &Window) -> Option<*mut std::ffi::c_void> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(win32.hwnd.get() as *mut std::ffi::c_void)
}

/// Stable key used to associate the final GPU surface with its silhouette.
#[cfg(target_os = "windows")]
pub(super) fn window_hwnd_key(window: &Window) -> Option<isize> {
    windows_hwnd(window).map(|hwnd| hwnd as isize)
}

/// Applies the embedded multi-resolution icon after GPUI has created the
/// native window. The executable icon covers Explorer, while WM_SETICON is
/// what Windows reads for the running taskbar, Alt-Tab and titlebar buttons.
#[cfg(target_os = "windows")]
pub(super) fn apply_windows_app_icon(window: &Window) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
        fn LoadImageW(
            instance: *mut std::ffi::c_void,
            name: *const u16,
            kind: u32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> *mut std::ffi::c_void;
        fn SendMessageW(
            hwnd: *mut std::ffi::c_void,
            message: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> *mut std::ffi::c_void;
    }
    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const SM_CXICON: i32 = 11;
    const SM_CYICON: i32 = 12;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;

    let Some(hwnd) = windows_hwnd(window) else {
        return false;
    };
    // Win32 MAKEINTRESOURCEW(1): the integer is the resource id, not a
    // dereferenceable string. `dangling::<u16>()` would encode address 2
    // because of alignment and silently miss the embedded ID (seen under LTO).
    let resource = std::ptr::without_provenance::<u16>(1);
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        if module.is_null() {
            return false;
        }
        let big = LoadImageW(
            module,
            resource,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_SHARED,
        );
        let small = LoadImageW(
            module,
            resource,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        if big.is_null() || small.is_null() {
            return false;
        }
        SendMessageW(hwnd, WM_SETICON, ICON_BIG, big as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL, small as isize);
    }
    true
}

#[cfg(target_os = "windows")]
pub(super) fn restore_windows_window(window: &Window) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindowAsync(hwnd: *mut std::ffi::c_void, command: i32) -> i32;
    }
    const SW_RESTORE: i32 = 9;
    let Some(hwnd) = windows_hwnd(window) else {
        return false;
    };
    unsafe { ShowWindowAsync(hwnd, SW_RESTORE) != 0 }
}

#[cfg(target_os = "windows")]
pub(super) fn begin_windows_window_drag(window: &Window) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ReleaseCapture() -> i32;
        fn PostMessageW(
            hwnd: *mut std::ffi::c_void,
            message: u32,
            wparam: usize,
            lparam: isize,
        ) -> i32;
    }
    const WM_NCLBUTTONDOWN: u32 = 0x00A1;
    const HTCAPTION: usize = 2;
    let Some(hwnd) = windows_hwnd(window) else {
        return false;
    };
    unsafe {
        ReleaseCapture();
        // Posting is essential: SendMessage enters the modal move loop
        // re-entrantly while GPUI still owns its app RefCell, so the ambient
        // ticker can panic with "RefCell already borrowed". Posting lets
        // this callback finish before Windows handles HTCAPTION.
        PostMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0) != 0
    }
}

/// True while the window is minimized, so animated background work can pause
/// instead of repainting a surface the user cannot see.
#[cfg(target_os = "windows")]
pub(super) fn is_window_minimized(window_hwnd: isize) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsIconic(hwnd: *mut std::ffi::c_void) -> i32;
    }
    unsafe { IsIconic(window_hwnd as *mut std::ffi::c_void) != 0 }
}

/// Applies the operating system's real acrylic backdrop instead of drawing
/// blurred grain into the scene. Windows 11 22H2+ uses the public DWM system
/// backdrop (`DWMSBT_TRANSIENTWINDOW`, the same path as Tauri's
/// `window-vibrancy::apply_acrylic`). Windows 10 1809+ falls back to the
/// documented-by-practice accent acrylic policy with a dark tint.
#[cfg(target_os = "windows")]
#[cfg(any())] // Retained as the evaluated system-acrylic reference; disabled after visual rejection.
pub(super) fn apply_system_acrylic(window_hwnd: isize) -> Result<&'static str, String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_HOSTBACKDROPBRUSH,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };

    let hwnd = HWND(window_hwnd as *mut std::ffi::c_void);
    let build = windows_build_number();
    if build >= 22_523 {
        let dark = 1u32;
        let host_backdrop = 1u32;
        let rounded = DWMWCP_ROUND.0;
        let backdrop = DWMSBT_TRANSIENTWINDOW.0;
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
            .map_err(|error| format!("DWM dark backdrop: {error}"))?;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &rounded as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|error| format!("DWM acrylic corner preference: {error}"))?;
            // Win32 hosts (including WS_EX_NOREDIRECTIONBITMAP DirectComposition
            // windows) need the host backdrop brush enabled on newer Windows 11
            // builds before the system acrylic material is eligible to render.
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &host_backdrop as *const u32 as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
            .map_err(|error| format!("DWM host backdrop brush: {error}"))?;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
            .map_err(|error| format!("DWM acrylic backdrop: {error}"))?;
        }
        return Ok("dwm_transientwindow");
    }
    if build >= 17_763 {
        set_accent_acrylic(window_hwnd, true);
        return Ok("swca_acrylic");
    }
    Err(tfmt(
        "Windows build {} 不支持系统亚克力（需要 17763+）",
        &[("", &(build))],
    ))
}

#[cfg(target_os = "windows")]
#[cfg(any())]
pub(super) fn clear_system_acrylic(window_hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DwmSetWindowAttribute,
    };
    let build = windows_build_number();
    if build >= 22_523 {
        let backdrop = DWMSBT_NONE.0;
        let _ = unsafe {
            DwmSetWindowAttribute(
                HWND(window_hwnd as *mut std::ffi::c_void),
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            )
        };
    } else if build >= 17_763 {
        set_accent_acrylic(window_hwnd, false);
    }
}

#[cfg(target_os = "windows")]
#[cfg(any())]
#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    service_pack: [u16; 128],
}

#[cfg(target_os = "windows")]
#[cfg(any())]
fn windows_build_number() -> u32 {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut OsVersionInfoW) -> i32;
    }
    let mut version = OsVersionInfoW {
        size: std::mem::size_of::<OsVersionInfoW>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform_id: 0,
        service_pack: [0; 128],
    };
    let status = unsafe { RtlGetVersion(&mut version) };
    if status >= 0 { version.build } else { 0 }
}

#[cfg(target_os = "windows")]
#[cfg(any())]
#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[cfg(target_os = "windows")]
#[cfg(any())]
#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    data: *mut std::ffi::c_void,
    size: usize,
}

#[cfg(target_os = "windows")]
#[cfg(any())]
fn set_accent_acrylic(window_hwnd: isize, enabled: bool) {
    type SetWindowCompositionAttribute = unsafe extern "system" fn(
        hwnd: *mut std::ffi::c_void,
        data: *mut WindowCompositionAttribData,
    ) -> i32;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(name: *const u8) -> *mut std::ffi::c_void;
        fn GetProcAddress(module: *mut std::ffi::c_void, name: *const u8) -> *const ();
    }
    // Dark neutral tint in AABBGGRR memory order. Alpha must be non-zero:
    // legacy acrylic rejects a fully transparent gradient colour.
    let mut policy = AccentPolicy {
        accent_state: if enabled { 4 } else { 0 },
        accent_flags: 0,
        gradient_color: if enabled { 0xbe14_1712 } else { 0 },
        animation_id: 0,
    };
    let mut data = WindowCompositionAttribData {
        attrib: 0x13,
        data: &mut policy as *mut AccentPolicy as *mut std::ffi::c_void,
        size: std::mem::size_of::<AccentPolicy>(),
    };
    unsafe {
        // SetWindowCompositionAttribute is not exported by user32's import
        // library. Resolve it at runtime exactly like window-vibrancy does so
        // unsupported Windows builds degrade cleanly instead of failing to
        // start. The Win11 DWM path above does not need this fallback.
        let module = LoadLibraryA(c"user32.dll".as_ptr().cast());
        if !module.is_null() {
            let address = GetProcAddress(module, c"SetWindowCompositionAttribute".as_ptr().cast());
            if !address.is_null() {
                let set_attribute: SetWindowCompositionAttribute = std::mem::transmute(address);
                let _ = set_attribute(window_hwnd as *mut std::ffi::c_void, &mut data);
            }
        }
    }
}

/// Primary-monitor scale used before the first window exists, so the built-in
/// fit frame is decoded at physical resolution on high-DPI systems.
#[cfg(target_os = "windows")]
pub(super) fn system_dpi_scale() -> f32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDpiForSystem() -> u32;
    }
    let dpi = unsafe { GetDpiForSystem() };
    if dpi == 0 {
        1.0
    } else {
        (dpi as f32 / 96.0).clamp(1.0, 2.0)
    }
}

/// GPUI keeps WS_CAPTION/WS_BORDER bits even when it hides the titlebar.
/// DWM consequently paints a rectangular non-client frame around a custom
/// surface. Keep WS_THICKFRAME (native edge resizing), clear only the
/// caption/border pair and disable non-client rendering after HWND creation.
#[cfg(target_os = "windows")]
pub(super) fn remove_windows_caption_frame(window: &Window) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowLongPtrW(hwnd: *mut std::ffi::c_void, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: *mut std::ffi::c_void, index: i32, value: isize) -> isize;
        fn SetWindowPos(
            hwnd: *mut std::ffi::c_void,
            after: *mut std::ffi::c_void,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut std::ffi::c_void,
            attribute: u32,
            value: *const std::ffi::c_void,
            value_size: u32,
        ) -> i32;
    }
    const GWL_STYLE: i32 = -16;
    const WS_CAPTION: isize = 0x00C0_0000;
    const FRAME_FLAGS: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020;
    let Some(hwnd) = windows_hwnd(window) else {
        return false;
    };
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let new = old & !WS_CAPTION;
        SetWindowLongPtrW(hwnd, GWL_STYLE, new);
        // DWMWA_NCRENDERING_POLICY = DWMNCRP_DISABLED.
        let policy: i32 = 1;
        let dwm_ok = DwmSetWindowAttribute(
            hwnd,
            2,
            std::ptr::addr_of!(policy).cast(),
            std::mem::size_of::<i32>() as u32,
        ) == 0;
        let frame_ok = SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, FRAME_FLAGS) != 0;
        dwm_ok && frame_ok
    }
}
