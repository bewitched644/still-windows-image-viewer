//! User-initiated copies: format, quality, size limit, batch, atomic output.

use crate::i18n::{tfmt, tr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, PathPromptOptions, SharedString,
    Window, div, prelude::*, px, rgb, rgba,
};

use crate::StillApp;
use crate::controls::{EXHIBITION_ACCENT, EXHIBITION_INK, NoticeTone, TITLEBAR_CONTROL_HOVER_FILL};
use crate::model::PhotoSpec;
use crate::orientation::ViewOrientation;
use crate::theme::{BRIGHT_IVORY, COOL_ACCENT, WARM_IVORY, with_alpha};
use crate::trace;

const PANEL_BG: u32 = 0x182024f7;
const MUTED: u32 = crate::theme::EXHIBITION_MUTED;
const LINE: u32 = 0x1ffffff2;
const DANGER: u32 = 0xffb4a4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ExportFormat {
    #[default]
    Jpeg,
    WebP,
    Png,
}

impl ExportFormat {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::WebP => "webp",
            Self::Png => "png",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Png => "PNG",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
            Self::Png => "png",
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Jpeg => tr("体积小，适合聊天与邮件分享"),
            Self::WebP => tr("有损压缩，透明通道保持无损"),
            Self::Png => tr("无损 RGBA，完整保留透明"),
        }
    }

    fn core(self) -> still_core::StillCoreExportFormat {
        match self {
            Self::Jpeg => still_core::StillCoreExportFormat::Jpeg,
            Self::WebP => still_core::StillCoreExportFormat::WebP,
            Self::Png => still_core::StillCoreExportFormat::Png,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ExportUi {
    pub(super) open: bool,
    pub(super) format: ExportFormat,
    pub(super) quality: u8,
    /// Zero means original image dimensions.
    pub(super) max_edge: u32,
    pub(super) batch: bool,
    pub(super) running: bool,
    pub(super) progress: Option<(usize, usize)>,
    pub(super) error: Option<String>,
}

impl Default for ExportUi {
    fn default() -> Self {
        Self {
            open: false,
            format: ExportFormat::Jpeg,
            quality: 85,
            max_edge: 0,
            batch: false,
            running: false,
            progress: None,
            error: None,
        }
    }
}

impl ExportUi {
    pub(super) fn from_preferences(prefs: &crate::settings::ViewPreferences) -> Self {
        Self {
            format: prefs.export_format,
            quality: prefs.export_quality,
            max_edge: prefs.export_max_edge,
            batch: prefs.export_batch,
            ..Self::default()
        }
    }
}

fn export_name(path: &Path, format: ExportFormat) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "still-photo".to_owned());
    format!("{stem}-still.{}", format.extension())
}

fn normalized_target(path: &Path, format: ExportFormat) -> PathBuf {
    let mut target = path.to_path_buf();
    let correct_extension = target.extension().is_some_and(|extension| {
        extension
            .to_string_lossy()
            .eq_ignore_ascii_case(format.extension())
    });
    if !correct_extension {
        target.set_extension(format.extension());
    }
    target
}

fn same_path(first: &Path, second: &Path) -> bool {
    crate::session::path_key(first) == crate::session::path_key(second)
}

fn plan_batch_targets(
    folder: &Path,
    sources: &[PathBuf],
    format: ExportFormat,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if !folder.is_dir() {
        return Err(tr("导出位置不是可用文件夹").to_owned());
    }
    let mut reserved = std::collections::HashSet::new();
    let mut jobs = Vec::with_capacity(sources.len());
    for source in sources {
        let base = export_name(source, format);
        let stem = Path::new(&base)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "still-photo-still".to_owned());
        let mut candidate = folder.join(&base);
        let mut suffix = 2u32;
        while candidate.exists()
            || reserved.contains(&crate::session::path_key(&candidate))
            || sources
                .iter()
                .any(|existing| same_path(existing, &candidate))
        {
            candidate = folder.join(format!("{stem}-{suffix}.{}", format.extension()));
            suffix += 1;
            if suffix > 100_000 {
                return Err(tr("无法为批量导出生成不冲突的文件名").to_owned());
            }
        }
        reserved.insert(crate::session::path_key(&candidate));
        jobs.push((source.clone(), candidate));
    }
    Ok(jobs)
}

/// Writes only to a new path. The complete encoded buffer is flushed to a
/// sibling temporary file and then committed with a non-replacing hard link,
/// so an existing file (including the user's source) is never truncated.
fn write_new_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if target.exists() {
        return Err(tfmt(
            "目标文件已存在，未覆盖：{}",
            &[("", &(target.display()))],
        ));
    }
    let parent = target
        .parent()
        .filter(|parent| parent.is_dir())
        .ok_or_else(|| tr("导出目录不存在").to_owned())?;
    static NEXT_TEMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT_TEMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = parent.join(format!(".still-export-{}-{id}.tmp", std::process::id()));
    let write_result = (|| -> Result<(), String> {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| tfmt("无法创建导出临时文件：{error}", &[("error", &error)]))?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| tfmt("写入导出临时文件失败：{error}", &[("error", &error)]))?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    if target.exists() {
        let _ = std::fs::remove_file(&temporary);
        return Err(tfmt(
            "目标文件已存在，未覆盖：{}",
            &[("", &(target.display()))],
        ));
    }
    match std::fs::hard_link(&temporary, target) {
        Ok(()) => {
            let _ = std::fs::remove_file(&temporary);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(&temporary);
            Err(tfmt(
                "目标文件已存在，未覆盖：{}",
                &[("", &(target.display()))],
            ))
        }
        Err(_) if !target.exists() => {
            let renamed = std::fs::rename(&temporary, target);
            if renamed.is_err() {
                let _ = std::fs::remove_file(&temporary);
            }
            renamed.map_err(|error| tfmt("提交导出文件失败：{error}", &[("error", &error)]))
        }
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(tfmt("提交导出文件失败：{error}", &[("error", &error)]))
        }
    }
}

fn export_one(
    source: &Path,
    spec: &PhotoSpec,
    orientation: ViewOrientation,
    target: &Path,
    ui: &ExportUi,
) -> Result<(), String> {
    if same_path(source, target) {
        return Err(tr("目标与原文件相同；请选择新的文件名").to_owned());
    }
    let raster = crate::zoom::decode_detail_raster(source, spec)
        .map_err(|error| tfmt("无法解码完整原图：{error}", &[("error", &error)]))?;
    let pixels = match Arc::try_unwrap(raster) {
        Ok(raster) => raster.pixels,
        Err(raster) => raster.pixels.clone(),
    };
    let (oriented, width, height) = orientation.transform_rgba(pixels, spec.width, spec.height)?;
    let encoded = still_core::encode_export_rgba(
        &oriented,
        width,
        height,
        still_core::StillCoreExportOptions {
            format: ui.format.core(),
            quality: ui.quality,
            max_edge: ui.max_edge,
        },
    )?;
    drop(oriented);
    if same_path(source, target) {
        return Err(tr("目标与原文件相同；请选择新的文件名").to_owned());
    }
    write_new_atomic(target, &encoded)
}

#[derive(Clone)]
struct ExportJob {
    source: PathBuf,
    spec: PhotoSpec,
    orientation: ViewOrientation,
    target: PathBuf,
}

fn chip(id: String, label: impl Into<SharedString>, selected: bool) -> gpui::Stateful<gpui::Div> {
    let label: SharedString = label.into();
    div()
        .id(SharedString::from(id))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .h(px(34.0))
        .px(px(14.0))
        .rounded_full()
        .border_1()
        .border_color(rgba(if selected {
            with_alpha(COOL_ACCENT, 0xff)
        } else {
            0xffffff2e
        }))
        .bg(rgba(if selected { 0x303e43ff } else { 0x0d141870 }))
        .hover(|style| {
            style
                .bg(rgba(TITLEBAR_CONTROL_HOVER_FILL))
                .border_color(rgba(with_alpha(COOL_ACCENT, 0xcc)))
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.5))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(rgba(if selected {
            with_alpha(BRIGHT_IVORY, 0xff)
        } else {
            with_alpha(WARM_IVORY, 0xc2)
        }))
        .child(label)
}

fn section_label(title: &'static str, detail: impl Into<SharedString>) -> gpui::Div {
    div()
        .w_full()
        .mb(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(with_alpha(WARM_IVORY, 0xd9)))
                .child(title),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgba(MUTED << 8 | 0xd0))
                .child(detail.into()),
        )
}

pub(super) fn overlay(
    app: &mut StillApp,
    width: f32,
    height: f32,
    cx: &mut Context<StillApp>,
) -> Option<AnyElement> {
    if !app.export.open {
        return None;
    }
    let state = app.export.clone();
    let card_w = 620.0_f32.min(width - 32.0).max(320.0);
    let left = (width - card_w) * 0.5;
    let top = ((height - 596.0) * 0.5).max(14.0);

    let mut format_row = div().flex().items_center().gap(px(8.0));
    for format in [ExportFormat::Jpeg, ExportFormat::WebP, ExportFormat::Png] {
        format_row = format_row.child(
            chip(
                format!("export-format-{}", format.extension()),
                format.label(),
                state.format == format,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.export.running {
                    this.export.format = format;
                    this.export.error = None;
                    trace(&format!("export_format={}", format.label()));
                    cx.notify();
                }
            })),
        );
    }

    let mut quality_row = div().flex().items_center().gap(px(8.0));
    for quality in [60u8, 75, 85, 92, 100] {
        let selected = state.quality == quality;
        let mut option = chip(
            format!("export-quality-{quality}"),
            format!("{quality}%"),
            selected,
        );
        if state.format != ExportFormat::Png && !state.running {
            option = option.on_click(cx.listener(move |this, _, _, cx| {
                this.export.quality = quality;
                this.export.error = None;
                trace(&format!("export_quality={quality}"));
                cx.notify();
            }));
        } else {
            option = option.opacity(if state.format == ExportFormat::Png {
                0.36
            } else {
                0.6
            });
        }
        quality_row = quality_row.child(option);
    }

    let mut size_row = div().flex().items_center().gap(px(8.0));
    for (edge, label) in [
        (0u32, tr("原始尺寸")),
        (4096, "≤ 4096"),
        (2560, "≤ 2560"),
        (1920, "≤ 1920"),
        (1280, "≤ 1280"),
    ] {
        let mut option = chip(format!("export-size-{edge}"), label, state.max_edge == edge);
        if !state.running {
            option = option.on_click(cx.listener(move |this, _, _, cx| {
                this.export.max_edge = edge;
                this.export.error = None;
                trace(&format!("export_max_edge={edge}"));
                cx.notify();
            }));
        }
        size_row = size_row.child(option);
    }

    let count = app.paths.len();
    let batch_disabled = state.running || count <= 1;
    let scope_current = chip(
        "export-scope-current".to_owned(),
        tr("当前照片"),
        !state.batch,
    );
    let scope_batch = chip(
        "export-scope-batch".to_owned(),
        tfmt("当前列表全部 {count} 张", &[("count", &count)]),
        state.batch,
    );
    let scope_current = if state.running {
        scope_current.opacity(0.6)
    } else {
        scope_current.on_click(cx.listener(|this, _, _, cx| {
            this.export.batch = false;
            this.export.error = None;
            trace("export_scope=current");
            cx.notify();
        }))
    };
    let scope_batch = if batch_disabled {
        scope_batch.opacity(0.42)
    } else {
        scope_batch.on_click(cx.listener(|this, _, _, cx| {
            this.export.batch = true;
            this.export.error = None;
            trace("export_scope=batch");
            cx.notify();
        }))
    };
    let scope_row = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(scope_current)
        .child(scope_batch);

    let format_note = if state.format == ExportFormat::Png {
        tr("PNG 为无损编码，质量选项不生效；透明通道完整保留。")
    } else if state.format == ExportFormat::Jpeg {
        tr("JPEG 不保存透明通道，透明区域会合成到暖白底；质量越高，文件越大。")
    } else {
        tr("WebP 使用有损 RGB 压缩并保留透明通道；质量越高，文件越大。")
    };
    let include_transform = app.settings.committed.export_include_view_transform;
    let batch_note = if state.batch {
        tr("批处理选择一个目标文件夹，逐张编码；每个文件都使用新的不冲突名称。")
    } else if include_transform {
        tr("使用系统保存对话框选择新文件名；当前照片的旋转／翻转会写入副本。")
    } else {
        tr("使用系统保存对话框选择新文件名；当前照片会按解码后的原始方向输出。")
    };

    let progress = state.progress.map(|(done, total)| {
        tfmt(
            "正在后台处理 {done} / {total}…",
            &[("done", &done), ("total", &total)],
        )
    });
    let mut actions = div().flex().items_center().gap(px(9.0));
    let cancel = chip(
        "export-cancel".to_owned(),
        if state.running {
            tr("后台继续")
        } else {
            tr("取消")
        },
        false,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.export.open = false;
        if !this.export.running {
            this.export.error = None;
        }
        trace("export_dialog_closed");
        cx.notify();
    }));
    actions = actions.child(cancel);
    if !state.running {
        let primary = div()
            .id("export-choose-target")
            .role(gpui::Role::Button)
            .aria_label(if state.batch {
                tr("选择文件夹并导出")
            } else {
                tr("选择位置并另存副本")
            })
            .h(px(36.0))
            .px(px(20.0))
            .rounded_full()
            .border_1()
            .border_color(rgba(with_alpha(COOL_ACCENT, 0xff)))
            .bg(rgb(0x303e43))
            .hover(|style| style.bg(rgba(TITLEBAR_CONTROL_HOVER_FILL)))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(WARM_IVORY))
            .child(if state.batch {
                tr("选择文件夹并导出")
            } else {
                tr("选择位置并另存副本")
            })
            .on_click(cx.listener(StillApp::start_export_click));
        actions = actions.child(primary);
    }

    let mut card =
        div()
            .id("still-export-dialog")
            .role(gpui::Role::Dialog)
            .aria_label(tr("另存副本与分享"))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(card_w))
            .rounded(px(24.0))
            .border_1()
            .border_color(rgba((EXHIBITION_INK << 8) | 0x3d))
            .bg(rgba(PANEL_BG))
            .occlude()
            .px(px(26.0))
            .py(px(24.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .text_color(rgb(EXHIBITION_INK))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_family("Noto Serif SC")
                                    .text_size(px(25.0))
                                    .line_height(px(33.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr("另存副本与分享")),
                            )
                            .child(
                                div()
                                    .mt(px(5.0))
                                    .text_size(px(12.0))
                                    .text_color(rgba(MUTED << 8 | 0xff))
                                    .child(tr("编码完成后原子写入新文件；原图始终只读。")),
                            ),
                    )
                    .child(chip("export-close".to_owned(), tr("关闭"), false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.export.open = false;
                            if !this.export.running {
                                this.export.error = None;
                            }
                            trace("export_dialog_closed");
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_label(tr("输出格式"), state.format.description()))
                    .child(format_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_label(
                        tr("压缩质量"),
                        if state.format == ExportFormat::Png {
                            tr("PNG 无损").to_owned()
                        } else {
                            tfmt("{}% · 可调", &[("", &(state.quality))])
                        },
                    ))
                    .child(quality_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_label(tr("尺寸上限"), tr("按长边等比缩小，不放大")))
                    .child(size_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(section_label(
                        tr("导出范围"),
                        if state.batch {
                            tr("批处理 · 逐张报告")
                        } else if include_transform {
                            tr("单张 · 写入当前查看方向")
                        } else {
                            tr("单张 · 按原始方向")
                        },
                    ))
                    .child(scope_row),
            )
            .child(
                div()
                    .rounded(px(13.0))
                    .bg(rgba(with_alpha(COOL_ACCENT, 0x12)))
                    .border_1()
                    .border_color(rgba(LINE))
                    .px(px(12.0))
                    .py(px(9.0))
                    .text_size(px(11.5))
                    .line_height(px(18.0))
                    .text_color(rgba(with_alpha(WARM_IVORY, 0xb8)))
                    .child(format_note)
                    .child(div().child(batch_note)),
            );
    if let Some(progress) = progress {
        card = card.child(
            div()
                .text_size(px(12.0))
                .text_color(rgba((EXHIBITION_ACCENT << 8) | 0xff))
                .child(progress),
        );
    }
    if let Some(error) = state.error.as_ref() {
        card = card.child(
            div()
                .text_size(px(11.5))
                .line_height(px(18.0))
                .text_color(rgba((DANGER << 8) | 0xff))
                .child(error.clone()),
        );
    }
    card = card.child(actions);

    Some(
        div()
            .id("export-dialog-layer")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .occlude()
            .child(
                div()
                    .id("export-dialog-dismiss")
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .bg(rgba(0x04070bb8))
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if !this.export.running {
                                this.export.open = false;
                                this.export.error = None;
                                cx.notify();
                            }
                        }),
                    ),
            )
            .child(card)
            .into_any_element(),
    )
}

impl StillApp {
    pub(super) fn open_export_dialog(&mut self, source: &'static str, cx: &mut Context<Self>) {
        if self.export.running {
            self.export.open = true;
            self.show_notice(tr("副本正在后台导出"), NoticeTone::Info, cx);
            return;
        }
        self.stop_slideshow("export_dialog", cx);
        self.context_menu = None;
        self.export.open = true;
        self.export.error = None;
        self.export.progress = None;
        trace(&format!("export_dialog_opened source={source}"));
        cx.notify();
    }

    pub(super) fn start_export_click(
        &mut self,
        _: &gpui::ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.export.running {
            return;
        }
        let format = self.export.format;
        if self.export.batch {
            let receiver = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some(SharedString::from(tr("选择副本导出文件夹"))),
            });
            cx.spawn(async move |this, cx| {
                let folder = match receiver.await {
                    Ok(Ok(Some(paths))) => paths.into_iter().next(),
                    _ => None,
                };
                let Some(folder) = folder else {
                    let _ = this.update(cx, |_this, cx| {
                        trace("export_folder_cancelled");
                        cx.notify();
                    });
                    return;
                };
                let _ = this.update(cx, |this, cx| this.prepare_batch_export(folder, format, cx));
            })
            .detach();
            return;
        }
        let Some(source) = self.paths.get(self.index).cloned() else {
            return;
        };
        let directory = source
            .parent()
            .filter(|parent| parent.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let suggested = export_name(&source, format);
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn(async move |this, cx| {
            let target = match receiver.await {
                Ok(Ok(Some(path))) => Some(path),
                _ => None,
            };
            let Some(target) = target else {
                let _ = this.update(cx, |_this, cx| {
                    trace("export_save_target_cancelled");
                    cx.notify();
                });
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.prepare_single_export(&source, target, format, cx);
            });
        })
        .detach();
    }

    fn prepare_single_export(
        &mut self,
        source: &Path,
        chosen: PathBuf,
        format: ExportFormat,
        cx: &mut Context<Self>,
    ) {
        let target = normalized_target(&chosen, format);
        let rejected = if same_path(source, &target) {
            Some(tr("目标与原文件相同；请选择新的文件名，原文件不会被覆盖。").to_owned())
        } else if target.exists() {
            Some(tr("目标文件已存在；请选择新的文件名，已有文件不会被覆盖。").to_owned())
        } else if !target.parent().is_some_and(Path::is_dir) {
            Some(tr("所选导出目录不存在").to_owned())
        } else {
            None
        };
        if let Some(error) = rejected {
            self.export.error = Some(error);
            trace("export_target_rejected existing_or_source=true");
            cx.notify();
            return;
        }
        let spec = self.photos[self.index].clone();
        let orientation = if self.settings.committed.export_include_view_transform {
            self.view_orientation
        } else {
            ViewOrientation::default()
        };
        self.begin_export_jobs(
            vec![ExportJob {
                source: source.to_path_buf(),
                spec,
                orientation,
                target,
            }],
            cx,
        );
    }

    fn prepare_batch_export(
        &mut self,
        folder: PathBuf,
        format: ExportFormat,
        cx: &mut Context<Self>,
    ) {
        let sources = self.paths.clone();
        let planned = match plan_batch_targets(&folder, &sources, format) {
            Ok(planned) => planned,
            Err(error) => {
                self.export.error = Some(error);
                cx.notify();
                return;
            }
        };
        let current = self.index;
        let orientation = if self.settings.committed.export_include_view_transform {
            self.view_orientation
        } else {
            ViewOrientation::default()
        };
        let jobs = planned
            .into_iter()
            .enumerate()
            .filter_map(|(index, (source, target))| {
                let spec = self.photos.get(index)?.clone();
                Some(ExportJob {
                    source,
                    spec,
                    orientation: if index == current {
                        orientation
                    } else {
                        ViewOrientation::default()
                    },
                    target,
                })
            })
            .collect::<Vec<_>>();
        self.begin_export_jobs(jobs, cx);
    }

    fn begin_export_jobs(&mut self, jobs: Vec<ExportJob>, cx: &mut Context<Self>) {
        if jobs.is_empty() {
            self.export.error = Some(tr("当前列表没有可导出的图片").to_owned());
            cx.notify();
            return;
        }
        self.export.running = true;
        self.export.error = None;
        self.export.progress = Some((0, jobs.len()));
        let ui = self.export.clone();
        let total = jobs.len();
        trace(&format!(
            "export_job_begin total={total} format={} quality={} max_edge={} batch={}",
            ui.format.label(),
            ui.quality,
            ui.max_edge,
            ui.batch
        ));
        cx.spawn(async move |this, cx| {
            let mut completed = Vec::new();
            let mut failures = Vec::new();
            for (index, job) in jobs.into_iter().enumerate() {
                let ExportJob {
                    source,
                    spec,
                    orientation,
                    target,
                } = job;
                let worker_ui = ui.clone();
                let target_for_worker = target.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        export_one(&source, &spec, orientation, &target_for_worker, &worker_ui)
                    })
                    .await;
                match result {
                    Ok(()) => {
                        trace(&format!("export_item_ready target={}", target.display()));
                        completed.push(target);
                    }
                    Err(error) => {
                        trace(&format!(
                            "export_item_failed target={} error={error}",
                            target.display()
                        ));
                        failures.push(error);
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    this.export.progress = Some((index + 1, total));
                    cx.notify();
                });
            }
            let _ = this.update(cx, |this, cx| {
                this.export.running = false;
                this.export.progress = None;
                if failures.is_empty() && completed.len() == total {
                    this.export.open = false;
                    this.export.error = None;
                    let summary = if completed.len() == 1 {
                        let name = completed[0]
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| tr("新副本").to_owned());
                        tfmt("已另存副本：{name}", &[("name", &name)])
                    } else {
                        tfmt("已另存 {} 张副本，原图未改动", &[("", &(completed.len()))])
                    };
                    trace(&format!(
                        "export_job_complete success={} failed=0",
                        completed.len()
                    ));
                    this.show_notice(summary, NoticeTone::Info, cx);
                } else {
                    let summary = if failures.is_empty() {
                        tfmt(
                            "导出未完成：成功 {} / {total}",
                            &[("", &completed.len()), ("total", &total)],
                        )
                    } else {
                        tfmt(
                            "成功 {} 张，失败 {} 张：{}",
                            &[
                                ("", &completed.len()),
                                ("", &failures.len()),
                                ("", &failures[0]),
                            ],
                        )
                    };
                    this.export.error = Some(summary);
                    trace(&format!(
                        "export_job_complete success={} failed={}",
                        completed.len(),
                        failures.len()
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_names_use_the_selected_extension_and_never_replace_sources() {
        let dir = std::env::temp_dir().join(format!("still-export-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("旅行.照片.jpg");
        let second = dir.join("sub").join("旅行.照片.png");
        std::fs::create_dir_all(second.parent().unwrap()).unwrap();
        std::fs::write(&first, b"source-a").unwrap();
        std::fs::write(&second, b"source-b").unwrap();
        let planned =
            plan_batch_targets(&dir, &[first.clone(), second.clone()], ExportFormat::WebP).unwrap();
        assert_ne!(planned[0].1, planned[1].1);
        assert_eq!(planned[0].1.extension().unwrap(), "webp");
        assert!(planned.iter().all(|(_, target)| !target.exists()));
        assert_eq!(std::fs::read(&first).unwrap(), b"source-a");
        assert_eq!(std::fs::read(&second).unwrap(), b"source-b");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn atomic_commit_refuses_existing_target_without_touching_it() {
        let dir =
            std::env::temp_dir().join(format!("still-export-existing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("existing.jpg");
        std::fs::write(&target, b"keep-me").unwrap();
        assert!(write_new_atomic(&target, b"new-data").is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep-me");
        assert!(std::fs::read_dir(&dir).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp")
        }));
        let fresh = dir.join("fresh.jpg");
        write_new_atomic(&fresh, b"new-data").unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"new-data");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn selected_format_controls_extension_and_same_source_is_detected() {
        let source = Path::new("C:/photos/a.jpg");
        assert_eq!(
            normalized_target(Path::new("C:/photos/new"), ExportFormat::Png),
            PathBuf::from("C:/photos/new.png")
        );
        assert_eq!(
            normalized_target(Path::new("C:/photos/a.png"), ExportFormat::Jpeg),
            PathBuf::from("C:/photos/a.jpg")
        );
        assert!(same_path(source, Path::new("C:/photos/a.jpg")));
    }

    #[test]
    fn export_dialog_defaults_come_from_persisted_share_preferences() {
        let mut prefs = crate::settings::ViewPreferences::default();
        prefs.export_format = ExportFormat::WebP;
        prefs.export_quality = 92;
        prefs.export_max_edge = 1920;
        prefs.export_batch = true;
        let ui = ExportUi::from_preferences(&prefs);
        assert_eq!(ui.format, ExportFormat::WebP);
        assert_eq!(ui.quality, 92);
        assert_eq!(ui.max_edge, 1920);
        assert!(ui.batch);
        assert!(!ui.open);
        assert!(!ui.running);
    }

    #[test]
    fn complete_exporter_writes_oriented_resized_jpeg_webp_and_png_copies() {
        let dir = std::env::temp_dir().join(format!(
            "still-export-pipeline-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut rgba = Vec::new();
        for y in 0..64u32 {
            for x in 0..96u32 {
                rgba.extend_from_slice(&[
                    x.wrapping_mul(2) as u8,
                    y.wrapping_mul(3) as u8,
                    160,
                    if x < 8 { 0 } else { 255 },
                ]);
            }
        }
        let source_bytes = still_core::encode_export_rgba(
            &rgba,
            96,
            64,
            still_core::StillCoreExportOptions {
                format: still_core::StillCoreExportFormat::Png,
                quality: 100,
                max_edge: 0,
            },
        )
        .unwrap();
        let source = dir.join("source.png");
        std::fs::write(&source, &source_bytes).unwrap();
        let spec = crate::model::local_photo(&source).unwrap();
        let orientation = ViewOrientation {
            quarter: 1,
            flip_horizontal: false,
            flip_vertical: false,
        };
        for (format, format_name, magic) in [
            (ExportFormat::Jpeg, "JPEG", &[0xff, 0xd8][..]),
            (ExportFormat::WebP, "WEBP", b"RIFF"),
            (ExportFormat::Png, "PNG", &[0x89, b'P', b'N', b'G'][..]),
        ] {
            let target = dir.join(format!("copy.{}", format.extension()));
            let ui = ExportUi {
                format,
                quality: 82,
                max_edge: 48,
                ..ExportUi::default()
            };
            export_one(&source, &spec, orientation, &target, &ui).unwrap();
            let bytes = std::fs::read(&target).unwrap();
            assert!(bytes.starts_with(magic));
            let produced = crate::model::local_photo(&target).unwrap();
            assert_eq!(produced.format, format_name);
            assert_eq!((produced.width, produced.height), (32, 48));
        }
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
        assert!(export_one(&source, &spec, orientation, &source, &ExportUi::default()).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
        let _ = std::fs::remove_dir_all(dir);
    }
}
