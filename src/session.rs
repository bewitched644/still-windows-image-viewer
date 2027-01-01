//! Versioned local viewing session and favorite identities.
//!
//! Only paths, indices and window geometry live here. Source photographs are
//! never copied or modified. A damaged file always falls back to defaults.

use crate::i18n::{tfmt, tr};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

const SESSION_VERSION: &str = "1";
const FAVORITES_VERSION: &str = "1";
const SESSION_NAME: &str = "session-v1.txt";
const FAVORITES_NAME: &str = "favorites-v1.txt";
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
pub(super) const RECENT_LIMIT: usize = 12;
pub(super) const MIN_WINDOW_WIDTH: f32 = 720.0;
pub(super) const MIN_WINDOW_HEIGHT: f32 = 520.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WindowRect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl WindowRect {
    pub(super) fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 160.0
            && self.height >= 100.0
    }

    /// Keeps a restored window on an existing display. A window with less
    /// than a useful title strip visible is rejected rather than moved to a
    /// different monitor with guessed coordinates.
    pub(super) fn fit_to_displays(self, displays: &[WindowRect]) -> Option<WindowRect> {
        if !self.is_valid() {
            return None;
        }
        let mut best: Option<(f32, WindowRect)> = None;
        for display in displays
            .iter()
            .copied()
            .filter(|display| display.is_valid())
        {
            let right = self.x + self.width;
            let bottom = self.y + self.height;
            let visible_left = self.x.max(display.x);
            let visible_top = self.y.max(display.y);
            let visible_right = right.min(display.x + display.width);
            let visible_bottom = bottom.min(display.y + display.height);
            let visible_w = (visible_right - visible_left).max(0.0);
            let visible_h = (visible_bottom - visible_top).max(0.0);
            // Require a real piece of the title area on the same display.
            if visible_w < 160.0 || visible_h < 48.0 || self.y > display.y + display.height - 48.0 {
                continue;
            }
            let width = self
                .width
                .min(display.width)
                .max(MIN_WINDOW_WIDTH.min(display.width));
            let height = self
                .height
                .min(display.height)
                .max(MIN_WINDOW_HEIGHT.min(display.height));
            let max_x = display.x + display.width - 120.0_f32.min(width);
            let min_x = display.x - width + 120.0_f32.min(width);
            let min_y = display.y;
            let max_y = display.y + display.height - 48.0_f32.min(height);
            let fitted = WindowRect {
                x: self.x.clamp(min_x.max(display.x), max_x.max(display.x)),
                y: self.y.clamp(min_y, max_y.max(min_y)),
                width,
                height,
            };
            let area = visible_w * visible_h;
            if best.as_ref().is_none_or(|(best_area, _)| area > *best_area) {
                best = Some((area, fitted));
            }
        }
        best.map(|(_, rect)| rect)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SavedWindow {
    pub(super) rect: WindowRect,
    pub(super) maximized: bool,
}

impl SavedWindow {
    pub(super) fn restore_bounds(self, displays: &[WindowRect]) -> Option<(WindowRect, bool)> {
        self.rect
            .fit_to_displays(displays)
            .map(|rect| (rect, self.maximized))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct SessionData {
    pub(super) recent: Vec<PathBuf>,
    /// Viewer collection, including built-in asset paths.
    pub(super) viewer_paths: Vec<PathBuf>,
    pub(super) viewer_selected: Option<PathBuf>,
    /// True when the viewer had replaced the default six built-ins (for
    /// example after entering a photograph from an album).
    pub(super) viewer_exclusive: bool,
    pub(super) album_open: bool,
    pub(super) album_wall_page: usize,
    pub(super) album_curated: Option<usize>,
    pub(super) album_imported: Option<PathBuf>,
    pub(super) salon_page: usize,
    pub(super) window: Option<SavedWindow>,
}

impl SessionData {
    pub(super) fn record_recent(&mut self, path: &Path) {
        let key = path_key(path);
        self.recent.retain(|entry| path_key(entry) != key);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(RECENT_LIMIT);
    }

    pub(super) fn recent_available(&self) -> usize {
        self.recent.iter().filter(|path| path.is_file()).count()
    }

    pub(super) fn clear_recent(&mut self) {
        self.recent.clear();
    }
}

/// Stable identity for favorites: absolute, canonical when the file exists,
/// normalized separators and case on Windows. The display spelling is kept
/// separately so a missing favorite can still be reported at its old path.
pub(super) fn path_key(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let resolved =
        std::fs::canonicalize(&absolute).unwrap_or_else(|_| lexical_normalize(&absolute));
    let text = resolved.to_string_lossy().replace('/', "\\");
    let text = if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
        rest.to_owned()
    } else {
        text
    };
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                output.pop();
            }
            other => output.push(other.as_os_str()),
        }
    }
    output
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FavoritesStore {
    entries: Vec<PathBuf>,
}

impl FavoritesStore {
    pub(super) fn contains(&self, path: &Path) -> bool {
        let key = path_key(path);
        self.entries.iter().any(|entry| path_key(entry) == key)
    }

    pub(super) fn set(&mut self, path: &Path, favorite: bool) {
        let key = path_key(path);
        self.entries.retain(|entry| path_key(entry) != key);
        if favorite {
            // Most recently chosen first; this is also the presentation order.
            self.entries.insert(0, path.to_path_buf());
        }
    }

    pub(super) fn entries(&self) -> &[PathBuf] {
        &self.entries
    }

    pub(super) fn available_count(&self) -> usize {
        self.entries.iter().filter(|path| path.is_file()).count()
    }

    pub(super) fn missing_count(&self) -> usize {
        self.entries.len().saturating_sub(self.available_count())
    }

    pub(super) fn retain_existing(&mut self) {
        self.entries.retain(|path| path.is_file());
    }
}

fn config_base() -> Result<PathBuf, String> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .ok_or_else(|| tr("找不到可写配置目录").to_owned())?;
    Ok(base.join("STILL"))
}

fn read_bounded(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() > MAX_CONFIG_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| tr("会话文件没有父目录").to_owned())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| tfmt("无法创建会话目录：{error}", &[("error", &error)]))?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let result = (|| -> Result<(), String> {
        use std::io::Write;
        let file = std::fs::File::create(&temporary)
            .map_err(|error| tfmt("无法创建会话临时文件：{error}", &[("error", &error)]))?;
        let mut writer = std::io::BufWriter::new(file);
        writer
            .write_all(text.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|error| tfmt("写入会话失败：{error}", &[("error", &error)]))?;
        drop(writer);
        std::fs::rename(&temporary, path)
            .map_err(|error| tfmt("提交会话失败：{error}", &[("error", &error)]))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn encode_path(path: &Path) -> Option<String> {
    let bytes = path.to_str()?.as_bytes();
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Some(output)
}

fn decode_path(value: &str) -> Option<PathBuf> {
    if !value.len().is_multiple_of(2) || value.len() > 64 * 1024 {
        return None;
    }
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    let (pairs, _) = bytes.as_chunks::<2>();
    for pair in pairs {
        let nibble = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        };
        decoded.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    let text = String::from_utf8(decoded).ok()?;
    (!text.is_empty()).then(|| PathBuf::from(text))
}

pub(super) fn serialize_session(session: &SessionData) -> String {
    let mut output = String::from("version=1\n");
    for path in &session.recent {
        if let Some(encoded) = encode_path(path) {
            output.push_str("recent=");
            output.push_str(&encoded);
            output.push('\n');
        }
    }
    for path in &session.viewer_paths {
        if let Some(encoded) = encode_path(path) {
            output.push_str("viewer=");
            output.push_str(&encoded);
            output.push('\n');
        }
    }
    if let Some(encoded) = session.viewer_selected.as_deref().and_then(encode_path) {
        output.push_str("selected=");
        output.push_str(&encoded);
        output.push('\n');
    }
    output.push_str(&format!(
        "viewer_exclusive={}\nalbum_open={}\nalbum_wall_page={}\nsalon_page={}\n",
        session.viewer_exclusive, session.album_open, session.album_wall_page, session.salon_page
    ));
    if let Some(index) = session.album_curated {
        output.push_str(&format!("album_curated={index}\n"));
    }
    if let Some(encoded) = session.album_imported.as_deref().and_then(encode_path) {
        output.push_str("album_imported=");
        output.push_str(&encoded);
        output.push('\n');
    }
    if let Some(window) = session.window {
        output.push_str(&format!(
            "window_x={}\nwindow_y={}\nwindow_width={}\nwindow_height={}\nwindow_maximized={}\n",
            quantize(window.rect.x),
            quantize(window.rect.y),
            quantize(window.rect.width),
            quantize(window.rect.height),
            window.maximized
        ));
    }
    output
}

fn quantize(value: f32) -> String {
    format!("{:.3}", value.clamp(-1_000_000.0, 1_000_000.0))
}

pub(super) fn parse_session(text: &str) -> Option<SessionData> {
    let mut session = SessionData::default();
    let mut version_ok = false;
    let mut window_values = [None; 4];
    let mut window_maximized = false;
    let mut recent_keys = HashSet::new();
    let mut viewer_keys = HashSet::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "version" => version_ok = value == SESSION_VERSION,
            "recent" => {
                if session.recent.len() < RECENT_LIMIT
                    && let Some(path) = decode_path(value)
                    && recent_keys.insert(path_key(&path))
                {
                    session.recent.push(path);
                }
            }
            "viewer" => {
                if session.viewer_paths.len() < 4096
                    && let Some(path) = decode_path(value)
                    && viewer_keys.insert(path_key(&path))
                {
                    session.viewer_paths.push(path);
                }
            }
            "selected" => session.viewer_selected = decode_path(value),
            "viewer_exclusive" => session.viewer_exclusive = value == "true",
            "album_open" => session.album_open = value == "true",
            "album_wall_page" => {
                session.album_wall_page = value
                    .parse()
                    .ok()
                    .filter(|page| *page < 100_000)
                    .unwrap_or(0);
            }
            "salon_page" => {
                session.salon_page = value
                    .parse()
                    .ok()
                    .filter(|page| *page < 100_000)
                    .unwrap_or(0);
            }
            "album_curated" => {
                session.album_curated = value.parse().ok().filter(|index| *index < 64);
            }
            "album_imported" => session.album_imported = decode_path(value),
            "window_x" => window_values[0] = value.parse::<f32>().ok(),
            "window_y" => window_values[1] = value.parse::<f32>().ok(),
            "window_width" => window_values[2] = value.parse::<f32>().ok(),
            "window_height" => window_values[3] = value.parse::<f32>().ok(),
            "window_maximized" => window_maximized = value == "true",
            _ => {}
        }
    }
    if !version_ok {
        return None;
    }
    if let [Some(x), Some(y), Some(width), Some(height)] = window_values {
        let rect = WindowRect {
            x,
            y,
            width,
            height,
        };
        if rect.is_valid() {
            session.window = Some(SavedWindow {
                rect,
                maximized: window_maximized,
            });
        }
    }
    Some(session)
}

pub(super) fn load_session() -> SessionData {
    config_base()
        .ok()
        .and_then(|base| read_bounded(&base.join(SESSION_NAME)))
        .and_then(|text| parse_session(&text))
        .unwrap_or_default()
}

pub(super) fn save_session(session: &SessionData) -> Result<(), String> {
    let base = config_base()?;
    write_atomic(&base.join(SESSION_NAME), &serialize_session(session))
}

pub(super) fn serialize_favorites(store: &FavoritesStore) -> String {
    let mut output = String::from("version=1\n");
    for path in store.entries() {
        if let Some(encoded) = encode_path(path) {
            output.push_str("favorite=");
            output.push_str(&encoded);
            output.push('\n');
        }
    }
    output
}

pub(super) fn parse_favorites(text: &str) -> Option<FavoritesStore> {
    let mut store = FavoritesStore::default();
    let mut version_ok = false;
    let mut keys = HashSet::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "version" => version_ok = value.trim() == FAVORITES_VERSION,
            "favorite" if store.entries.len() < 100_000 => {
                if let Some(path) = decode_path(value.trim())
                    && keys.insert(path_key(&path))
                {
                    store.entries.push(path);
                }
            }
            _ => {}
        }
    }
    version_ok.then_some(store)
}

pub(super) fn load_favorites() -> FavoritesStore {
    config_base()
        .ok()
        .and_then(|base| read_bounded(&base.join(FAVORITES_NAME)))
        .and_then(|text| parse_favorites(&text))
        .unwrap_or_default()
}

pub(super) fn save_favorites(store: &FavoritesStore) -> Result<(), String> {
    let base = config_base()?;
    write_atomic(&base.join(FAVORITES_NAME), &serialize_favorites(store))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(label: &str, contents: &[u8]) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "still-session-test-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::fs::write(&root, contents).unwrap();
        root
    }

    #[test]
    fn session_round_trip_preserves_unicode_paths_and_geometry() {
        let dir =
            std::env::temp_dir().join(format!("still-session-roundtrip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let photo = dir.join("晨光 & 海.jpg");
        std::fs::write(&photo, b"x").unwrap();
        let mut session = SessionData::default();
        session.record_recent(&photo);
        session.record_recent(&photo);
        session.viewer_paths = vec![photo.clone()];
        session.viewer_selected = Some(photo.clone());
        session.album_open = true;
        session.album_wall_page = 2;
        session.album_curated = Some(1);
        session.salon_page = 3;
        session.window = Some(SavedWindow {
            rect: WindowRect {
                x: -1200.5,
                y: 48.0,
                width: 1440.0,
                height: 900.0,
            },
            maximized: true,
        });
        let restored = parse_session(&serialize_session(&session)).unwrap();
        assert_eq!(restored.recent, vec![photo.clone()]);
        assert_eq!(restored.viewer_paths, vec![photo.clone()]);
        assert_eq!(restored.viewer_selected, Some(photo));
        assert_eq!(restored.album_wall_page, 2);
        assert_eq!(restored.album_curated, Some(1));
        assert_eq!(restored.salon_page, 3);
        assert_eq!(restored.window, session.window);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_or_future_session_never_crashes_or_invents_paths() {
        assert_eq!(parse_session("version=9\nviewer=zz"), None);
        let text = "version=1\nviewer=not-hex\nrecent=00ff\nwindow_x=NaN\nwindow_y=0\nwindow_width=100\nwindow_height=100\n";
        let parsed = parse_session(text).unwrap();
        assert!(parsed.recent.is_empty());
        assert!(parsed.window.is_none());
    }

    #[test]
    fn favorites_survive_restart_and_missing_entries_remain_stable() {
        let first = temp_file("favorite-a", b"a");
        let second = temp_file("favorite-b", b"b");
        let mut store = FavoritesStore::default();
        store.set(&first, true);
        store.set(&second, true);
        store.set(&first, true);
        assert_eq!(store.entries().len(), 2);
        std::fs::remove_file(&second).unwrap();
        let restored = parse_favorites(&serialize_favorites(&store)).unwrap();
        assert!(restored.contains(&first));
        assert!(restored.contains(&second));
        assert_eq!(restored.available_count(), 1);
        assert_eq!(restored.missing_count(), 1);
        store.set(&first, false);
        assert!(!store.contains(&first));
        let _ = std::fs::remove_file(first);
    }

    #[test]
    fn geometry_is_kept_on_its_monitor_and_offscreen_windows_fall_back() {
        let displays = [
            WindowRect {
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1040.0,
            },
            WindowRect {
                x: 1920.0,
                y: 0.0,
                width: 2560.0,
                height: 1400.0,
            },
        ];
        let saved = WindowRect {
            x: 2200.0,
            y: 120.0,
            width: 1600.0,
            height: 1000.0,
        };
        assert_eq!(saved.fit_to_displays(&displays), Some(saved));
        let gone = WindowRect {
            x: 5200.0,
            y: 120.0,
            width: 1600.0,
            height: 1000.0,
        };
        assert_eq!(gone.fit_to_displays(&displays), None);
        let partly_offscreen = WindowRect {
            x: 2450.0,
            y: 80.0,
            width: 1800.0,
            height: 1100.0,
        };
        let fitted = partly_offscreen.fit_to_displays(&displays).unwrap();
        assert!(fitted.x >= 1920.0);
        assert!(fitted.x + fitted.width <= 4480.0 + 0.01);
        assert!(fitted.y >= 0.0);
    }
}
