//! Automatic per-user Windows image-viewer registration and tamper repair.
//!
//! Windows 11 protects packaged UserChoice hashes. STILL therefore registers
//! normal candidate ProgIDs and a per-extension HKCU open verb, which Shell
//! resolves even when the protected choice still names a packaged handler.
//! The approach follows the MIT-licensed per-user Classes fallback studied in
//! PS-SFTA forks, scoped narrowly to STILL's supported image extensions. A
//! background guard restores the verb if WPS, Baidu, Quark or another program
//! replaces it, with a shared backoff and without repeated Shell broadcasts.

pub(super) const REGISTRY_NAME: &str = "STILL";
pub(super) const PROG_ID: &str = "STILL.Image";
const GUARD_FILE: &str = "default-viewer-v1.txt";
/// Must stay in sync with THUMBNAIL_CLSID in src/thumbnail_provider.rs.
const THUMBNAIL_CLSID: &str = "{FACFC3C7-6508-4CBD-B6B9-B8CD21D355D7}";
const THUMBNAIL_PROVIDER_NAME: &str = "STILL Photoshop Thumbnail Provider";
const THUMBNAIL_HANDLER_IID: &str = "{E357FCCD-A995-4576-B01F-234630154E96}";
const THUMBNAIL_DLL_FILE: &str = "still_thumbnail.dll";
const THUMBNAIL_EXTENSIONS: [&str; 3] = [".psd", ".psb", ".pdd"];
#[cfg(windows)]
static SUPPRESSED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();
pub(super) const EXTENSIONS: [&str; 18] = [
    ".jpg", ".jpeg", ".png", ".webp", ".gif", ".bmp", ".tif", ".tiff", ".qoi", ".avif", ".heic",
    ".heif", ".hif", ".jxl", ".svg", ".psd", ".dng", ".exr",
];

/// SVG stays a normal registered Open With candidate, but Windows binds it to
/// the shared MSEdgeHTM class. Redirecting that class would also hijack HTML,
/// so SVG is deliberately excluded from automatic takeover and status counts.
fn association_owned(extension: &str) -> bool {
    !extension.eq_ignore_ascii_case(".svg")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AssociationStatus {
    pub(super) registered: bool,
    pub(super) points_to_current_executable: bool,
    pub(super) default_count: usize,
    pub(super) total: usize,
}

impl AssociationStatus {
    pub(super) fn ready(self) -> bool {
        self.registered && self.points_to_current_executable
    }

    pub(super) fn all_default(self) -> bool {
        self.total > 0 && self.default_count == self.total
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DefaultRequestResult {
    pub(super) applied: usize,
    pub(super) total: usize,
    pub(super) failed_extensions: Vec<String>,
    pub(super) guard_enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AssociationCulprit {
    pub(super) extension: String,
    pub(super) prog_id: String,
    pub(super) label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum GuardReport {
    Clean,
    Repaired {
        culprits: Vec<AssociationCulprit>,
        restored: usize,
        remaining: usize,
        refreshed_registration: bool,
    },
}

fn command_for(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

fn icon_for(exe: &str) -> String {
    format!("\"{exe}\",0")
}

/// Runs on a background worker after the user chooses “设为默认看图”. Only
/// the current user's HKCU registrations and file choices are written.
pub(super) fn set_as_default_image_viewer() -> Result<DefaultRequestResult, String> {
    #[cfg(not(windows))]
    {
        Err(tr("设为默认看图程序目前只支持 Windows").to_owned())
    }
    #[cfg(windows)]
    {
        let exe = std::env::current_exe()
            .map_err(|error| tfmt("无法定位 STILL 程序路径：{error}", &[("error", &error)]))?;
        register_current_executable(&exe)?;
        if needs_legacy_userchoice_fallback() {
            let unresolved: Vec<&str> = EXTENSIONS
                .iter()
                .copied()
                .filter(|extension| association_owned(extension) && !default_is_still(extension))
                .collect();
            if !unresolved.is_empty() {
                let _ = run_sfta_defaults(&unresolved);
            }
        }
        let status = query_status_for(&exe);
        let failed_extensions: Vec<String> = EXTENSIONS
            .iter()
            .filter(|extension| association_owned(extension) && !default_is_still(extension))
            .map(|extension| (*extension).to_owned())
            .collect();
        if status.default_count == 0 {
            return Err(tfmt(
                "Windows 未接受自动写入（{} 项失败），关联未改变",
                &[("", &(failed_extensions.len()))],
            ));
        }
        for extension in &failed_extensions {
            mark_unrestorable(
                extension,
                current_handler(extension).as_deref().unwrap_or(""),
            );
            // Rewriting a rejected choice on every guard tick was the source
            // of the flashing desktop. Remove only STILL's own rejected
            // UserChoice so Windows can show STILL as a normal registered
            // choice and let the user confirm it once in Default Apps.
            clear_own_rejected_choice(extension);
        }
        set_guard_enabled(true)?;
        notify_shell_associations_changed();
        Ok(DefaultRequestResult {
            applied: status.default_count,
            total: status.total,
            failed_extensions,
            guard_enabled: true,
        })
    }
}

/// Opens the Windows Default Apps surface for a classic desktop app. Windows
/// 11 22H2+ can deep-link to STILL's registered application page; older builds
/// get the overview. This mirrors LiteView's policy: register normally and
/// let Windows ask the user once instead of repeatedly writing protected data.
pub(super) fn open_default_apps_settings() -> Result<(), String> {
    #[cfg(not(windows))]
    {
        Err(tr("默认应用设置目前只支持 Windows").to_owned())
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{PCWSTR, w};

        let build: u32 = get_string(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            Some("CurrentBuildNumber"),
        )
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
        let specific = build >= 22621;
        let mut candidates = Vec::with_capacity(2);
        if specific {
            candidates.push("ms-settings:defaultapps?registeredAppUser=STILL");
        }
        candidates.push("ms-settings:defaultapps");
        let mut last = String::new();
        for uri in candidates {
            let target = wide(uri);
            let result = unsafe {
                windows::Win32::UI::Shell::ShellExecuteW(
                    None,
                    w!("open"),
                    PCWSTR::from_raw(target.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            if result.0 as isize > 32 {
                return Ok(());
            }
            last = format!("ShellExecute={}", result.0 as isize);
        }
        Err(tfmt(
            "无法打开 Windows 默认应用设置：{last}",
            &[("last", &last)],
        ))
    }
}

pub(super) fn guard_enabled() -> bool {
    let Ok(base) = config_base() else {
        return false;
    };
    std::fs::read_to_string(base.join(GUARD_FILE))
        .ok()
        .is_some_and(|text| text.lines().any(|line| line.trim() == "enabled=true"))
}

pub(super) fn set_guard_enabled(enabled: bool) -> Result<(), String> {
    let path = config_base()?.join(GUARD_FILE);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| tfmt("无法创建默认看图守护目录：{error}", &[("error", &error)]))?;
    }
    std::fs::write(&path, format!("version=1\nenabled={enabled}\n"))
        .map_err(|error| tfmt("无法保存默认看图守护状态：{error}", &[("error", &error)]))
}

fn config_base() -> Result<std::path::PathBuf, String> {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .map(|base| base.join("STILL"))
        .ok_or_else(|| tr("找不到 STILL 配置目录").to_owned())
}

/// Periodic worker entry. A clean check does no PowerShell work; repairs run
/// only when an effective handler changed or STILL's own registration moved.
pub(super) fn guard_scan_and_repair(exe: &std::path::Path) -> Result<GuardReport, String> {
    #[cfg(not(windows))]
    {
        let _ = exe;
        Ok(GuardReport::Clean)
    }
    #[cfg(windows)]
    {
        let _ = ensure_thumbnail_provider();
        let status = query_status_for(exe);
        let refreshed_registration = !status.ready();
        if refreshed_registration {
            register_current_executable(exe)?;
        }
        // The per-extension HKCU open verb makes Shell resolve STILL even when
        // a protected UserChoice still names a packaged Photos provider. If
        // another software later replaces that verb, restore our registration
        // once and back off if Windows still refuses the specific source.
        let mut culprits: Vec<AssociationCulprit> = foreign_handlers()
            .into_iter()
            .filter(|culprit| !is_suppressed(&culprit.extension, &culprit.prog_id))
            .collect();
        if culprits.is_empty() && !refreshed_registration {
            return Ok(GuardReport::Clean);
        }
        if !culprits.is_empty() {
            register_current_executable(exe)?;
            if needs_legacy_userchoice_fallback() {
                let extensions: Vec<&str> = culprits
                    .iter()
                    .map(|culprit| culprit.extension.as_str())
                    .collect();
                let _ = run_sfta_defaults(&extensions);
            }
            for culprit in &culprits {
                if !default_is_still(&culprit.extension) {
                    mark_unrestorable(&culprit.extension, &culprit.prog_id);
                }
            }
            notify_shell_associations_changed();
            culprits.retain(|culprit| !default_is_still(&culprit.extension));
        }
        let after = query_status_for(exe);
        Ok(GuardReport::Repaired {
            restored: after.default_count.saturating_sub(status.default_count),
            remaining: after.total.saturating_sub(after.default_count),
            culprits,
            refreshed_registration,
        })
    }
}

fn culprit_label(prog_id: &str) -> String {
    let lower = prog_id.to_ascii_lowercase();
    if lower.contains("wps") || lower.contains("kingsoft") {
        "WPS".to_owned()
    } else if lower.contains("baidu") {
        tr("百度网盘").to_owned()
    } else if lower.contains("quark") {
        tr("夸克").to_owned()
    } else if lower.contains("2345") {
        tr("2345看图王").to_owned()
    } else if prog_id.trim().is_empty() {
        tr("未指定程序").to_owned()
    } else {
        prog_id.to_owned()
    }
}

#[cfg(windows)]
fn mark_unrestorable(extension: &str, prog_id: &str) {
    SUPPRESSED
        .get_or_init(|| std::sync::Mutex::new(Default::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(format!(
            "{}|{}",
            extension.to_ascii_lowercase(),
            prog_id.to_ascii_lowercase()
        ));
}

#[cfg(windows)]
fn is_suppressed(extension: &str, prog_id: &str) -> bool {
    SUPPRESSED
        .get_or_init(|| std::sync::Mutex::new(Default::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(&format!(
            "{}|{}",
            extension.to_ascii_lowercase(),
            prog_id.to_ascii_lowercase()
        ))
}

/// Clears only a UserChoice/UserChoiceLatest that names STILL's own ProgID but
/// was rejected by the Shell. Other applications' choices are never touched.
#[cfg(windows)]
fn clear_own_rejected_choice(extension: &str) -> bool {
    use windows::Win32::System::Registry::RegDeleteTreeW;

    let base = format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{extension}");
    let mut removed = false;
    for leaf in ["UserChoiceLatest", "UserChoice"] {
        let path = format!(r"{base}\{leaf}");
        let names_still = get_string(HKEY_CURRENT_USER, &path, Some("ProgId"))
            .as_deref()
            .is_some_and(|value| value.eq_ignore_ascii_case(PROG_ID));
        if !names_still {
            continue;
        }
        let path_w = wide(&path);
        let status =
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR::from_raw(path_w.as_ptr())) };
        if status == ERROR_SUCCESS {
            removed = true;
        }
    }
    removed
}

#[cfg(windows)]
fn foreign_handlers() -> Vec<AssociationCulprit> {
    EXTENSIONS
        .iter()
        .filter(|extension| association_owned(extension) && !default_is_still(extension))
        .map(|extension| {
            let prog_id = current_handler(extension).unwrap_or_default();
            AssociationCulprit {
                extension: (*extension).to_owned(),
                label: culprit_label(&prog_id),
                prog_id,
            }
        })
        .collect()
}

pub(super) fn current_status() -> AssociationStatus {
    #[cfg(windows)]
    {
        std::env::current_exe()
            .map(|exe| query_status_for(&exe))
            .unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        AssociationStatus {
            total: EXTENSIONS
                .iter()
                .filter(|extension| association_owned(extension))
                .count(),
            ..AssociationStatus::default()
        }
    }
}

#[cfg(windows)]
fn query_status_for(exe: &std::path::Path) -> AssociationStatus {
    let exe_text = exe.to_string_lossy();
    let registered_app = get_string(
        HKEY_CURRENT_USER,
        r"Software\RegisteredApplications",
        Some(REGISTRY_NAME),
    )
    .is_some_and(|value| value.eq_ignore_ascii_case(r"Software\STILL\Capabilities"));
    let command = get_string(
        HKEY_CURRENT_USER,
        r"Software\Classes\STILL.Image\shell\open\command",
        None,
    );
    let expected = command_for(&exe_text);
    let points_to_current_executable = command.as_deref() == Some(expected.as_str())
        && EXTENSIONS.iter().all(|extension| {
            get_string(
                HKEY_CURRENT_USER,
                &format!(r"Software\Classes\{extension}\shell\open\command"),
                None,
            )
            .as_deref()
                == Some(expected.as_str())
        });
    AssociationStatus {
        registered: registered_app && command.is_some(),
        points_to_current_executable,
        default_count: EXTENSIONS
            .iter()
            .filter(|extension| association_owned(extension) && default_is_still(extension))
            .count(),
        total: EXTENSIONS
            .iter()
            .filter(|extension| association_owned(extension))
            .count(),
    }
}

#[cfg(windows)]
fn current_handler(extension: &str) -> Option<String> {
    let latest = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{extension}\UserChoiceLatest\ProgId"
    );
    let legacy = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{extension}\UserChoice"
    );
    get_string(HKEY_CURRENT_USER, &latest, Some("ProgId"))
        .or_else(|| get_string(HKEY_CURRENT_USER, &latest, None))
        .or_else(|| get_string(HKEY_CURRENT_USER, &legacy, Some("ProgId")))
        .or_else(|| {
            get_string(
                HKEY_CURRENT_USER,
                &format!(r"Software\Classes\{extension}"),
                None,
            )
        })
}

#[cfg(windows)]
fn default_is_still(extension: &str) -> bool {
    // Only the executable the Shell can actually resolve counts. Registry
    // values naming STILL.Image can remain after Windows rejects their hash;
    // treating those names as success was why the old UI over-reported and
    // why a rejected choice could never enter the repair backoff.
    effective_executable(extension).is_some_and(|executable| {
        std::path::Path::new(&executable)
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("still.exe"))
    })
}

#[cfg(windows)]
fn effective_executable(extension: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    use windows::core::PWSTR;
    let extension_w = wide(extension);
    let mut size = 0u32;
    let first = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            PCWSTR::from_raw(extension_w.as_ptr()),
            PCWSTR::null(),
            None,
            &mut size,
        )
    };
    if first.is_err() || !(2..=32 * 1024).contains(&size) {
        return None;
    }
    let mut buffer = vec![0u16; size as usize];
    let second = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            PCWSTR::from_raw(extension_w.as_ptr()),
            PCWSTR::null(),
            Some(PWSTR::from_raw(buffer.as_mut_ptr())),
            &mut size,
        )
    };
    if second.is_err() {
        return None;
    }
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16(&buffer[..end]).ok()
}

#[cfg(windows)]
fn associated_progid(extension: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW};
    use windows::core::PWSTR;

    let extension_w = wide(extension);
    let mut size = 0u32;
    let first = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_PROGID,
            PCWSTR::from_raw(extension_w.as_ptr()),
            PCWSTR::null(),
            None,
            &mut size,
        )
    };
    if first.is_err() || !(2..=32 * 1024).contains(&size) {
        return None;
    }
    let mut buffer = vec![0u16; size as usize];
    let second = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_PROGID,
            PCWSTR::from_raw(extension_w.as_ptr()),
            PCWSTR::null(),
            Some(PWSTR::from_raw(buffer.as_mut_ptr())),
            &mut size,
        )
    };
    if second.is_err() {
        return None;
    }
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16(&buffer[..end]).ok()
}

/// Windows 10 and Windows 11 before the 24H2 UserChoiceLatest rollout use
/// the legacy hash implemented by the vendored PS-SFTA engine. Keep that
/// established path for older builds; build 26100+ uses the verified
/// per-user Classes verbs above instead.
#[cfg(windows)]
fn needs_legacy_userchoice_fallback() -> bool {
    get_string(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        Some("CurrentBuildNumber"),
    )
    .and_then(|build| build.parse::<u32>().ok())
    .is_some_and(legacy_userchoice_build)
}

fn legacy_userchoice_build(build: u32) -> bool {
    (10240..26100).contains(&build)
}

/// Legacy Windows 10 / early Windows 11 fallback. On those builds only this
/// stable legacy hash path is called, never on the 26340 machine where the
/// script's UserChoiceLatest output was verified to be rejected.
#[cfg(windows)]
fn run_sfta_defaults(extensions: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if extensions.is_empty() {
        return Ok(());
    }
    let sfta_script = crate::assets_dir().join("tools/SFTA.ps1");
    if !sfta_script.is_file() {
        return Err(tr("缺少内置旧版 Windows 关联引擎 SFTA.ps1").to_owned());
    }
    const SCRIPT_COMMAND: &str = "$ErrorActionPreference='Stop'; . $env:STILL_SFTA_SCRIPT; foreach($ext in ($env:STILL_SFTA_EXTENSIONS -split ',')) { try { Set-FTA -ProgId 'STILL.Image' -Extension $ext | Out-Null } catch { Write-Output ('ERR ' + $ext + ' ' + $_.Exception.Message) } }";
    let encoded = base64_utf16le(SCRIPT_COMMAND);
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-OutputFormat",
            "Text",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .env("STILL_SFTA_SCRIPT", &sfta_script)
        .env("STILL_SFTA_EXTENSIONS", extensions.join(","))
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|error| {
            tfmt(
                "无法启动旧版 Windows 关联引擎：{error}",
                &[("error", &error)],
            )
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stdout);
        return Err(tfmt(
            "旧版 Windows 关联引擎异常退出（{}）：{}",
            &[
                ("", &(output.status)),
                ("", &(detail.lines().next().unwrap_or(tr("无输出")))),
            ],
        ));
    }
    Ok(())
}

fn base64_utf16le(value: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        output.push(TABLE[((value >> 18) & 63) as usize] as char);
        output.push(TABLE[((value >> 12) & 63) as usize] as char);
        output.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    output
}

#[cfg(windows)]
fn register_current_executable(exe: &std::path::Path) -> Result<(), String> {
    if !exe.is_file() {
        return Err(tr("找不到当前 STILL 可执行文件").to_owned());
    }
    let exe_text = exe.to_string_lossy();
    if exe_text.contains('"') {
        return Err(tr("程序路径包含无法登记的引号").to_owned());
    }
    let command = command_for(&exe_text);
    let icon = icon_for(&exe_text);
    set_string(
        HKEY_CURRENT_USER,
        r"Software\RegisteredApplications",
        Some(REGISTRY_NAME),
        r"Software\STILL\Capabilities",
    )?;
    set_string(
        HKEY_CURRENT_USER,
        r"Software\STILL\Capabilities",
        Some("ApplicationName"),
        "STILL",
    )?;
    set_string(
        HKEY_CURRENT_USER,
        r"Software\STILL\Capabilities",
        Some("ApplicationDescription"),
        tr("静帧 STILL · 本地看图软件"),
    )?;
    set_string(
        HKEY_CURRENT_USER,
        r"Software\STILL\Capabilities",
        Some("ApplicationIcon"),
        &icon,
    )?;
    let prog_id_key = format!(r"Software\Classes\{PROG_ID}");
    set_string(HKEY_CURRENT_USER, &prog_id_key, None, tr("STILL 图片"))?;
    set_string(
        HKEY_CURRENT_USER,
        &format!(r"{prog_id_key}\shell"),
        None,
        "open",
    )?;
    set_string(
        HKEY_CURRENT_USER,
        &format!(r"{prog_id_key}\shell\open"),
        None,
        tr("用静帧 STILL 打开"),
    )?;
    set_string(
        HKEY_CURRENT_USER,
        &format!(r"{prog_id_key}\DefaultIcon"),
        None,
        &icon,
    )?;
    set_string(
        HKEY_CURRENT_USER,
        &format!(r"{prog_id_key}\shell\open\command"),
        None,
        &command,
    )?;
    let app_key = r"Software\Classes\Applications\still.exe";
    set_string(
        HKEY_CURRENT_USER,
        app_key,
        Some("FriendlyAppName"),
        tr("静帧 STILL"),
    )?;
    set_string(HKEY_CURRENT_USER, app_key, None, "STILL")?;
    set_string(
        HKEY_CURRENT_USER,
        &format!(r"{app_key}\DefaultIcon"),
        None,
        &icon,
    )?;
    set_string(
        HKEY_CURRENT_USER,
        &format!(r"{app_key}\shell\open\command"),
        None,
        &command,
    )?;
    for extension in EXTENSIONS {
        let extension_key = format!(r"Software\Classes\{extension}");
        let extension_open = format!(r"{extension_key}\shell\open");
        let extension_command = format!(r"{extension_open}\command");
        // Normal HKCU registration plus the per-extension open verb. On
        // Windows 11 builds where protected UserChoice stays bound to a
        // packaged handler, the Shell still resolves this more specific HKCU
        // verb for the extension. It redirects only STILL's supported image
        // types and never changes another application's ProgID command.
        set_string(HKEY_CURRENT_USER, &extension_key, None, PROG_ID)?;
        set_string(
            HKEY_CURRENT_USER,
            &format!(r"{extension_key}\shell"),
            None,
            "open",
        )?;
        set_string(
            HKEY_CURRENT_USER,
            &extension_open,
            None,
            tr("用静帧 STILL 打开"),
        )?;
        set_string(HKEY_CURRENT_USER, &extension_command, None, &command)?;
        delete_value_if_present(HKEY_CURRENT_USER, &extension_command, "DelegateExecute");
        set_string(
            HKEY_CURRENT_USER,
            r"Software\STILL\Capabilities\FileAssociations",
            Some(extension),
            PROG_ID,
        )?;
        set_none(
            HKEY_CURRENT_USER,
            &format!(r"Software\Classes\{extension}\OpenWithProgids"),
            PROG_ID,
        )?;
        set_none(
            HKEY_CURRENT_USER,
            &format!(r"{app_key}\SupportedTypes"),
            extension,
        )?;
        set_none(
            HKEY_CURRENT_USER,
            &format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{extension}\OpenWithProgids"
            ),
            PROG_ID,
        )?;
    }
    redirect_locked_photo_handlers(&command);
    Ok(())
}

/// Windows 11 lets a packaged Photos handler ignore even an extension-specific
/// HKCU verb. The PS-SFTA 24H2/26H2 fork documents the per-user Classes
/// fallback for that case. Apply it only when the locked ProgID identifies
/// Microsoft Photos, never to a shared browser/document class such as
/// MSEdgeHTM or to arbitrary third-party applications.
#[cfg(windows)]
fn redirect_locked_photo_handlers(command: &str) {
    use windows::Win32::System::Registry::HKEY_CLASSES_ROOT;

    for extension in EXTENSIONS {
        let Some(prog_id) = associated_progid(extension) else {
            continue;
        };
        if prog_id.eq_ignore_ascii_case(PROG_ID) || prog_id.eq_ignore_ascii_case("Unknown") {
            continue;
        }
        let identity = get_string(
            HKEY_CLASSES_ROOT,
            &format!(r"{prog_id}\Application"),
            Some("AppUserModelID"),
        );
        let is_microsoft_photos = identity.as_deref().is_some_and(|value| {
            value
                .to_ascii_lowercase()
                .contains("microsoft.windows.photos")
        });
        if !is_microsoft_photos {
            continue;
        }
        let command_key = format!(r"Software\Classes\{prog_id}\shell\open\command");
        let _ = set_string(HKEY_CURRENT_USER, &command_key, None, command);
        delete_value_if_present(HKEY_CURRENT_USER, &command_key, "DelegateExecute");
    }
}

/// Registers STILL's in-proc PSD/PSB/PDD thumbnail handler for the current
/// user. The DLL sits next to still.exe and is built by the same Cargo command.
/// `Ok(false)` means this build/deployment has no provider DLL beside the EXE.
/// Existing, current registration is left untouched with no shell broadcast.
#[cfg(windows)]
pub(super) fn ensure_thumbnail_provider() -> Result<bool, String> {
    let exe = std::env::current_exe()
        .map_err(|error| tfmt("无法定位 STILL 程序路径：{error}", &[("error", &error)]))?;
    let Some(directory) = exe.parent() else {
        return Ok(false);
    };
    let dll = directory.join(THUMBNAIL_DLL_FILE);
    if !dll.is_file() {
        return Ok(false);
    }
    let dll_text = dll.to_string_lossy().into_owned();
    let clsid_key = format!(r"Software\Classes\CLSID\{THUMBNAIL_CLSID}");
    let inproc_key = format!(r"{clsid_key}\InprocServer32");
    let approved_key = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved";

    let mut current = get_string(HKEY_CURRENT_USER, &inproc_key, None).as_deref()
        == Some(dll_text.as_str())
        && get_string(HKEY_CURRENT_USER, &inproc_key, Some("ThreadingModel")).as_deref()
            == Some("Apartment")
        && get_string(HKEY_CURRENT_USER, approved_key, Some(THUMBNAIL_CLSID)).is_some();
    if current {
        for extension in THUMBNAIL_EXTENSIONS {
            let handler = format!(r"Software\Classes\{extension}\ShellEx\{THUMBNAIL_HANDLER_IID}");
            current &=
                get_string(HKEY_CURRENT_USER, &handler, None).as_deref() == Some(THUMBNAIL_CLSID);
        }
    }
    if current {
        return Ok(true);
    }

    set_string(HKEY_CURRENT_USER, &clsid_key, None, THUMBNAIL_PROVIDER_NAME)?;
    set_string(HKEY_CURRENT_USER, &inproc_key, None, &dll_text)?;
    set_string(
        HKEY_CURRENT_USER,
        &inproc_key,
        Some("ThreadingModel"),
        "Apartment",
    )?;
    set_string(
        HKEY_CURRENT_USER,
        approved_key,
        Some(THUMBNAIL_CLSID),
        THUMBNAIL_PROVIDER_NAME,
    )?;
    for extension in THUMBNAIL_EXTENSIONS {
        let handler = format!(r"Software\Classes\{extension}\ShellEx\{THUMBNAIL_HANDLER_IID}");
        set_string(HKEY_CURRENT_USER, &handler, None, THUMBNAIL_CLSID)?;
    }
    notify_shell_associations_changed();
    Ok(true)
}

#[cfg(not(windows))]
pub(super) fn ensure_thumbnail_provider() -> Result<bool, String> {
    Ok(false)
}

#[cfg(windows)]
fn notify_shell_associations_changed() {
    unsafe {
        windows::Win32::UI::Shell::SHChangeNotify(
            windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED,
            windows::Win32::UI::Shell::SHCNF_IDLIST,
            None,
            None,
        );
    }
}

#[cfg(windows)]
use crate::i18n::{tfmt, tr};
use windows::Win32::Foundation::ERROR_SUCCESS;
#[cfg(windows)]
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_NONE,
    REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
#[cfg(windows)]
use windows::core::PCWSTR;

#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn set_string(root: HKEY, path: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    if get_string(root, path, name).as_deref() == Some(value) {
        return Ok(());
    }
    let path_w = wide(path);
    let name_w = name.map(wide);
    let mut key = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR::from_raw(path_w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE | KEY_READ,
            None,
            &mut key,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(tfmt(
            "无法创建关联注册表项 {path}：{status}",
            &[("path", &path), ("status", &format!("{status:?}"))],
        ));
    }
    let data = wide(value);
    let bytes = unsafe {
        std::slice::from_raw_parts(
            data.as_ptr().cast::<u8>(),
            std::mem::size_of_val(data.as_slice()),
        )
    };
    let result = unsafe {
        RegSetValueExW(
            key,
            name_w
                .as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR::from_raw(name.as_ptr())),
            None,
            REG_SZ,
            Some(bytes),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(tfmt(
            "无法写入关联值 {path}：{result}",
            &[("path", &path), ("result", &format!("{result:?}"))],
        ))
    }
}

/// Remove a stale verb override from a key STILL owns. Missing values are the
/// desired state, so they are not an error.
#[cfg(windows)]
fn delete_value_if_present(root: HKEY, path: &str, name: &str) {
    let path_w = wide(path);
    let name_w = wide(name);
    let mut key = HKEY::default();
    let opened = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR::from_raw(path_w.as_ptr()),
            None,
            KEY_WRITE,
            &mut key,
        )
    };
    if opened == ERROR_SUCCESS {
        let _ = unsafe { RegDeleteValueW(key, PCWSTR::from_raw(name_w.as_ptr())) };
        let _ = unsafe { RegCloseKey(key) };
    }
}

#[cfg(windows)]
fn set_none(root: HKEY, path: &str, name: &str) -> Result<(), String> {
    let path_w = wide(path);
    let name_w = wide(name);
    let mut key = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR::from_raw(path_w.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE | KEY_READ,
            None,
            &mut key,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(tfmt(
            "无法创建关联标记 {path}：{status}",
            &[("path", &path), ("status", &format!("{status:?}"))],
        ));
    }
    let result =
        unsafe { RegSetValueExW(key, PCWSTR::from_raw(name_w.as_ptr()), None, REG_NONE, None) };
    let _ = unsafe { RegCloseKey(key) };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(tfmt(
            "无法写入关联标记 {path}：{result}",
            &[("path", &path), ("result", &format!("{result:?}"))],
        ))
    }
}

#[cfg(windows)]
fn get_string(root: HKEY, path: &str, name: Option<&str>) -> Option<String> {
    let path_w = wide(path);
    let name_w = name.map(wide);
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR::from_raw(path_w.as_ptr()),
            name_w
                .as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR::from_raw(name.as_ptr())),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || !(2..=128 * 1024).contains(&size) {
        return None;
    }
    let mut bytes = vec![0u8; size as usize];
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR::from_raw(path_w.as_ptr()),
            name_w
                .as_ref()
                .map_or(PCWSTR::null(), |name| PCWSTR::from_raw(name.as_ptr())),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_extensions_are_unique_and_cover_core_viewer_formats() {
        let unique: std::collections::HashSet<_> = EXTENSIONS.into_iter().collect();
        assert_eq!(unique.len(), EXTENSIONS.len());
        for required in [".jpg", ".jpeg", ".png", ".webp", ".gif", ".avif", ".heic"] {
            assert!(unique.contains(required));
        }
        assert!(
            EXTENSIONS
                .iter()
                .all(|extension| extension.starts_with('.'))
        );
    }

    #[test]
    fn open_command_quotes_executable_and_document_placeholder() {
        assert_eq!(
            command_for(r"C:\Program Files\STILL\still.exe"),
            r#""C:\Program Files\STILL\still.exe" "%1""#
        );
        assert_eq!(icon_for(r"C:\STILL\still.exe"), r#""C:\STILL\still.exe",0"#);
    }

    #[test]
    fn status_labels_distinguish_registration_and_complete_defaults() {
        let partial = AssociationStatus {
            registered: true,
            points_to_current_executable: true,
            default_count: 2,
            total: 16,
        };
        assert!(partial.ready());
        assert!(!partial.all_default());
        let complete = AssociationStatus {
            default_count: 16,
            ..partial
        };
        assert!(complete.all_default());
        assert!(!AssociationStatus::default().ready());
    }

    #[test]
    fn known_third_party_prog_ids_are_named_for_guard_notices() {
        assert_eq!(culprit_label("KWPS.Picture"), "WPS");
        assert_eq!(culprit_label("BaiduNetdisk.jpg"), "百度网盘");
        assert_eq!(culprit_label("Quark.Image"), "夸克");
        assert_eq!(culprit_label("2345Pic.jpg"), "2345看图王");
        assert_eq!(culprit_label("Other.Viewer"), "Other.Viewer");
    }

    #[test]
    fn browser_shared_svg_is_not_claimed_for_automatic_takeover() {
        assert!(!association_owned(".svg"));
        for extension in EXTENSIONS {
            if extension != ".svg" {
                assert!(association_owned(extension), "{extension}");
            }
        }
    }

    #[test]
    fn legacy_userchoice_branch_covers_windows_10_but_not_24h2_plus() {
        assert!(legacy_userchoice_build(10240)); // Windows 10 1507
        assert!(legacy_userchoice_build(19045)); // Windows 10 22H2
        assert!(legacy_userchoice_build(22631)); // Windows 11 23H2
        assert!(!legacy_userchoice_build(7601)); // Windows 7: classic HKCU Classes only
        assert!(!legacy_userchoice_build(26100)); // Windows 11 24H2
        assert!(!legacy_userchoice_build(26340)); // verified development host
    }

    #[cfg(windows)]
    #[test]
    fn rejected_choice_suppression_is_shared_between_writer_and_reader() {
        // Regression: each function once had its own local OnceLock, so the
        // guard never saw what mark_unrestorable wrote and retried every tick.
        let extension = ".still-guard-shared-suppression-test";
        let prog_id = "STILL.Image.TestOnly";
        assert!(!is_suppressed(extension, prog_id));
        mark_unrestorable(extension, prog_id);
        assert!(is_suppressed(extension, prog_id));
        assert!(is_suppressed(
            &extension.to_ascii_uppercase(),
            &prog_id.to_ascii_lowercase()
        ));
    }
}
