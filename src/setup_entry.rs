#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
//! STILL 安装器（v6 极简三状态窗口）。
//!
//! 由 `Cargo.toml` 的 `installer` feature 单独构建：
//! `cargo build --release --offline --locked --features installer --bin still-setup`
//! 载荷 `target/release/still.exe` 与 `still_thumbnail.dll` 在编译期嵌入。

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, FocusHandle, FontWeight, MouseButton,
    PathPromptOptions, Render, SharedString, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, div, point, prelude::*, px, rgb, rgba, size,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const INK: u32 = 0x0d1418;
const TEAL: u32 = 0x17323c;
const MIST: u32 = 0xa6c2cc;
const IVORY: u32 = 0xf1f4ed;
const PAPER: u32 = 0xfafaf5;
const HAIRLINE: u32 = 0x0d141829; // rgba(13,20,24,0.16)

const WINDOW_W: f32 = 560.0;
const WINDOW_H: f32 = 340.0;
#[cfg(target_os = "windows")]
const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
#[cfg(target_os = "windows")]
const DWMWA_CLOAK: u32 = 13;

const PAYLOAD_EXE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/target/release/still.exe"
));
const PAYLOAD_DLL: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/target/release/still_thumbnail.dll"
));
const PAYLOAD_UNINSTALLER: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/target/release/still-uninstaller.exe"
));

const EXE_NAME: &str = "still.exe";
const DLL_NAME: &str = "still_thumbnail.dll";
struct PayloadAsset {
    relative: &'static str,
    bytes: &'static [u8],
}

const PAYLOAD_ASSETS: &[PayloadAsset] = &[
    PayloadAsset {
        relative: "THIRD_PARTY_NOTICES.txt",
        bytes: include_bytes!("../THIRD_PARTY_NOTICES.txt"),
    },
    PayloadAsset {
        relative: "assets/album/gallery-wall-2k.png",
        bytes: include_bytes!("../assets/album/gallery-wall-2k.png"),
    },
    PayloadAsset {
        relative: "assets/photos/abstract.jpg",
        bytes: include_bytes!("../assets/photos/abstract.jpg"),
    },
    PayloadAsset {
        relative: "assets/photos/architecture2.jpg",
        bytes: include_bytes!("../assets/photos/architecture2.jpg"),
    },
    PayloadAsset {
        relative: "assets/photos/forest.jpg",
        bytes: include_bytes!("../assets/photos/forest.jpg"),
    },
    PayloadAsset {
        relative: "assets/photos/mountain-lake.jpg",
        bytes: include_bytes!("../assets/photos/mountain-lake.jpg"),
    },
    PayloadAsset {
        relative: "assets/photos/ocean.jpg",
        bytes: include_bytes!("../assets/photos/ocean.jpg"),
    },
    PayloadAsset {
        relative: "assets/photos/starry-peak.jpg",
        bytes: include_bytes!("../assets/photos/starry-peak.jpg"),
    },
    PayloadAsset {
        relative: "assets/tools/SFTA.ps1",
        bytes: include_bytes!("../assets/tools/SFTA.ps1"),
    },
    PayloadAsset {
        relative: "assets/tools/glassloom.LICENSE.txt",
        bytes: include_bytes!("../assets/tools/glassloom.LICENSE.txt"),
    },
    PayloadAsset {
        relative: "assets/tools/gallery-studio.LICENSE.txt",
        bytes: include_bytes!("../assets/tools/gallery-studio.LICENSE.txt"),
    },
    PayloadAsset {
        relative: "assets/tools/paper-shaders.LICENSE.txt",
        bytes: include_bytes!("../assets/tools/paper-shaders.LICENSE.txt"),
    },
    PayloadAsset {
        relative: "assets/tools/paper-shaders.NOTICE.txt",
        bytes: include_bytes!("../assets/tools/paper-shaders.NOTICE.txt"),
    },
    PayloadAsset {
        relative: "assets/tools/still_thumbnail.LICENSE.txt",
        bytes: include_bytes!("../assets/tools/still_thumbnail.LICENSE.txt"),
    },
];
const GUARD_FILE: &str = "default-viewer-v1.txt";
static FIRST_RENDER: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    Zh,
    En,
}

impl Lang {
    fn detect() -> Self {
        if let Ok(value) = std::env::var("STILL_SETUP_LANG")
            && let Some(lang) = Self::from_key(&value)
        {
            return lang;
        }
        let args: Vec<String> = std::env::args().collect();
        for (index, arg) in args.iter().enumerate().skip(1) {
            if arg == "--lang" {
                if let Some(value) = args.get(index + 1)
                    && let Some(lang) = Self::from_key(value)
                {
                    return lang;
                }
            } else if let Some(value) = arg.strip_prefix("--lang=")
                && let Some(lang) = Self::from_key(value)
            {
                return lang;
            }
        }
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            // PRIMARYLANGID: 0x04 = LANG_CHINESE. All other system UI
            // languages use the English installer copy.
            let primary = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
            if primary == 0x04 { Self::Zh } else { Self::En }
        }
        #[cfg(not(windows))]
        {
            Self::En
        }
    }

    fn from_key(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh_cn" | "chinese" => Some(Self::Zh),
            "en" | "en-us" | "en_us" | "english" => Some(Self::En),
            _ => None,
        }
    }

    fn tr(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }

    fn pick(self, zh: String, en: String) -> String {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }
}

#[cfg(target_os = "windows")]
fn installer_hwnd(window: &Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return None;
    };
    Some(HWND(raw.hwnd.get() as *mut _))
}

#[cfg(target_os = "windows")]
fn set_installer_dwm_attribute(
    hwnd: windows::Win32::Foundation::HWND,
    attribute: u32,
    enabled: bool,
) -> i32 {
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: *mut std::ffi::c_void,
            attribute: u32,
            value: *const std::ffi::c_void,
            size: u32,
        ) -> i32;
    }
    let value: i32 = i32::from(enabled);
    unsafe {
        DwmSetWindowAttribute(
            hwnd.0,
            attribute,
            (&value as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    }
}

#[cfg(target_os = "windows")]
fn cloak_installer_for_first_frame(window: &Window) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
    };
    let Some(hwnd) = installer_hwnd(window) else {
        return;
    };
    // DWMWA_TRANSITIONS_FORCEDISABLED and DWMWA_CLOAK. DWM must not animate
    // the first showing or expose a partially composed window while GPUI
    // renders its first visible frame.
    let transitions = set_installer_dwm_attribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, true);
    let cloak = set_installer_dwm_attribute(hwnd, DWMWA_CLOAK, true);
    trace(&format!(
        "setup_cloak transitions={transitions} cloak={cloak}"
    ));
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
    }
}

#[cfg(target_os = "windows")]
fn reveal_installer(window: &Window) {
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, HWND_NOTOPMOST, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos,
    };
    let Some(hwnd) = installer_hwnd(window) else {
        return;
    };
    let uncloak = set_installer_dwm_attribute(hwnd, DWMWA_CLOAK, false);
    trace(&format!("setup_reveal_after_present uncloak={uncloak}"));
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        let _ = BringWindowToTop(hwnd);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
    }
}

#[derive(Clone)]
struct SystemPaths {
    default_install_dir: PathBuf,
    desktop_dir: PathBuf,
    start_menu_dir: PathBuf,
    appdata_dir: PathBuf,
    test_appdata: Option<PathBuf>,
}

impl SystemPaths {
    fn detect() -> Self {
        if let Some(root) = std::env::var_os("STILL_SETUP_TEST_ROOT") {
            let root = PathBuf::from(root);
            let appdata = root.join("AppData").join("Roaming");
            return Self {
                default_install_dir: root.join("Programs").join("STILL"),
                desktop_dir: root.join("Desktop"),
                start_menu_dir: root.join("StartMenu").join("Programs"),
                appdata_dir: appdata.clone(),
                test_appdata: Some(appdata),
            };
        }
        let profile = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| profile.join("AppData").join("Local"));
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| profile.join("AppData").join("Roaming"));
        Self {
            default_install_dir: local.join("Programs").join("STILL"),
            desktop_dir: profile.join("Desktop"),
            start_menu_dir: roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
            appdata_dir: roaming,
            test_appdata: None,
        }
    }

    fn guard_file(&self) -> PathBuf {
        self.appdata_dir.join("STILL").join(GUARD_FILE)
    }

    fn default_display(&self) -> String {
        "%LOCALAPPDATA%\\Programs\\STILL".to_owned()
    }
}

#[derive(Clone)]
struct InstallOutcome {
    exe_path: PathBuf,
}

struct InstallShared {
    percent: AtomicU8,
    done: AtomicBool,
    result: Mutex<Option<Result<InstallOutcome, String>>>,
}

impl InstallShared {
    fn new() -> Self {
        Self {
            percent: AtomicU8::new(0),
            done: AtomicBool::new(false),
            result: Mutex::new(None),
        }
    }

    fn set_percent(&self, percent: u8) {
        self.percent.store(percent.min(100), Ordering::Relaxed);
    }

    fn finish(&self, result: Result<InstallOutcome, String>) {
        *self.result.lock().unwrap_or_else(|p| p.into_inner()) = Some(result);
        self.done.store(true, Ordering::Release);
    }
}

enum Phase {
    Welcome,
    Installing,
    Done(InstallOutcome),
    Failed(String),
}

struct SetupApp {
    focus_handle: FocusHandle,
    lang: Lang,
    phase: Phase,
    options_open: bool,
    paths: SystemPaths,
    install_dir: PathBuf,
    register_viewer: bool,
    progress: u8,
    auto_started: bool,
}

impl SetupApp {
    fn new(cx: &mut Context<Self>, lang: Lang) -> Self {
        let paths = SystemPaths::detect();
        let options_open = std::env::var_os("STILL_SETUP_TEST_OPEN_OPTIONS").is_some();
        Self {
            focus_handle: cx.focus_handle(),
            lang,
            phase: Phase::Welcome,
            options_open,
            install_dir: paths.default_install_dir.clone(),
            paths,
            register_viewer: true,
            progress: 0,
            auto_started: false,
        }
    }

    fn display_install_path(&self) -> String {
        if self.install_dir == self.paths.default_install_dir {
            self.paths.default_display()
        } else {
            self.install_dir.display().to_string()
        }
    }

    fn minimize_click(&mut self, _: &ClickEvent, window: &mut Window, _cx: &mut Context<Self>) {
        window.minimize_window();
    }

    fn close_click(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        trace("setup_close_clicked");
        window.remove_window();
        cx.quit();
    }

    fn toggle_options_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.phase, Phase::Welcome) {
            return;
        }
        self.options_open = !self.options_open;
        trace(if self.options_open {
            "setup_options_opened"
        } else {
            "setup_options_closed"
        });
        cx.notify();
    }

    fn toggle_viewer_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.phase, Phase::Welcome) {
            return;
        }
        self.register_viewer = !self.register_viewer;
        trace(&format!("setup_register_viewer={}", self.register_viewer));
        cx.notify();
    }

    fn choose_folder_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.phase, Phase::Welcome) {
            return;
        }
        trace("setup_folder_picker_requested");
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(
                self.lang.tr("选择安装位置", "Choose install location"),
            )),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                trace("setup_folder_picker_cancelled");
                return;
            };
            let Some(parent) = paths.into_iter().next() else {
                return;
            };
            let dir = if parent
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("STILL"))
            {
                parent
            } else {
                parent.join("STILL")
            };
            let _ = this.update(cx, |this, cx| {
                this.install_dir = dir.clone();
                trace(&format!("setup_install_dir={}", dir.display()));
                cx.notify();
            });
        })
        .detach();
    }

    fn install_click(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.start_install(cx);
    }

    fn retry_click(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.start_install(cx);
    }

    fn finish_click(&mut self, _: &ClickEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Phase::Done(outcome) = &self.phase else {
            return;
        };
        let exe = outcome.exe_path.clone();
        if std::env::var_os("STILL_SETUP_TEST_NO_LAUNCH").is_some() {
            trace("setup_finish_no_launch_test");
            cx.quit();
            return;
        }
        let mut command = std::process::Command::new(&exe);
        if let Some(parent) = exe.parent() {
            command.current_dir(parent);
        }
        if let Some(appdata) = self.paths.test_appdata.as_ref() {
            command.env("APPDATA", appdata);
        }
        match command.spawn() {
            Ok(_) => {
                trace("setup_launched_still");
                cx.quit();
            }
            Err(error) => {
                trace(&format!("setup_launch_failed {error}"));
                self.phase = Phase::Failed(self.lang.pick(
                    format!("无法启动静帧：{error}"),
                    format!("Could not launch STILL: {error}"),
                ));
                cx.notify();
            }
        }
    }

    fn start_install(&mut self, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Installing) {
            return;
        }
        let dir = self.install_dir.clone();
        let register = self.register_viewer;
        let paths = self.paths.clone();
        let lang = self.lang;
        trace(&format!(
            "setup_install_begin dir={} register_viewer={register}",
            dir.display()
        ));
        self.phase = Phase::Installing;
        self.progress = 0;
        cx.notify();

        let shared = Arc::new(InstallShared::new());
        let worker_shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let result = run_install(&dir, &paths, register, &worker_shared, lang);
            match &result {
                Ok(outcome) => trace(&format!(
                    "setup_install_ok exe={}",
                    outcome.exe_path.display()
                )),
                Err(error) => trace(&format!("setup_install_error {error}")),
            }
            worker_shared.finish(result);
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(24))
                    .await;
                let percent = shared.percent.load(Ordering::Relaxed);
                let done = shared.done.load(Ordering::Acquire);
                let result = if done {
                    shared
                        .result
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .take()
                } else {
                    None
                };
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !matches!(this.phase, Phase::Installing) {
                            return false;
                        }
                        this.progress = percent;
                        if let Some(result) = result {
                            this.phase = match result {
                                Ok(outcome) => Phase::Done(outcome),
                                Err(error) => Phase::Failed(error),
                            };
                            this.progress = 100;
                            cx.notify();
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }
}

fn trace(message: &str) {
    let Some(path) = std::env::var_os("STILL_SETUP_TRACE") else {
        return;
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(PathBuf::from(path))
    {
        use std::io::Write;
        let _ = writeln!(file, "{message}");
    }
}

fn pace_ms() -> u64 {
    std::env::var("STILL_SETUP_TEST_PACE_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(55)
}

fn pause() {
    let ms = pace_ms();
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

fn write_atomic(path: &Path, bytes: &[u8], lang: Lang) -> Result<(), String> {
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, bytes).map_err(|error| {
        lang.pick(
            format!("无法写入 {}：{error}", tmp.display()),
            format!("Cannot write {}: {error}", tmp.display()),
        )
    })?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first) => {
            // Windows refuses to replace an open executable; try a backup
            // swap so a failed upgrade can roll back to the old file.
            let backup = path.with_extension("old");
            if path.exists() {
                let _ = std::fs::remove_file(&backup);
                if std::fs::rename(path, &backup).is_ok() {
                    match std::fs::rename(&tmp, path) {
                        Ok(()) => {
                            let _ = std::fs::remove_file(&backup);
                            return Ok(());
                        }
                        Err(second) => {
                            let _ = std::fs::rename(&backup, path);
                            let _ = std::fs::remove_file(&tmp);
                            return Err(lang.pick(
                                format!("无法替换 {}：{first}；{second}", path.display()),
                                format!("Cannot replace {}: {first}; {second}", path.display()),
                            ));
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err(lang.pick(
                format!("无法替换 {}：{first}", path.display()),
                format!("Cannot replace {}: {first}", path.display()),
            ))
        }
    }
}

fn run_install(
    dir: &Path,
    paths: &SystemPaths,
    register_viewer: bool,
    shared: &InstallShared,
    lang: Lang,
) -> Result<InstallOutcome, String> {
    let existed = dir.exists();
    let result = run_install_inner(dir, paths, register_viewer, shared, lang);
    if result.is_err() && !existed {
        let _ = std::fs::remove_dir_all(dir);
    }
    result
}

fn run_install_inner(
    dir: &Path,
    paths: &SystemPaths,
    register_viewer: bool,
    shared: &InstallShared,
    lang: Lang,
) -> Result<InstallOutcome, String> {
    shared.set_percent(6);
    std::fs::create_dir_all(dir).map_err(|error| {
        lang.pick(
            format!("无法创建安装目录 {}：{error}", dir.display()),
            format!("Cannot create install folder {}: {error}", dir.display()),
        )
    })?;
    pause();

    shared.set_percent(20);
    let exe_path = dir.join(EXE_NAME);
    let dll_path = dir.join(DLL_NAME);
    write_atomic(&exe_path, PAYLOAD_EXE, lang)?;
    pause();

    shared.set_percent(48);
    write_atomic(&dll_path, PAYLOAD_DLL, lang)?;
    pause();

    let uninstall_path = dir.join("uninstall.exe");
    write_atomic(&uninstall_path, PAYLOAD_UNINSTALLER, lang)?;
    pause();

    shared.set_percent(54);
    for asset in PAYLOAD_ASSETS {
        let path = dir.join(asset.relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                lang.pick(
                    format!("无法创建资源目录 {}：{error}", parent.display()),
                    format!(
                        "Cannot create resource folder {}: {error}",
                        parent.display()
                    ),
                )
            })?;
        }
        write_atomic(&path, asset.bytes, lang)?;
    }
    pause();

    shared.set_percent(68);
    create_shortcuts(paths, &exe_path, dir, lang)?;
    pause();

    shared.set_percent(86);
    let guard_path = paths.guard_file();
    if let Some(parent) = guard_path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            lang.pick(
                format!("无法创建配置目录 {}：{error}", parent.display()),
                format!("Cannot create config folder {}: {error}", parent.display()),
            )
        })?;
    }
    std::fs::write(
        &guard_path,
        format!("version=1\nenabled={register_viewer}\n"),
    )
    .map_err(|error| {
        lang.pick(
            format!("无法写入默认看图配置 {}：{error}", guard_path.display()),
            format!(
                "Cannot write viewer config {}: {error}",
                guard_path.display()
            ),
        )
    })?;
    pause();

    register_uninstall(dir, &uninstall_path, paths, lang)?;
    pause();

    shared.set_percent(100);
    Ok(InstallOutcome { exe_path })
}

const UNINSTALL_REGISTRY_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\STILL";

#[cfg(windows)]
fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new(program);
    command.creation_flags(0x0800_0000);
    command
}

fn register_uninstall(
    dir: &Path,
    uninstall_path: &Path,
    paths: &SystemPaths,
    lang: Lang,
) -> Result<(), String> {
    let uninstall_command = format!("\"{}\" --uninstall", uninstall_path.display());
    let icon = format!("\"{}\",0", dir.join(EXE_NAME).display());
    if paths.test_appdata.is_some() {
        let marker_dir = paths.appdata_dir.join("STILL");
        std::fs::create_dir_all(&marker_dir).map_err(|error| {
            lang.pick(
                format!("无法写入卸载注册测试标记：{error}"),
                format!("Cannot write uninstall registration test marker: {error}"),
            )
        })?;
        std::fs::write(
            marker_dir.join("uninstall-registration.txt"),
            format!(
                "DisplayName=静帧 STILL\nDisplayVersion=1.0\nPublisher=旧时尘与土\nInstallLocation={}\nDisplayIcon={}\nUninstallString={}\nNoModify=1\nNoRepair=1\n",
                dir.display(),
                icon,
                uninstall_command
            ),
        )
        .map_err(|error| {
            lang.pick(
                format!("无法写入卸载注册测试标记：{error}"),
                format!("Cannot write uninstall registration test marker: {error}"),
            )
        })?;
        return Ok(());
    }
    #[cfg(windows)]
    {
        let size_kb = directory_size(dir).div_ceil(1024).min(u32::MAX as u64) as u32;
        let dir_text = dir.display().to_string();
        let values = [
            ("DisplayName", "静帧 STILL"),
            ("DisplayVersion", "1.0"),
            ("Publisher", "旧时尘与土"),
            ("InstallLocation", &dir_text),
            ("DisplayIcon", &icon),
            ("UninstallString", &uninstall_command),
        ];
        for (name, value) in values {
            let status = hidden_command("reg.exe")
                .args([
                    "add",
                    UNINSTALL_REGISTRY_KEY,
                    "/v",
                    name,
                    "/t",
                    "REG_SZ",
                    "/d",
                    value,
                    "/f",
                ])
                .status()
                .map_err(|error| {
                    lang.pick(
                        format!("无法注册应用列表信息：{error}"),
                        format!("Cannot register installed-app information: {error}"),
                    )
                })?;
            if !status.success() {
                return Err(lang.pick(
                    "无法写入当前用户的应用卸载注册表".to_owned(),
                    "Cannot write the current-user uninstall registration".to_owned(),
                ));
            }
        }
        for name in ["NoModify", "NoRepair"] {
            let _ = hidden_command("reg.exe")
                .args([
                    "add",
                    UNINSTALL_REGISTRY_KEY,
                    "/v",
                    name,
                    "/t",
                    "REG_DWORD",
                    "/d",
                    "1",
                    "/f",
                ])
                .status();
        }
        let _ = hidden_command("reg.exe")
            .args([
                "add",
                UNINSTALL_REGISTRY_KEY,
                "/v",
                "EstimatedSize",
                "/t",
                "REG_DWORD",
                "/d",
                &size_kb.to_string(),
                "/f",
            ])
            .status();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (dir, uninstall_path, paths, lang);
        Err(lang.pick(
            "安装器目前只支持 Windows".to_owned(),
            "The installer currently supports Windows only".to_owned(),
        ))
    }
}

fn directory_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => directory_size(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map(|meta| meta.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

fn create_shortcuts(
    paths: &SystemPaths,
    exe_path: &Path,
    working_dir: &Path,
    lang: Lang,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::fs::create_dir_all(&paths.desktop_dir).map_err(|error| {
            lang.pick(
                format!("无法创建桌面快捷方式目录：{error}"),
                format!("Cannot create desktop shortcut folder: {error}"),
            )
        })?;
        std::fs::create_dir_all(&paths.start_menu_dir).map_err(|error| {
            lang.pick(
                format!("无法创建开始菜单目录：{error}"),
                format!("Cannot create Start menu folder: {error}"),
            )
        })?;
        let desktop = paths.desktop_dir.join("静帧 STILL.lnk");
        let start_menu = paths.start_menu_dir.join("静帧 STILL.lnk");
        create_shell_link(&desktop, exe_path, working_dir, lang)?;
        create_shell_link(&start_menu, exe_path, working_dir, lang)?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, exe_path, working_dir);
        Err(lang.pick(
            "STILL 安装器目前只支持 Windows".to_owned(),
            "The STILL installer currently supports Windows only".to_owned(),
        ))
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn create_shell_link(
    lnk_path: &Path,
    exe_path: &Path,
    working_dir: &Path,
    lang: Lang,
) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface, PCWSTR};

    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            lang.pick(
                format!("无法创建快捷方式目录：{error}"),
                format!("Cannot create shortcut folder: {error}"),
            )
        })?;
    }
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninitialize = initialized.is_ok();
        let result = (|| -> Result<(), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|error| {
                    lang.pick(
                        format!("无法创建快捷方式接口：{error}"),
                        format!("Cannot create shortcut interface: {error}"),
                    )
                })?;
            let exe_w = wide(&exe_path.display().to_string());
            let dir_w = wide(&working_dir.display().to_string());
            let desc_w = wide("静帧 STILL");
            let lnk_w = wide(&lnk_path.display().to_string());
            link.SetPath(PCWSTR(exe_w.as_ptr())).map_err(|error| {
                lang.pick(
                    format!("无法设置快捷方式目标：{error}"),
                    format!("Cannot set shortcut target: {error}"),
                )
            })?;
            link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))
                .map_err(|error| {
                    lang.pick(
                        format!("无法设置快捷方式目录：{error}"),
                        format!("Cannot set shortcut working folder: {error}"),
                    )
                })?;
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|error| {
                    lang.pick(
                        format!("无法设置快捷方式说明：{error}"),
                        format!("Cannot set shortcut description: {error}"),
                    )
                })?;
            link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0)
                .map_err(|error| {
                    lang.pick(
                        format!("无法设置快捷方式图标：{error}"),
                        format!("Cannot set shortcut icon: {error}"),
                    )
                })?;
            let persist: IPersistFile = link.cast().map_err(|error| {
                lang.pick(
                    format!("无法保存快捷方式：{error}"),
                    format!("Cannot save shortcut: {error}"),
                )
            })?;
            persist.Save(PCWSTR(lnk_w.as_ptr()), true).map_err(|error| {
                lang.pick(
                    format!("无法写出快捷方式 {}：{error}", lnk_path.display()),
                    format!("Cannot write shortcut {}: {error}", lnk_path.display()),
                )
            })
        })();
        if should_uninitialize {
            CoUninitialize();
        }
        result
    }
}

fn paint_logo_mountain(bounds: Bounds<gpui::Pixels>, window: &mut Window) {
    let sx = bounds.size.width.as_f32() / 88.0;
    let sy = bounds.size.height.as_f32() / 62.0;
    let origin = bounds.origin;
    let map = |x: f32, y: f32| origin + point(px(x * sx), px(y * sy));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(map(0.0, 49.0));
    path.cubic_bezier_to(map(31.5, 35.0), map(12.0, 38.5), map(21.0, 31.5));
    path.cubic_bezier_to(map(54.5, 41.0), map(40.0, 37.8), map(45.5, 44.5));
    path.cubic_bezier_to(map(88.0, 51.0), map(63.0, 37.7), map(71.5, 39.5));
    path.line_to(map(88.0, 62.0));
    path.line_to(map(0.0, 62.0));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(MIST));
    }
}

fn logo_mark() -> gpui::Div {
    div()
        .relative()
        .w(px(59.0))
        .h(px(41.0))
        .rounded(px(9.4))
        .overflow_hidden()
        .bg(rgb(TEAL))
        .child(
            div()
                .absolute()
                .left(px(34.3))
                .top(px(6.6))
                .size(px(13.1))
                .rounded_full()
                .bg(rgb(IVORY)),
        )
        .child(
            gpui::canvas(
                |_, _, _| (),
                |bounds, (), window, _| paint_logo_mountain(bounds, window),
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full(),
        )
}

fn brand_name() -> gpui::Div {
    div()
        .mt(px(7.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(
            div()
                .font_family("Noto Serif SC")
                .text_size(px(13.3))
                .line_height(px(17.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(INK))
                .child("静帧"),
        )
        .child(
            div()
                .text_size(px(8.0))
                .line_height(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(0x0d14189e))
                .child("STILL"),
        )
}

fn teal_button(id: &'static str, label: &'static str, width: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .mt(px(17.0))
        .w(px(width))
        .h(px(38.0))
        .rounded(px(4.0))
        .bg(rgb(TEAL))
        .hover(|style| style.bg(rgb(INK)))
        .cursor_pointer()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(IVORY))
        .child(label)
}

fn outline_button(id: &'static str, label: &'static str, width: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .w(px(width))
        .h(px(34.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(rgba(0x0d141840))
        .hover(|style| style.bg(rgba(0x17323c0d)))
        .cursor_pointer()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgba(0x0d1418b0))
        .child(label)
}

fn gear_icon() -> gpui::Div {
    div()
        .relative()
        .w(px(11.0))
        .h(px(11.0))
        .child(
            div()
                .absolute()
                .left(px(3.0))
                .top(px(3.0))
                .size(px(5.0))
                .rounded_full()
                .border_1()
                .border_color(rgb(TEAL)),
        )
        .child(
            div()
                .absolute()
                .left(px(5.0))
                .top(px(0.0))
                .w(px(1.0))
                .h(px(2.0))
                .bg(rgb(TEAL)),
        )
        .child(
            div()
                .absolute()
                .left(px(5.0))
                .top(px(9.0))
                .w(px(1.0))
                .h(px(2.0))
                .bg(rgb(TEAL)),
        )
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(5.0))
                .w(px(2.0))
                .h(px(1.0))
                .bg(rgb(TEAL)),
        )
        .child(
            div()
                .absolute()
                .left(px(9.0))
                .top(px(5.0))
                .w(px(2.0))
                .h(px(1.0))
                .bg(rgb(TEAL)),
        )
}

fn folder_icon() -> gpui::Div {
    div()
        .relative()
        .w(px(14.0))
        .h(px(12.0))
        .child(
            div()
                .absolute()
                .left(px(1.0))
                .top(px(1.0))
                .w(px(6.0))
                .h(px(2.2))
                .rounded(px(1.0))
                .bg(rgb(TEAL)),
        )
        .child(
            div()
                .absolute()
                .left(px(0.5))
                .top(px(2.4))
                .w(px(13.0))
                .h(px(8.5))
                .rounded(px(1.5))
                .border_1()
                .border_color(rgb(TEAL)),
        )
}

impl Render for SetupApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !FIRST_RENDER.swap(true, Ordering::Relaxed) {
            trace("setup_first_render_entered");
            // The first draw happens before GPUI presents it. Make the
            // positioned native window visible under DWM's cloak for one
            // presented frame, then reveal that complete frame in place.
            window.on_next_frame(|window, _| {
                #[cfg(target_os = "windows")]
                cloak_installer_for_first_frame(window);
                window.on_next_frame(|window, _| {
                    #[cfg(target_os = "windows")]
                    reveal_installer(window);
                });
            });
        }
        if !self.auto_started
            && matches!(self.phase, Phase::Welcome)
            && std::env::var_os("STILL_SETUP_TEST_AUTO").is_some()
        {
            self.auto_started = true;
            self.start_install(cx);
        }

        let mut root = div()
            .id("still-setup-root")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            // Background drag surface: interactive controls sit above it.
            .child(
                div()
                    .id("still-setup-drag")
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(WINDOW_W))
                    .h(px(WINDOW_H))
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    }),
            );

        // Flat window controls: a short dash and a thin cross.
        root = root
            .child(
                div()
                    .id("setup-minimize")
                    .role(gpui::Role::Button)
                    .aria_label(self.lang.tr("最小化", "Minimize"))
                    .absolute()
                    .right(px(38.0))
                    .top(px(12.0))
                    .size(px(22.0))
                    .rounded(px(4.0))
                    .hover(|style| style.bg(rgba(0x0d14180f)))
                    .cursor_pointer()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(9.0)).h(px(1.2)).bg(rgba(0x0d141885)))
                    .on_click(cx.listener(Self::minimize_click)),
            )
            .child(
                div()
                    .id("setup-close")
                    .role(gpui::Role::Button)
                    .aria_label(self.lang.tr("关闭", "Close"))
                    .absolute()
                    .right(px(13.0))
                    .top(px(12.0))
                    .size(px(22.0))
                    .rounded(px(4.0))
                    .hover(|style| style.bg(rgba(0x0d14180f)))
                    .cursor_pointer()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(15.0))
                            .line_height(px(15.0))
                            .text_color(rgba(0x0d14188c))
                            .child("×"),
                    )
                    .on_click(cx.listener(Self::close_click)),
            );

        let mut content = div()
            .absolute()
            .left_0()
            .top_0()
            .w(px(WINDOW_W))
            .h(px(WINDOW_H))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(logo_mark())
            .child(brand_name());

        match &self.phase {
            Phase::Welcome => {
                content = content.child(
                    teal_button(
                        "setup-install",
                        self.lang.tr("立即安装", "Install Now"),
                        166.0,
                    )
                    .mt(px(if self.options_open { 17.0 } else { 23.0 }))
                    .on_click(cx.listener(Self::install_click)),
                );
                if self.options_open {
                    content = content.child(
                        div()
                            .mt(px(16.0))
                            .w(px(340.0))
                            .flex()
                            .flex_col()
                            .child(div().w_full().h(px(1.0)).bg(rgba(HAIRLINE)))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(32.0))
                                    .px(px(2.0))
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(10.0))
                                            .text_color(rgba(0x0d1418d1))
                                            .child(self.display_install_path()),
                                    )
                                    .child(
                                        div()
                                            .id("setup-choose-folder")
                                            .role(gpui::Role::Button)
                                            .aria_label(
                                                self.lang
                                                    .tr("选择安装位置", "Choose install location"),
                                            )
                                            .size(px(22.0))
                                            .rounded(px(4.0))
                                            .hover(|style| style.bg(rgba(0x0d14180d)))
                                            .cursor_pointer()
                                            .occlude()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(folder_icon())
                                            .on_click(cx.listener(Self::choose_folder_click)),
                                    ),
                            )
                            .child(div().w_full().h(px(1.0)).bg(rgba(HAIRLINE))),
                    );
                    content = content.child(
                        div()
                            .id("setup-viewer-option")
                            .role(gpui::Role::Button)
                            .aria_label(
                                self.lang
                                    .tr("设为当前用户看图应用", "Set STILL as my image viewer"),
                            )
                            .mt(px(11.0))
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .cursor_pointer()
                            .occlude()
                            .hover(|style| style.opacity(0.78))
                            .on_click(cx.listener(Self::toggle_viewer_click))
                            .child(if self.register_viewer {
                                div()
                                    .size(px(12.0))
                                    .rounded(px(2.0))
                                    .bg(rgb(TEAL))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .text_size(px(9.0))
                                            .line_height(px(9.0))
                                            .text_color(rgb(IVORY))
                                            .child("✓"),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .size(px(12.0))
                                    .rounded(px(2.0))
                                    .border_1()
                                    .border_color(rgba(0x17323cb3))
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgba(0x0d1418db))
                                    .child(self.lang.tr(
                                        "设为当前用户看图应用",
                                        "Set STILL as my image viewer",
                                    )),
                            ),
                    );
                }
                content = content.child(
                    div()
                        .id("setup-more")
                        .role(gpui::Role::Button)
                        .aria_label(self.lang.tr("自定义选项", "Customize options"))
                        .mt(px(if self.options_open { 13.0 } else { 21.0 }))
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .cursor_pointer()
                        .occlude()
                        .hover(|style| style.opacity(0.72))
                        .on_click(cx.listener(Self::toggle_options_click))
                        .child(gear_icon())
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(TEAL))
                                .child(if self.options_open {
                                    self.lang.tr("收起选项", "Hide options")
                                } else {
                                    self.lang.tr("自定义选项", "Customize options")
                                }),
                        ),
                );
            }
            Phase::Installing => {
                let fill = 300.0 * f32::from(self.progress) / 100.0;
                content = content.child(
                    div()
                        .mt(px(44.0))
                        .w(px(300.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .w(px(300.0))
                                .h(px(5.0))
                                .rounded(px(2.5))
                                .bg(rgba(0x17323c26))
                                .child(
                                    div()
                                        .w(px(fill.max(0.01)))
                                        .h(px(5.0))
                                        .rounded(px(2.5))
                                        .bg(rgb(TEAL)),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(15.0))
                                .text_size(px(11.0))
                                .text_color(rgba(0x0d1418c2))
                                .child(self.lang.pick(
                                    format!("已安装 {}%", self.progress),
                                    format!("Installed {}%", self.progress),
                                )),
                        ),
                );
            }
            Phase::Done(outcome) => {
                let _ = outcome;
                content = content
                    .child(
                        div()
                            .mt(px(23.0))
                            .size(px(24.0))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(TEAL))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .line_height(px(14.0))
                                    .text_color(rgb(TEAL))
                                    .child("✓"),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(9.0))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(INK))
                            .child(self.lang.tr("安装完成", "Installation complete")),
                    )
                    .child(
                        teal_button(
                            "setup-finish",
                            self.lang.tr("打开静帧", "Open STILL"),
                            142.0,
                        )
                        .mt(px(17.0))
                        .h(px(36.0))
                        .text_size(px(11.5))
                        .on_click(cx.listener(Self::finish_click)),
                    );
            }
            Phase::Failed(message) => {
                content = content
                    .child(
                        div()
                            .mt(px(18.0))
                            .max_w(px(390.0))
                            .text_size(px(11.0))
                            .line_height(px(17.0))
                            .text_color(rgba(0x0d1418d9))
                            .child(message.clone()),
                    )
                    .child(
                        div()
                            .mt(px(14.0))
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                outline_button(
                                    "setup-fail-close",
                                    self.lang.tr("关闭", "Close"),
                                    96.0,
                                )
                                .on_click(cx.listener(Self::close_click_no_window)),
                            )
                            .child(
                                teal_button("setup-retry", self.lang.tr("重试", "Retry"), 122.0)
                                    .mt(px(0.0))
                                    .h(px(34.0))
                                    .text_size(px(11.0))
                                    .on_click(cx.listener(Self::retry_click)),
                            ),
                    );
            }
        }

        root.child(content)
    }
}

impl SetupApp {
    fn close_click_no_window(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.remove_window();
        cx.quit();
    }
}

fn main() {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        trace(&format!("setup_panic {info}"));
        previous_hook(info);
    }));
    trace("setup_main_enter");
    let lang = Lang::detect();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx: &mut App| {
            trace("setup_application_callback");
            gpui_kit::base::init(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::centered(
                        None,
                        size(px(WINDOW_W), px(WINDOW_H)),
                        cx,
                    )),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some(SharedString::from(
                            lang.tr("静帧 STILL 安装程序", "STILL Setup"),
                        )),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    app_owns_titlebar_drag: true,
                    window_background: WindowBackgroundAppearance::Opaque,
                    is_resizable: false,
                    is_minimizable: true,
                    is_movable: true,
                    // Keep the native window hidden until GPUI has applied
                    // the centered placement and presented the first frame.
                    // Showing it from render exposes Windows' CW_USEDEFAULT
                    // bounds first, which makes the installer drift.
                    show: false,
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    trace("setup_window_closure");
                    let app = cx.new(|cx| SetupApp::new(cx, lang));
                    window.focus(&app.read(cx).focus_handle.clone(), cx);
                    // Apply GPUI's centered placement to the hidden native
                    // window and bring it forward after its first frame.
                    #[cfg(target_os = "windows")]
                    window.activate_window();
                    trace("setup_window_created");
                    app
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
