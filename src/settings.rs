use gpui::{AnyElement, Context, Entity, Subscription, Window, prelude::*};
use gpui_kit::component::slider::{SliderEvent, SliderState};

use super::{DEFAULT_WALL_BRIGHTNESS, StillApp, trace};
use crate::export::ExportFormat;
use crate::i18n::{Language, set_language, tr};
use crate::wall::{
    DEFAULT_WALL_GLASS, DEFAULT_WALL_NOISE, DEFAULT_WALL_SATURATION, WALL_GLASS_MAX,
    WALL_GLASS_MIN, WALL_NOISE_MAX, WALL_NOISE_MIN, WALL_SATURATION_MAX, WALL_SATURATION_MIN,
};

mod d2;

/// Both trays derive their thumbnail height from the canonical 71:48 frame.
/// The lower bound keeps the hit target recognisable. The upper bound is set
/// by the 88px attached minimal rail: at 92px the selected indicator still
/// clears the rail bottom; a 96px tile pushes it outside the visible acrylic.
pub(super) const TRAY_THUMBNAIL_MIN_PX: u16 = 44;
pub(super) const TRAY_THUMBNAIL_MAX_PX: u16 = 92;
pub(super) const TRAY_THUMBNAIL_DEFAULT_PX: u16 = 73;
/// The eight-pixel frame margin is four pixels per side around each thumb.
/// An eight-pixel image gap therefore keeps neighbouring hit targets and
/// hover rings from overlapping; larger values open a visible breathing gap.
pub(super) const TRAY_GAP_MIN_PX: u16 = 8;
pub(super) const TRAY_GAP_MAX_PX: u16 = 24;
pub(super) const TRAY_GAP_DEFAULT_PX: u16 = 12;

pub(super) fn canonical_tray_thumbnail_px(value: u16) -> u16 {
    value.clamp(TRAY_THUMBNAIL_MIN_PX, TRAY_THUMBNAIL_MAX_PX)
}

pub(super) fn canonical_tray_gap_px(value: u16) -> u16 {
    value.clamp(TRAY_GAP_MIN_PX, TRAY_GAP_MAX_PX)
}

/// The transport ratio is baked into the 142×96 RGBA thumbnail texture.
pub(super) fn tray_thumbnail_height(width_px: f32) -> f32 {
    width_px * 48.0 / 71.0
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SettingsSection {
    Appearance,
    View,
    Ai,
    Tray,
    System,
    Output,
    About,
}

impl SettingsSection {
    const ALL: [(Self, &'static str, &'static str); 7] = [
        (Self::Appearance, "01", "展陈与外观"),
        (Self::View, "02", "看图体验"),
        (Self::Ai, "03", "AI 旁白"),
        (Self::Tray, "04", "缩略图托盘"),
        (Self::System, "05", "系统与存储"),
        (Self::Output, "06", "导出与分享"),
        (Self::About, "07", "关于"),
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::View => "view",
            Self::Ai => "ai",
            Self::Tray => "tray",
            Self::System => "system",
            Self::Output => "output",
            Self::About => "about",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ViewPreferences {
    pub(super) appearance: AppearanceMode,
    /// Interface language; Chinese is the default and applies before first paint.
    pub(super) language: Language,
    /// Minimal mode: hide the floating photo's top controls after inactivity.
    pub(super) minimal_auto_hide_top: bool,
    /// Seconds the top controls remain visible before auto-hide (1/2/3/5).
    pub(super) minimal_top_hide_delay_secs: u32,
    pub(super) dynamic_color: bool,
    pub(super) ambient_flow: bool,
    pub(super) wall_brightness: f32,
    pub(super) wall_saturation: f32,
    pub(super) wall_noise: f32,
    pub(super) wall_glass: f32,
    pub(super) show_image_info: bool,
    /// Restrict viewer navigation and the thumbnail rail to favorites.
    pub(super) favorites_only: bool,
    /// 3, 5 or 10 seconds; validated again on load.
    pub(super) slideshow_interval_secs: u32,
    /// One-shot is the default. Wrapping to the first slide is explicit.
    pub(super) slideshow_loop: bool,
    pub(super) show_histogram: bool,
    pub(super) tray_show_intro: bool,
    pub(super) tray_show_controls: bool,
    pub(super) tray_favorite_markers: bool,
    pub(super) tray_thumbnail_width_px: u16,
    pub(super) tray_thumbnail_gap_px: u16,
    pub(super) tray_subject_aware_crop: bool,
    pub(super) tray_auto_center: bool,
    pub(super) tray_show_prev_next: bool,
    pub(super) export_format: ExportFormat,
    pub(super) export_quality: u8,
    pub(super) export_max_edge: u32,
    pub(super) export_batch: bool,
    pub(super) export_include_view_transform: bool,
}

impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            appearance: AppearanceMode::Exhibition,
            language: Language::ZhCn,
            minimal_auto_hide_top: true,
            minimal_top_hide_delay_secs: 2,
            dynamic_color: true,
            ambient_flow: true,
            wall_brightness: DEFAULT_WALL_BRIGHTNESS,
            wall_saturation: DEFAULT_WALL_SATURATION,
            wall_noise: DEFAULT_WALL_NOISE,
            wall_glass: DEFAULT_WALL_GLASS,
            show_image_info: true,
            favorites_only: false,
            slideshow_interval_secs: 5,
            slideshow_loop: false,
            show_histogram: true,
            tray_show_intro: true,
            tray_show_controls: true,
            tray_favorite_markers: true,
            tray_thumbnail_width_px: TRAY_THUMBNAIL_DEFAULT_PX,
            tray_thumbnail_gap_px: TRAY_GAP_DEFAULT_PX,
            tray_subject_aware_crop: true,
            tray_auto_center: true,
            tray_show_prev_next: true,
            export_format: ExportFormat::Jpeg,
            export_quality: 85,
            export_max_edge: 0,
            export_batch: false,
            export_include_view_transform: true,
        }
    }
}

impl ViewPreferences {
    /// Restore only the eight implemented tray preferences. Other chapters
    /// (appearance, minimal disclosure, export, etc.) stay untouched.
    pub(super) fn reset_tray_defaults(&mut self) {
        self.tray_show_intro = true;
        self.tray_show_controls = true;
        self.tray_favorite_markers = true;
        self.tray_thumbnail_width_px = TRAY_THUMBNAIL_DEFAULT_PX;
        self.tray_thumbnail_gap_px = TRAY_GAP_DEFAULT_PX;
        self.tray_subject_aware_crop = true;
        self.tray_auto_center = true;
        self.tray_show_prev_next = true;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AppearanceMode {
    Exhibition,
    Minimal,
}

impl AppearanceMode {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Exhibition => "exhibition",
            Self::Minimal => "minimal",
        }
    }
}

const SETTINGS_VERSION: &str = "1";

fn settings_path() -> Result<std::path::PathBuf, String> {
    let base = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .ok_or_else(|| tr("找不到可写配置目录").to_owned())?;
    Ok(base.join("STILL").join("settings-v1.txt"))
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn parse_preferences(text: &str) -> Option<ViewPreferences> {
    let mut prefs = ViewPreferences::default();
    let mut version_ok = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "version" => version_ok = value == SETTINGS_VERSION,
            "appearance" => {
                prefs.appearance = match value {
                    "exhibition" => AppearanceMode::Exhibition,
                    "minimal" => AppearanceMode::Minimal,
                    _ => prefs.appearance,
                }
            }
            "language" => {
                if let Some(language) = Language::from_key(value) {
                    prefs.language = language;
                }
            }
            "minimal_auto_hide_top" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.minimal_auto_hide_top = flag;
                }
            }
            "minimal_top_hide_delay" => {
                if let Ok(seconds) = value.parse::<u32>()
                    && matches!(seconds, 1 | 2 | 3 | 5)
                {
                    prefs.minimal_top_hide_delay_secs = seconds;
                }
            }
            "dynamic_color" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.dynamic_color = flag;
                }
            }
            "ambient_flow" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.ambient_flow = flag;
                }
            }
            "show_image_info" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.show_image_info = flag;
                }
            }
            "favorites_only" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.favorites_only = flag;
                }
            }
            "slideshow_interval" => {
                if let Ok(seconds) = value.parse::<u32>()
                    && matches!(seconds, 3 | 5 | 10)
                {
                    prefs.slideshow_interval_secs = seconds;
                }
            }
            "slideshow_loop" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.slideshow_loop = flag;
                }
            }
            "show_histogram" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.show_histogram = flag;
                }
            }
            "tray_show_intro" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.tray_show_intro = flag;
                }
            }
            "tray_show_controls" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.tray_show_controls = flag;
                }
            }
            "tray_favorite_markers" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.tray_favorite_markers = flag;
                }
            }
            "tray_thumbnail_width" => {
                if let Ok(width) = value.parse::<u16>()
                    && (TRAY_THUMBNAIL_MIN_PX..=TRAY_THUMBNAIL_MAX_PX).contains(&width)
                {
                    prefs.tray_thumbnail_width_px = width;
                }
            }
            "tray_thumbnail_gap" => {
                if let Ok(gap) = value.parse::<u16>()
                    && (TRAY_GAP_MIN_PX..=TRAY_GAP_MAX_PX).contains(&gap)
                {
                    prefs.tray_thumbnail_gap_px = gap;
                }
            }
            "tray_subject_aware_crop" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.tray_subject_aware_crop = flag;
                }
            }
            "tray_auto_center" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.tray_auto_center = flag;
                }
            }
            "tray_show_prev_next" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.tray_show_prev_next = flag;
                }
            }
            "export_format" => {
                prefs.export_format = match value {
                    "jpeg" => ExportFormat::Jpeg,
                    "webp" => ExportFormat::WebP,
                    "png" => ExportFormat::Png,
                    _ => prefs.export_format,
                };
            }
            "export_quality" => {
                if let Ok(quality) = value.parse::<u8>()
                    && (1..=100).contains(&quality)
                {
                    prefs.export_quality = quality;
                }
            }
            "export_max_edge" => {
                if let Ok(edge) = value.parse::<u32>()
                    && matches!(edge, 0 | 1280 | 1920 | 2560 | 4096)
                {
                    prefs.export_max_edge = edge;
                }
            }
            "export_batch" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.export_batch = flag;
                }
            }
            "export_include_view_transform" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.export_include_view_transform = flag;
                }
            }
            "wall_brightness" => {
                if let Ok(raw) = value.parse::<f32>()
                    && raw.is_finite()
                {
                    prefs.wall_brightness = raw.clamp(0.28, 0.78);
                }
            }
            "wall_saturation" => {
                if let Ok(raw) = value.parse::<f32>()
                    && raw.is_finite()
                {
                    prefs.wall_saturation = raw.clamp(WALL_SATURATION_MIN, WALL_SATURATION_MAX);
                }
            }
            "wall_noise" => {
                if let Ok(raw) = value.parse::<f32>()
                    && raw.is_finite()
                {
                    prefs.wall_noise = raw.clamp(WALL_NOISE_MIN, WALL_NOISE_MAX);
                }
            }
            "wall_glass" => {
                if let Ok(raw) = value.parse::<f32>()
                    && raw.is_finite()
                {
                    prefs.wall_glass = raw.clamp(WALL_GLASS_MIN, WALL_GLASS_MAX);
                }
            }
            _ => {}
        }
    }
    version_ok.then_some(prefs)
}

fn serialize_preferences(prefs: &ViewPreferences) -> String {
    format!(
        "version={SETTINGS_VERSION}\nappearance={}\nlanguage={}\nminimal_auto_hide_top={}\nminimal_top_hide_delay={}\ndynamic_color={}\nambient_flow={}\nshow_image_info={}\nshow_histogram={}\nfavorites_only={}\nslideshow_interval={}\nslideshow_loop={}\ntray_show_intro={}\ntray_show_controls={}\ntray_favorite_markers={}\ntray_thumbnail_width={}\ntray_thumbnail_gap={}\ntray_subject_aware_crop={}\ntray_auto_center={}\ntray_show_prev_next={}\nexport_format={}\nexport_quality={}\nexport_max_edge={}\nexport_batch={}\nexport_include_view_transform={}\nwall_brightness={:.4}\nwall_saturation={:.4}\nwall_noise={:.4}\nwall_glass={:.4}\n",
        prefs.appearance.key(),
        prefs.language.key(),
        prefs.minimal_auto_hide_top,
        prefs.minimal_top_hide_delay_secs,
        prefs.dynamic_color,
        prefs.ambient_flow,
        prefs.show_image_info,
        prefs.show_histogram,
        prefs.favorites_only,
        prefs.slideshow_interval_secs,
        prefs.slideshow_loop,
        prefs.tray_show_intro,
        prefs.tray_show_controls,
        prefs.tray_favorite_markers,
        prefs.tray_thumbnail_width_px,
        prefs.tray_thumbnail_gap_px,
        prefs.tray_subject_aware_crop,
        prefs.tray_auto_center,
        prefs.tray_show_prev_next,
        prefs.export_format.key(),
        prefs.export_quality,
        prefs.export_max_edge,
        prefs.export_batch,
        prefs.export_include_view_transform,
        prefs.wall_brightness,
        prefs.wall_saturation,
        prefs.wall_noise,
        prefs.wall_glass,
    )
}

fn load_preferences() -> Option<ViewPreferences> {
    let text = std::fs::read_to_string(settings_path().ok()?).ok()?;
    parse_preferences(&text)
}

/// Reads the persisted committed wall brightness without touching GPUI state.
/// Startup uses it so the first photo's background decode can render its wall
/// environment at the final brightness exactly once.
pub(super) fn load_committed_brightness() -> f32 {
    load_preferences().map_or(DEFAULT_WALL_BRIGHTNESS, |prefs| prefs.wall_brightness)
}

pub(super) struct SettingsUi {
    pub(super) section: SettingsSection,
    pub(super) committed: ViewPreferences,
    pub(super) draft: ViewPreferences,
    brightness_slider: Entity<SliderState>,
    wall_saturation_slider: Entity<SliderState>,
    wall_noise_slider: Entity<SliderState>,
    wall_glass_slider: Entity<SliderState>,
    tray_thumbnail_slider: Entity<SliderState>,
    tray_gap_slider: Entity<SliderState>,
    _brightness_subscription: Option<Subscription>,
}

impl SettingsUi {
    pub(super) fn new(cx: &mut Context<StillApp>) -> Self {
        let brightness_slider = cx.new(|_| {
            SliderState::new()
                .min(28.0)
                .max(78.0)
                .step(1.0)
                .default_value(DEFAULT_WALL_BRIGHTNESS * 100.0)
        });
        let wall_saturation_slider = cx.new(|_| {
            SliderState::new()
                .min(WALL_SATURATION_MIN * 100.0)
                .max(WALL_SATURATION_MAX * 100.0)
                .step(1.0)
                .default_value(DEFAULT_WALL_SATURATION * 100.0)
        });
        let wall_noise_slider = cx.new(|_| {
            SliderState::new()
                .min(WALL_NOISE_MIN * 100.0)
                .max(WALL_NOISE_MAX * 100.0)
                .step(1.0)
                .default_value(DEFAULT_WALL_NOISE * 100.0)
        });
        let wall_glass_slider = cx.new(|_| {
            SliderState::new()
                .min(WALL_GLASS_MIN * 100.0)
                .max(WALL_GLASS_MAX * 100.0)
                .step(1.0)
                .default_value(DEFAULT_WALL_GLASS * 100.0)
        });
        let tray_thumbnail_slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(TRAY_THUMBNAIL_MIN_PX))
                .max(f32::from(TRAY_THUMBNAIL_MAX_PX))
                .step(1.0)
                .default_value(f32::from(TRAY_THUMBNAIL_DEFAULT_PX))
        });
        let tray_gap_slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(TRAY_GAP_MIN_PX))
                .max(f32::from(TRAY_GAP_MAX_PX))
                .step(1.0)
                .default_value(f32::from(TRAY_GAP_DEFAULT_PX))
        });
        let loaded = load_preferences();
        let found = loaded.is_some();
        let committed = loaded.unwrap_or_default();
        // 语言必须在首帧渲染前生效：首次渲染的界面文案直接读取全局语言。
        set_language(committed.language);
        trace(&format!(
            "settings_loaded found={} appearance={} language={} minimal_auto_hide_top={} minimal_top_hide_delay={} dynamic_color={} ambient_flow={} wall_brightness={:.2} show_image_info={}",
            found,
            committed.appearance.key(),
            committed.language.key(),
            committed.minimal_auto_hide_top,
            committed.minimal_top_hide_delay_secs,
            committed.dynamic_color,
            committed.ambient_flow,
            committed.wall_brightness,
            committed.show_image_info,
        ));
        trace(&format!(
            "settings_loaded_tray show_intro={} show_controls={} favorite_markers={} thumbnail_width={} thumbnail_gap={} subject_aware_crop={} auto_center={} show_prev_next={}",
            committed.tray_show_intro,
            committed.tray_show_controls,
            committed.tray_favorite_markers,
            committed.tray_thumbnail_width_px,
            committed.tray_thumbnail_gap_px,
            committed.tray_subject_aware_crop,
            committed.tray_auto_center,
            committed.tray_show_prev_next,
        ));
        trace(&format!(
            "settings_loaded_material brightness={:.4} saturation={:.4} noise={:.4} glass={:.4}",
            committed.wall_brightness,
            committed.wall_saturation,
            committed.wall_noise,
            committed.wall_glass,
        ));
        Self {
            section: SettingsSection::Appearance,
            draft: committed.clone(),
            committed,
            brightness_slider,
            wall_saturation_slider,
            wall_noise_slider,
            wall_glass_slider,
            tray_thumbnail_slider,
            tray_gap_slider,
            _brightness_subscription: None,
        }
    }

    pub(super) fn save(&self) -> Result<(), String> {
        let path = settings_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, serialize_preferences(&self.committed))
            .map_err(|error| error.to_string())
    }

    pub(super) fn subscribe_brightness(&mut self, cx: &mut Context<StillApp>) -> Subscription {
        cx.subscribe(
            &self.brightness_slider,
            |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
                };
                let next = (value / 100.0).clamp(0.28, 0.78);
                if (this.settings.draft.wall_brightness - next).abs() > f32::EPSILON {
                    this.settings.draft.wall_brightness = next;
                    trace(&format!("settings_draft wall_brightness={next:.2}"));
                    cx.notify();
                }
            },
        )
    }

    /// Thumbnail geometry is edited only as a draft. The two native sliders
    /// write their rounded integer values here; the exhibition and minimal
    /// renderers each consume the committed value in their own layout module.
    pub(super) fn subscribe_tray_sliders(&self, cx: &mut Context<StillApp>) -> Vec<Subscription> {
        let thumbnail_changes = cx.subscribe(
            &self.tray_thumbnail_slider,
            |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
                };
                let next = canonical_tray_thumbnail_px(value.round() as u16);
                if this.settings.draft.tray_thumbnail_width_px != next {
                    this.settings.draft.tray_thumbnail_width_px = next;
                    trace(&format!("settings_draft tray_thumbnail_width={next}"));
                    cx.notify();
                }
            },
        );
        let gap_changes =
            cx.subscribe(&self.tray_gap_slider, |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
                };
                let next = canonical_tray_gap_px(value.round() as u16);
                if this.settings.draft.tray_thumbnail_gap_px != next {
                    this.settings.draft.tray_thumbnail_gap_px = next;
                    trace(&format!("settings_draft tray_thumbnail_gap={next}"));
                    cx.notify();
                }
            });
        let saturation_changes = cx.subscribe(
            &self.wall_saturation_slider,
            |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
                };
                let next = (value / 100.0).clamp(WALL_SATURATION_MIN, WALL_SATURATION_MAX);
                if (this.settings.draft.wall_saturation - next).abs() > f32::EPSILON {
                    this.settings.draft.wall_saturation = next;
                    trace(&format!("settings_draft wall_saturation={next:.2}"));
                    cx.notify();
                }
            },
        );
        let noise_changes = cx.subscribe(
            &self.wall_noise_slider,
            |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
                };
                let next = (value / 100.0).clamp(WALL_NOISE_MIN, WALL_NOISE_MAX);
                if (this.settings.draft.wall_noise - next).abs() > f32::EPSILON {
                    this.settings.draft.wall_noise = next;
                    trace(&format!("settings_draft wall_noise={next:.2}"));
                    cx.notify();
                }
            },
        );
        let glass_changes = cx.subscribe(
            &self.wall_glass_slider,
            |this, _, event: &SliderEvent, cx| {
                let value = match event {
                    SliderEvent::Change(value) | SliderEvent::Release(value) => value.end(),
                };
                let next = (value / 100.0).clamp(WALL_GLASS_MIN, WALL_GLASS_MAX);
                if (this.settings.draft.wall_glass - next).abs() > f32::EPSILON {
                    this.settings.draft.wall_glass = next;
                    trace(&format!("settings_draft wall_glass={next:.2}"));
                    cx.notify();
                }
            },
        );
        vec![
            thumbnail_changes,
            gap_changes,
            saturation_changes,
            noise_changes,
            glass_changes,
        ]
    }

    fn sync_slider(&mut self, window: &mut Window, cx: &mut Context<StillApp>) {
        let value = self.draft.wall_brightness * 100.0;
        self.brightness_slider.update(cx, |state, cx| {
            state.set_value(value, window, cx);
        });
        self.wall_saturation_slider.update(cx, |state, cx| {
            state.set_value(self.draft.wall_saturation * 100.0, window, cx);
        });
        self.wall_noise_slider.update(cx, |state, cx| {
            state.set_value(self.draft.wall_noise * 100.0, window, cx);
        });
        self.wall_glass_slider.update(cx, |state, cx| {
            state.set_value(self.draft.wall_glass * 100.0, window, cx);
        });
        let thumbnail_width = f32::from(self.draft.tray_thumbnail_width_px);
        self.tray_thumbnail_slider.update(cx, |state, cx| {
            state.set_value(thumbnail_width, window, cx);
        });
        let thumbnail_gap = f32::from(self.draft.tray_thumbnail_gap_px);
        self.tray_gap_slider.update(cx, |state, cx| {
            state.set_value(thumbnail_gap, window, cx);
        });
    }

    pub(super) fn open(&mut self, window: &mut Window, cx: &mut Context<StillApp>) {
        self.section = SettingsSection::Appearance;
        self.draft = self.committed.clone();
        self.sync_slider(window, cx);
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<StillApp>) {
        self.draft = self.committed.clone();
        self.sync_slider(window, cx);
    }

    pub(super) fn reset_defaults(&mut self, window: &mut Window, cx: &mut Context<StillApp>) {
        self.draft = ViewPreferences::default();
        self.sync_slider(window, cx);
    }

    pub(super) fn reset_tray_defaults(&mut self, window: &mut Window, cx: &mut Context<StillApp>) {
        self.draft.reset_tray_defaults();
        self.sync_slider(window, cx);
    }

    pub(super) fn commit(&mut self) {
        self.committed = self.draft.clone();
    }

    fn dirty(&self) -> bool {
        self.draft != self.committed
    }
}

impl StillApp {
    pub(super) fn render_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_settings_d2(window, cx)
    }
}

#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_corrupt_values_fall_back_safely() {
        let prefs = ViewPreferences {
            appearance: AppearanceMode::Minimal,
            language: Language::En,
            minimal_auto_hide_top: false,
            minimal_top_hide_delay_secs: 3,
            dynamic_color: false,
            ambient_flow: false,
            wall_brightness: 0.71,
            wall_saturation: 1.35,
            wall_noise: 0.57,
            wall_glass: 0.64,
            show_image_info: false,
            favorites_only: true,
            slideshow_interval_secs: 10,
            slideshow_loop: true,
            show_histogram: false,
            tray_show_intro: false,
            tray_show_controls: false,
            tray_favorite_markers: false,
            tray_thumbnail_width_px: 88,
            tray_thumbnail_gap_px: 18,
            tray_subject_aware_crop: false,
            tray_auto_center: false,
            tray_show_prev_next: false,
            export_format: ExportFormat::WebP,
            export_quality: 92,
            export_max_edge: 1920,
            export_batch: true,
            export_include_view_transform: false,
        };
        let encoded = serialize_preferences(&prefs);
        let decoded = parse_preferences(&encoded).expect("versioned preferences parse");
        assert_eq!(decoded, prefs);

        assert!(parse_preferences("version=9\nappearance=minimal").is_none());
        let fallback = parse_preferences(
            "version=1\nappearance=bogus\nlanguage=fr-fr\nminimal_auto_hide_top=maybe\nminimal_top_hide_delay=7\ndynamic_color=maybe\nshow_histogram=maybe\ntray_show_intro=maybe\ntray_show_controls=maybe\ntray_favorite_markers=maybe\ntray_thumbnail_width=93\ntray_thumbnail_gap=7\ntray_subject_aware_crop=maybe\ntray_auto_center=maybe\ntray_show_prev_next=maybe\nexport_format=gif\nexport_quality=999\nexport_max_edge=777\nexport_batch=maybe\nexport_include_view_transform=maybe\nwall_brightness=9\nwall_saturation=9\nwall_noise=maybe\nwall_glass=9\n",
        )
        .expect("known version");
        assert_eq!(fallback.appearance, AppearanceMode::Exhibition);
        assert_eq!(fallback.language, Language::ZhCn);
        assert!(fallback.minimal_auto_hide_top);
        assert_eq!(fallback.minimal_top_hide_delay_secs, 2);
        assert!(fallback.dynamic_color);
        assert!((fallback.wall_brightness - 0.78).abs() < f32::EPSILON);
        assert!((fallback.wall_saturation - WALL_SATURATION_MAX).abs() < f32::EPSILON);
        assert!((fallback.wall_noise - DEFAULT_WALL_NOISE).abs() < f32::EPSILON);
        assert!((fallback.wall_glass - WALL_GLASS_MAX).abs() < f32::EPSILON);
        assert!(!fallback.favorites_only);
        assert_eq!(fallback.slideshow_interval_secs, 5);
        assert!(!fallback.slideshow_loop);
        assert!(fallback.show_histogram);
        assert!(fallback.tray_show_intro);
        assert!(fallback.tray_show_controls);
        assert!(fallback.tray_favorite_markers);
        assert_eq!(fallback.tray_thumbnail_width_px, TRAY_THUMBNAIL_DEFAULT_PX);
        assert_eq!(fallback.tray_thumbnail_gap_px, TRAY_GAP_DEFAULT_PX);
        assert!(fallback.tray_subject_aware_crop);
        assert!(fallback.tray_auto_center);
        assert!(fallback.tray_show_prev_next);
        assert_eq!(fallback.export_format, ExportFormat::Jpeg);
        assert_eq!(fallback.export_quality, 85);
        assert_eq!(fallback.export_max_edge, 0);
        assert!(!fallback.export_batch);
        assert!(fallback.export_include_view_transform);
        assert!(!fallback.favorites_only);
        assert_eq!(fallback.slideshow_interval_secs, 5);
        assert!(!fallback.slideshow_loop);
    }

    #[test]
    fn tray_geometry_accepts_inclusive_limits_and_rejects_values_outside_them() {
        let lowest =
            parse_preferences("version=1\ntray_thumbnail_width=44\ntray_thumbnail_gap=8\n")
                .expect("versioned preferences");
        assert_eq!(lowest.tray_thumbnail_width_px, TRAY_THUMBNAIL_MIN_PX);
        assert_eq!(lowest.tray_thumbnail_gap_px, TRAY_GAP_MIN_PX);
        assert_eq!(canonical_tray_thumbnail_px(0), TRAY_THUMBNAIL_MIN_PX);

        let highest =
            parse_preferences("version=1\ntray_thumbnail_width=92\ntray_thumbnail_gap=24\n")
                .expect("versioned preferences");
        assert_eq!(highest.tray_thumbnail_width_px, TRAY_THUMBNAIL_MAX_PX);
        assert_eq!(highest.tray_thumbnail_gap_px, TRAY_GAP_MAX_PX);
        assert_eq!(canonical_tray_thumbnail_px(u16::MAX), TRAY_THUMBNAIL_MAX_PX);

        let rejected =
            parse_preferences("version=1\ntray_thumbnail_width=43\ntray_thumbnail_gap=25\n")
                .expect("versioned preferences");
        assert_eq!(rejected.tray_thumbnail_width_px, TRAY_THUMBNAIL_DEFAULT_PX);
        assert_eq!(rejected.tray_thumbnail_gap_px, TRAY_GAP_DEFAULT_PX);
    }

    #[test]
    fn tray_overrides_survive_reload_and_local_reset_only_restores_tray() {
        let mut customized = ViewPreferences {
            appearance: AppearanceMode::Minimal,
            dynamic_color: false,
            show_histogram: false,
            export_quality: 92,
            ..ViewPreferences::default()
        };
        customized.tray_show_intro = false;
        customized.tray_show_controls = false;
        customized.tray_favorite_markers = false;
        customized.tray_thumbnail_width_px = 88;
        customized.tray_thumbnail_gap_px = 20;
        customized.tray_subject_aware_crop = false;
        customized.tray_auto_center = false;
        customized.tray_show_prev_next = false;

        // Simulates closing and reopening the application from settings-v1.
        let reloaded = parse_preferences(&serialize_preferences(&customized)).unwrap();
        assert_eq!(reloaded, customized);
        assert!(!reloaded.tray_show_intro);
        assert!(!reloaded.tray_show_controls);
        assert!(!reloaded.tray_favorite_markers);
        assert_eq!(reloaded.tray_thumbnail_width_px, 88);
        assert_eq!(reloaded.tray_thumbnail_gap_px, 20);
        assert!(!reloaded.tray_subject_aware_crop);
        assert!(!reloaded.tray_auto_center);
        assert!(!reloaded.tray_show_prev_next);

        let mut reset = reloaded;
        reset.reset_tray_defaults();
        assert_eq!(reset.tray_thumbnail_width_px, TRAY_THUMBNAIL_DEFAULT_PX);
        assert_eq!(reset.tray_thumbnail_gap_px, TRAY_GAP_DEFAULT_PX);
        assert!(reset.tray_show_intro);
        assert!(reset.tray_show_controls);
        assert!(reset.tray_favorite_markers);
        assert!(reset.tray_subject_aware_crop);
        assert!(reset.tray_auto_center);
        assert!(reset.tray_show_prev_next);
        // Local tray reset must not act like the global Reset Defaults button.
        assert_eq!(reset.appearance, AppearanceMode::Minimal);
        assert!(!reset.dynamic_color);
        assert!(!reset.show_histogram);
        assert_eq!(reset.export_quality, 92);

        let after_restart = parse_preferences(&serialize_preferences(&reset)).unwrap();
        assert_eq!(after_restart, reset);
    }
}
