#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
//! Small standalone uninstaller embedded by `still-setup`.

use std::path::{Path, PathBuf};

const UNINSTALL_REGISTRY_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\STILL";

struct UninstallPaths {
    desktop: PathBuf,
    start_menu: PathBuf,
    appdata: PathBuf,
    test_root: bool,
}

impl UninstallPaths {
    fn detect() -> Self {
        if let Some(root) = std::env::var_os("STILL_SETUP_TEST_ROOT") {
            let root = PathBuf::from(root);
            return Self {
                desktop: root.join("Desktop"),
                start_menu: root.join("StartMenu").join("Programs"),
                appdata: root.join("AppData").join("Roaming"),
                test_root: true,
            };
        }
        let profile = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| profile.join("AppData").join("Roaming"));
        Self {
            desktop: profile.join("Desktop"),
            start_menu: roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
            appdata: roaming,
            test_root: false,
        }
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new(program);
    command.creation_flags(0x0800_0000);
    command
}

#[cfg(windows)]
fn confirm() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONQUESTION, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
    let message = if primary == 0x04 {
        "确定要卸载静帧 STILL 1.0 吗？\n\n将删除程序文件、桌面与开始菜单快捷方式，并移除默认看图标记。"
    } else {
        "Uninstall STILL 1.0?\n\nProgram files, desktop and Start menu shortcuts, and the default-viewer marker will be removed."
    };
    let caption = if primary == 0x04 {
        "卸载静帧 STILL"
    } else {
        "Uninstall STILL"
    };
    let message = wide(message);
    let caption = wide(caption);
    let answer = unsafe {
        MessageBoxW(
            None,
            windows::core::PCWSTR(message.as_ptr()),
            windows::core::PCWSTR(caption.as_ptr()),
            MB_YESNO | MB_ICONQUESTION | MB_TOPMOST,
        )
    };
    answer == IDYES
}

#[cfg(windows)]
fn remove_directory_contents_except(dir: &Path, keep: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(windows)]
fn main() {
    let silent = std::env::args().any(|arg| arg == "--yes");
    if !silent && !confirm() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let paths = UninstallPaths::detect();
    let _ = std::fs::remove_file(paths.desktop.join("静帧 STILL.lnk"));
    let _ = std::fs::remove_file(paths.start_menu.join("静帧 STILL.lnk"));
    let marker_dir = paths.appdata.join("STILL");
    let _ = std::fs::remove_file(marker_dir.join("default-viewer-v1.txt"));
    if paths.test_root {
        let _ = std::fs::remove_file(marker_dir.join("uninstall-registration.txt"));
    } else {
        let _ = hidden_command("reg.exe")
            .args(["delete", UNINSTALL_REGISTRY_KEY, "/f"])
            .status();
    }
    remove_directory_contents_except(dir, &exe);

    // `timeout.exe` rejects redirected input in a windowless process. `ping`
    // provides a console-independent delay so the uninstaller has exited
    // before cmd removes its image and the now-empty install folder.
    let script = format!(
        "@ping 127.0.0.1 -n 3 >NUL & del /F /Q \"{}\" >NUL 2>NUL & rmdir /Q \"{}\" >NUL 2>NUL",
        exe.display(),
        dir.display()
    );
    let _ = hidden_command("cmd.exe").args(["/C", &script]).spawn();
}

#[cfg(not(windows))]
fn main() {}
