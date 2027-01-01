use super::*;

impl StillApp {
    pub(crate) fn open_settings_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.photo_transition = None;
        self.reset_album_paging();
        self.clear_thumbnail_hover();
        self.stop_slideshow("settings", cx);
        self.stop_motion_playback("settings", cx);
        self.raw_details_open = false;
        self.motion_details_open = false;
        if !self.components_initialized {
            let started = Instant::now();
            trace("gpui_components_init_begin");
            gpui_kit::init(cx);
            self.components_initialized = true;
            trace(&format!(
                "gpui_components_init_ready elapsed_ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.0
            ));
        }
        self.settings.open(window, cx);
        self.settings_open = true;
        window.focus(&self.focus_handle, cx);
        trace("settings_opened section=appearance");
        cx.notify();
    }

    /// Explicit user action from the settings deck. Registers STILL as a
    /// per-user image viewer and asks Windows to apply the defaults. Windows
    /// may require confirmation in its protected Default Apps surface.
    pub(crate) fn set_default_viewer_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.association_feedback = Some(tr("正在后台注册 STILL 并自动写入图片关联…").to_owned());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { file_association::set_as_default_image_viewer() })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(result) => {
                        this.association_guard_enabled = result.guard_enabled;
                        let message = if result.failed_extensions.is_empty() {
                            tfmt("已自动设为默认看图程序（{}/{} 种格式），防篡改守护已开启。", &[("", &(result.applied)), ("", &(result.total))])
                        } else {
                            let mut message = tfmt("已登记为图片打开方式并确认 {}/{} 种；{} 受 Windows 保护，需在默认应用设置中确认一次。", &[("", &(result.applied)), ("", &(result.total)), ("", &(result.failed_extensions.join("、")))]);
                            match file_association::open_default_apps_settings() {
                                Ok(()) => message.push_str(" 已打开设置。"),
                                Err(error) => message.push_str(&format!(" {error}")),
                            }
                            message
                        };
                        trace(&format!(
                            "default_viewer_request applied={} total={} failed={} guard={}",
                            result.applied,
                            result.total,
                            result.failed_extensions.join(","),
                            result.guard_enabled
                        ));
                        this.association_feedback = Some(message);
                        this.ensure_association_guard(cx);
                    }
                    Err(error) => {
                        trace(&format!("default_viewer_error {error}"));
                        this.association_feedback =
                            Some(tfmt("自动设置默认看图未完成：{error}", &[("error", &error)]));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn toggle_association_guard_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled = !self.association_guard_enabled;
        match file_association::set_guard_enabled(enabled) {
            Ok(()) => {
                self.association_guard_enabled = enabled;
                self.association_guard_generation =
                    self.association_guard_generation.wrapping_add(1);
                self.association_feedback = Some(if enabled {
                    tr("防篡改守护已开启：发现默认看图被改写会自动恢复。").to_owned()
                } else {
                    tr("防篡改守护已暂停；STILL 仍保留为当前关联程序。").to_owned()
                });
                trace(&format!("association_guard_toggled enabled={enabled}"));
                if enabled {
                    self.ensure_association_guard(cx);
                }
            }
            Err(error) => {
                self.association_feedback = Some(error);
            }
        }
        cx.notify();
    }

    pub(crate) fn ensure_association_guard(&mut self, cx: &mut Context<Self>) {
        if self.association_guard_running || !self.association_guard_enabled {
            return;
        }
        self.association_guard_running = true;
        self.association_guard_generation = self.association_guard_generation.wrapping_add(1);
        let generation = self.association_guard_generation;
        trace(&format!(
            "association_guard_started generation={generation} interval_ms=1800"
        ));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1800))
                    .await;
                let active = this
                    .update(cx, |this, _| {
                        this.association_guard_enabled
                            && this.association_guard_generation == generation
                    })
                    .unwrap_or(false);
                if !active {
                    let _ = this.update(cx, |this, cx| {
                        this.association_guard_running = false;
                        if this.association_guard_enabled {
                            this.ensure_association_guard(cx);
                        }
                    });
                    break;
                }
                let report = cx
                    .background_executor()
                    .spawn(async move {
                        let exe = std::env::current_exe()
                            .map_err(|error| tfmt("无法定位 STILL 程序路径：{error}", &[("error", &error)]))?;
                        file_association::guard_scan_and_repair(&exe)
                    })
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        if !this.association_guard_enabled
                            || this.association_guard_generation != generation
                        {
                            return false;
                        }
                        match report {
                            Ok(file_association::GuardReport::Clean) => {}
                            Ok(file_association::GuardReport::Repaired {
                                culprits,
                                restored,
                                remaining,
                                refreshed_registration,
                            }) => {
                                if !culprits.is_empty() {
                                    let mut labels: Vec<String> = culprits
                                        .iter()
                                        .map(|culprit| culprit.label.clone())
                                        .collect();
                                    labels.sort();
                                    labels.dedup();
                                    let extensions: Vec<&str> = culprits
                                        .iter()
                                        .map(|culprit| culprit.extension.as_str())
                                        .collect();
                                    let remaining_note = if remaining > 0 {
                                        tfmt("，{remaining} 项受系统保护待处理", &[("remaining", &remaining)])
                                    } else {
                                        String::new()
                                    };
                                    let culprit_list = labels.join(if crate::i18n::is_en() { ", " } else { "、" });
                                    let message = tfmt(
                                        "检测到 {} 改写 {}，已自动恢复 STILL（恢复 {} 项{}），防篡改守护继续运行。",
                                        &[
                                            ("", &culprit_list),
                                            ("", &extensions.join(" ")),
                                            ("", &restored),
                                            ("", &remaining_note),
                                        ],
                                    );
                                    trace(&format!(
                                        "association_guard_repair culprits={} extensions={} restored={} remaining={}",
                                        labels.join("|"),
                                        extensions.join("|"),
                                        restored,
                                        remaining
                                    ));
                                    this.association_feedback = Some(message);
                                    cx.notify();
                                } else if refreshed_registration {
                                    trace("association_guard_refreshed_registration");
                                    this.association_feedback = Some(
                                        tr("已自动将 STILL 默认看图注册更新到当前程序路径。").to_owned(),
                                    );
                                    cx.notify();
                                }
                            }
                            Err(error) => {
                                trace(&format!("association_guard_error {error}"));
                                this.association_feedback =
                                    Some(tfmt("防篡改恢复暂时失败：{error}", &[("error", &error)]));
                                cx.notify();
                            }
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    let _ = this.update(cx, |this, cx| {
                        this.association_guard_running = false;
                        if this.association_guard_enabled {
                            this.ensure_association_guard(cx);
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn close_settings_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.cancel(window, cx);
        self.settings_open = false;
        trace("settings_closed cancelled_draft=true");
        self.reset_minimal_top_controls(cx);
        cx.notify();
    }

    pub(crate) fn close_settings_action(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.export.open {
            self.export.open = false;
            if !self.export.running {
                self.export.error = None;
            }
            trace("export_dialog_closed source=escape");
            cx.notify();
            return;
        }
        if self.context_menu.take().is_some() {
            cx.notify();
            return;
        }
        if self.image_only.is_some() {
            self.exit_image_only(window, cx, "escape");
            return;
        }
        if self.cancel_hdr_original_preview("escape") {
            cx.notify();
            return;
        }
        if self.raw_details_open {
            self.close_raw_details("escape", cx);
            return;
        }
        if self.motion_details_open {
            self.close_motion_details("escape", cx);
            return;
        }
        if self.settings_open {
            self.settings.cancel(window, cx);
            self.settings_open = false;
            trace("settings_closed cancelled_draft=true source=escape");
            self.reset_minimal_top_controls(cx);
            cx.notify();
            return;
        }
        if self.wallpaper_open && self.wallpaper_detail_open {
            self.close_wallpaper_detail("escape", cx);
        }
    }

    pub(crate) fn enter_image_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.image_only.is_some() {
            return;
        }
        self.stop_slideshow("image_only_entered", cx);
        self.stop_motion_playback("image_only", cx);
        self.image_only = Some(ImageOnlyReturn {
            index: self.index,
            zoom: self.zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
            was_maximized: window.is_maximized(),
            orientation: self.view_orientation,
            zoom_100_active: self.zoom_100_active,
            zoom_before_100: self.zoom_before_100,
        });
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag = None;
        self.zoom_100_active = false;
        self.invalidate_zoom_view();
        if !window.is_maximized() {
            window.zoom_window();
        }
        trace("image_only_entered");
        cx.notify();
    }

    pub(crate) fn exit_image_only(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        source: &str,
    ) {
        let Some(saved) = self.image_only.take() else {
            return;
        };
        self.stop_slideshow("exit_image_only", cx);
        if self.index != saved.index {
            self.slideshow_advancing = true;
            self.select(saved.index, cx);
            self.slideshow_advancing = false;
        }
        self.zoom = saved.zoom;
        self.pan_x = saved.pan_x;
        self.pan_y = saved.pan_y;
        self.view_orientation = saved.orientation;
        self.zoom_100_active = saved.zoom_100_active;
        self.zoom_before_100 = saved.zoom_before_100;
        self.invalidate_zoom_view();
        #[cfg(target_os = "windows")]
        if !saved.was_maximized && window.is_maximized() {
            let _ = restore_windows_window(window);
        }
        trace(&format!("image_only_exited source={source}"));
        cx.notify();
    }

    pub(crate) fn on_image_only_mouse_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count >= 2 {
            self.exit_image_only(window, cx, "double_click");
        } else if self.zoom > 1.0001 {
            if self.slideshow.active {
                self.stop_slideshow("drag", cx);
            }
            self.drag = Some(DragState {
                origin_x: event.position.x.as_f32(),
                origin_y: event.position.y.as_f32(),
                pan_x: self.pan_x,
                pan_y: self.pan_y,
            });
            trace(&format!("image_only drag begin zoom={:.3}", self.zoom));
            cx.notify();
        }
    }

    pub(crate) fn on_photo_right_click(
        &mut self,
        event: &gpui::MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hdr_original_active {
            return;
        }
        self.context_menu = Some(ContextMenuState {
            x: event.position.x.as_f32(),
            y: event.position.y.as_f32(),
            target: ContextMenuTarget::Photo { index: self.index },
        });
        trace(&format!(
            "context_menu_opened index={} x={:.1} y={:.1}",
            self.index,
            event.position.x.as_f32(),
            event.position.y.as_f32()
        ));
        cx.notify();
    }

    pub(crate) fn on_album_right_click(
        &mut self,
        launch: album::AlbumLaunch,
        event: &gpui::MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let selection = match launch {
            album::AlbumLaunch::Curated(index) if index < album::curated_album_count() => {
                album::AlbumSelection::Curated(index)
            }
            album::AlbumLaunch::Imported(id)
                if self.imported_albums.iter().any(|album| album.id == id) =>
            {
                album::AlbumSelection::Imported(id)
            }
            _ => return,
        };
        self.context_menu = Some(ContextMenuState {
            x: event.position.x.as_f32(),
            y: event.position.y.as_f32(),
            target: ContextMenuTarget::Album(selection),
        });
        trace(&format!(
            "album_context_menu_opened selection={selection:?} x={:.1} y={:.1}",
            event.position.x.as_f32(),
            event.position.y.as_f32()
        ));
        cx.notify();
    }

    pub(crate) fn close_context_menu(
        &mut self,
        _: &gpui::MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn perform_context_action(
        &mut self,
        action: ContextAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.context_menu.take() else {
            return;
        };
        if let ContextMenuTarget::Album(selection) = menu.target {
            match action {
                ContextAction::OpenAlbum => {
                    let launch = match selection {
                        album::AlbumSelection::Curated(index) => album::AlbumLaunch::Curated(index),
                        album::AlbumSelection::Imported(id) => album::AlbumLaunch::Imported(id),
                    };
                    self.open_album_launch(launch, cx);
                }
                ContextAction::DeleteAlbum => match selection {
                    album::AlbumSelection::Curated(_) => {
                        self.show_notice(tr("内置相册不可删除"), NoticeTone::Info, cx);
                    }
                    album::AlbumSelection::Imported(id) => self.delete_imported_album(id, cx),
                },
                _ => {}
            }
            return;
        }
        let ContextMenuTarget::Photo { index } = menu.target else {
            return;
        };
        match action {
            ContextAction::OpenAlbum | ContextAction::DeleteAlbum => {}
            ContextAction::ToggleFullscreen => {
                if self.image_only.is_some() {
                    self.exit_image_only(window, cx, "context_menu");
                } else {
                    self.enter_image_only(window, cx);
                }
            }
            ContextAction::ResetView => {
                self.zoom = 1.0;
                self.pan_x = 0.0;
                self.pan_y = 0.0;
                self.drag = None;
                self.invalidate_zoom_view();
                trace("context_reset_view");
                cx.notify();
            }
            ContextAction::OriginalHdr => {
                self.toggle_hdr_original_action(&ToggleHdrOriginal, window, cx);
            }
            ContextAction::SaveCopy => {
                self.open_export_dialog("context_menu", cx);
            }
            ContextAction::ActualSize => {
                self.toggle_actual_size_action(&ToggleActualSize, window, cx);
            }
            ContextAction::RotateClockwise => {
                self.rotate_clockwise_action(&RotateClockwise, window, cx);
            }
            ContextAction::FlipHorizontal => {
                self.flip_horizontal_action(&FlipHorizontal, window, cx);
            }
            ContextAction::FlipVertical => {
                self.flip_vertical_action(&FlipVertical, window, cx);
            }
            ContextAction::ResetOrientation => {
                self.reset_orientation_action(&ResetOrientation, window, cx);
            }
            ContextAction::ToggleFavorite => self.toggle_favorite_core(cx),
            ContextAction::ToggleSlideshow => {
                if self.slideshow.active {
                    self.exit_image_only(window, cx, "context_menu_slideshow");
                } else {
                    self.start_slideshow(window, cx);
                }
            }
            ContextAction::ToggleFavoritesOnly => {
                self.toggle_favorites_only_action(&ToggleFavoritesOnly, window, cx);
            }
            ContextAction::CopyImage => {
                let image = self.full_frames[index]
                    .as_ref()
                    .unwrap_or(&self.thumbs[index]);
                let size = image.size(0);
                let result = image.as_bytes(0).map_or_else(
                    || Err(tr("当前画面尚未准备完成").to_owned()),
                    |bytes| {
                        clipboard::copy_bgra_image(size.width.0 as u32, size.height.0 as u32, bytes)
                    },
                );
                self.context_result(result, tr("已复制当前画面"), cx);
            }
            ContextAction::CopyFile => {
                let result = self
                    .paths
                    .get(index)
                    .filter(|path| path.is_file())
                    .ok_or_else(|| tr("找不到原始文件").to_owned())
                    .and_then(|path| clipboard::copy_file(path));
                self.context_result(result, tr("已复制原始文件"), cx);
            }
            ContextAction::CopyPath => {
                let result = self
                    .paths
                    .get(index)
                    .map(|path| clipboard::copy_text(&path.to_string_lossy()))
                    .unwrap_or_else(|| Err(tr("找不到文件路径").to_owned()));
                self.context_result(result, tr("已复制文件路径"), cx);
            }
            ContextAction::RevealFile => {
                let result = self
                    .paths
                    .get(index)
                    .filter(|path| path.is_file())
                    .ok_or_else(|| tr("找不到本地文件").to_owned())
                    .and_then(|path| {
                        std::process::Command::new("explorer.exe")
                            .arg(format!("/select,{}", path.to_string_lossy()))
                            .spawn()
                            .map(|_| ())
                            .map_err(|error| {
                                tfmt("无法打开资源管理器：{error}", &[("error", &error)])
                            })
                    });
                if let Err(error) = result {
                    self.show_notice(error, NoticeTone::Error, cx);
                }
            }
        }
    }

    pub(super) fn context_result(
        &mut self,
        result: Result<(), String>,
        success: &str,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                trace(&format!("context_action_success text={success}"));
                self.show_notice(success.to_owned(), NoticeTone::Info, cx);
            }
            Err(error) => {
                self.show_notice(error, NoticeTone::Error, cx);
            }
        }
    }

    /// Closes the native HDR surface and cancels any in-flight HDR decode.
    pub(crate) fn cancel_hdr_original_preview(&mut self, source: &str) -> bool {
        let was_active = self.hdr_original_active;
        let was_loading = self.hdr_original_loading;
        if !was_active && !was_loading {
            return false;
        }
        self.hdr_original_request = self.hdr_original_request.wrapping_add(1);
        self.hdr_original_loading = false;
        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.window_hwnd {
            still_presentation::set_hdr_preview(hwnd, None);
        }
        self.hdr_original_active = false;
        trace(&format!(
            "hdr_original_closed source={source} active={was_active} loading={was_loading}"
        ));
        true
    }

    pub(crate) fn toggle_hdr_original_action(
        &mut self,
        _: &ToggleHdrOriginal,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "windows")]
        {
            if self.window_hwnd.is_none() {
                return;
            }
            if self.cancel_hdr_original_preview("toggle") {
                cx.notify();
                return;
            }
            let Some(path) = self.paths.get(self.index).cloned() else {
                return;
            };
            let Some(path_text) = path.to_str().map(str::to_owned) else {
                return;
            };
            let index = self.index;
            self.hdr_original_request = self.hdr_original_request.wrapping_add(1);
            let request = self.hdr_original_request;
            self.hdr_original_loading = true;
            trace(&format!(
                "hdr_original_decode_begin index={index} file={}",
                path.display()
            ));
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { still_core::render_hdr_preview_rgba16(&path_text, 8.0) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.hdr_original_request != request {
                        return;
                    }
                    this.hdr_original_loading = false;
                    if this.index != index {
                        return;
                    }
                    let Some(hwnd) = this.window_hwnd else {
                        return;
                    };
                    match result {
                        Ok(frame) => {
                            trace(&format!(
                                "hdr_original_ready {}x{} headroom={:.3}",
                                frame.width, frame.height, frame.headroom
                            ));
                            still_presentation::set_hdr_preview(
                                hwnd,
                                Some(still_presentation::HdrPreviewFrame {
                                    width: frame.width,
                                    height: frame.height,
                                    rgba16f: frame.rgba16f,
                                }),
                            );
                            this.hdr_original_active = true;
                            cx.notify();
                        }
                        Err(code) => {
                            trace(&format!("hdr_original_rejected code={code}"));
                            this.show_notice(
                                tr("当前文件没有可预览的 HDR 原始数据").to_owned(),
                                NoticeTone::Error,
                                cx,
                            );
                        }
                    }
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = cx;
        }
    }

    pub(crate) fn open_hdr_original_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_hdr_original_action(&ToggleHdrOriginal, window, cx);
    }

    pub(crate) fn reset_settings_click(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.reset_defaults(window, cx);
        self.ensure_ambient_ticker(cx);
        trace("settings_reset_defaults");
        cx.notify();
    }

    pub(crate) fn apply_settings_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.photo_transition = None;
        self.clear_thumbnail_hover();
        let before = self.settings.committed.clone();
        let after = self.settings.draft.clone();
        let brightness_changed =
            (before.wall_brightness - after.wall_brightness).abs() > f32::EPSILON;
        let dynamic_changed = before.dynamic_color != after.dynamic_color;
        let tray_crop_changed = before.tray_subject_aware_crop != after.tray_subject_aware_crop;
        if before.appearance != after.appearance {
            self.wallpaper_open = false;
            self.wallpaper_detail_open = false;
            self.wallpaper_hovered = None;
            self.reset_qiniu_detail_state();
            self.album_open = false;
            self.release_album_assets("leave_album");
            self.album_salon = None;
            self.salon_page = 0;
            self.reset_album_paging();
            self.stop_motion_playback("appearance", cx);
            self.clear_zoom_for_new_photo();
            self.raw_details_open = false;
            self.motion_details_open = false;
            self.zoom = 1.0;
            self.pan_x = 0.0;
            self.pan_y = 0.0;
            self.drag = None;
            trace(&format!(
                "appearance_applied mode={}",
                after.appearance.key()
            ));
        }
        self.settings.commit();
        // 界面语言随“应用”生效；取消／Esc 只丢弃草稿，不改已提交语言。
        crate::i18n::set_language(after.language);
        let filter_effective = self.set_favorites_only(after.favorites_only, "settings", cx);
        if after.favorites_only && !filter_effective {
            self.settings.committed.favorites_only = false;
            self.settings.draft.favorites_only = false;
        }
        if !self.export.running {
            self.export.format = self.settings.committed.export_format;
            self.export.quality = self.settings.committed.export_quality;
            self.export.max_edge = self.settings.committed.export_max_edge;
            self.export.batch = self.settings.committed.export_batch;
        }
        if let Err(error) = self.settings.save() {
            trace(&format!("settings_save_failed {error}"));
        }
        if tray_crop_changed {
            let started = Instant::now();
            for (thumb, source) in self.thumbs.iter_mut().zip(&self.thumb_sources) {
                *thumb = thumbnail_display_image_with_crop(
                    source,
                    self.settings.committed.tray_subject_aware_crop,
                );
            }
            trace(&format!(
                "tray_thumbnails_rebuilt subject_aware_crop={} count={} elapsed_ms={:.3}",
                self.settings.committed.tray_subject_aware_crop,
                self.thumbs.len(),
                started.elapsed().as_secs_f64() * 1000.0
            ));
        }
        self.ensure_ambient_ticker(cx);
        if brightness_changed {
            self.rebuild_walls_for_brightness_async(after.wall_brightness, cx);
        } else if dynamic_changed {
            let desired = self.desired_dynamic_wall(&after);
            if let Some(wall) = desired {
                self.begin_wall_transition(wall, cx);
            }
        }
        self.settings_open = false;
        self.reset_minimal_top_controls(cx);
        trace(&format!(
            "settings_applied appearance={} language={} minimal_auto_hide_top={} minimal_top_hide_delay={} dynamic_color={} ambient_flow={} wall_brightness={:.2} show_image_info={} favorites_only={} slideshow_interval={} slideshow_loop={}",
            after.appearance.key(),
            after.language.key(),
            after.minimal_auto_hide_top,
            after.minimal_top_hide_delay_secs,
            after.dynamic_color,
            after.ambient_flow,
            after.wall_brightness,
            after.show_image_info,
            self.settings.committed.favorites_only,
            self.settings.committed.slideshow_interval_secs,
            self.settings.committed.slideshow_loop
        ));
        trace(&format!(
            "settings_applied_tray show_intro={} show_controls={} favorite_markers={} thumbnail_width={} thumbnail_gap={} subject_aware_crop={} auto_center={} show_prev_next={}",
            after.tray_show_intro,
            after.tray_show_controls,
            after.tray_favorite_markers,
            after.tray_thumbnail_width_px,
            after.tray_thumbnail_gap_px,
            after.tray_subject_aware_crop,
            after.tray_auto_center,
            after.tray_show_prev_next,
        ));
        trace(&format!(
            "settings_applied_material brightness={:.4} saturation={:.4} noise={:.4} glass={:.4}",
            after.wall_brightness, after.wall_saturation, after.wall_noise, after.wall_glass,
        ));
        trace("settings_closed");
        cx.notify();
    }

    /// Rebuilds cached wall environments on the background executor so the
    /// brightness slider's Apply action never blocks the UI thread. Results
    /// are ignored if the brightness or the photo collection changed again.
    /// Resolves the wall a dynamic-colour toggle should show. The neutral
    /// forest wall is materialised on first use instead of during startup.
    pub(super) fn desired_dynamic_wall(
        &mut self,
        preferences: &settings::ViewPreferences,
    ) -> Option<WallLayer> {
        if preferences.dynamic_color {
            self.environments.get(self.index).cloned().flatten()
        } else {
            if self.base_wall.is_none() {
                self.base_wall = Some(build_still_base_wall(preferences.wall_brightness));
            }
            self.base_wall.clone()
        }
    }

    pub(super) fn rebuild_walls_for_brightness_async(
        &mut self,
        brightness: f32,
        cx: &mut Context<Self>,
    ) {
        self.wall_rebuild_epoch = self.wall_rebuild_epoch.wrapping_add(1);
        let epoch = self.wall_rebuild_epoch;
        let collection_epoch = self.photo_collection_epoch;
        let recipes: Vec<(usize, WallRecipe)> = self
            .wall_recipes
            .iter()
            .enumerate()
            .filter_map(|(index, recipe)| recipe.clone().map(|recipe| (index, recipe)))
            .collect();
        let layer_count = recipes.len();
        let started = Instant::now();
        trace(&format!(
            "wall_rebuild_begin layers={layer_count} brightness={brightness:.3}"
        ));
        cx.spawn(async move |this, cx| {
            let (layers, base_wall) = cx
                .background_executor()
                .spawn(async move {
                    let layers: Vec<(usize, WallLayer)> = recipes
                        .into_iter()
                        .map(|(index, recipe)| {
                            (index, render_wall_environment(&recipe, brightness))
                        })
                        .collect();
                    (layers, build_still_base_wall(brightness))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.wall_rebuild_epoch != epoch
                    || this.photo_collection_epoch != collection_epoch
                {
                    return;
                }
                for (index, layer) in layers {
                    if let Some(slot) = this.environments.get_mut(index) {
                        *slot = Some(layer);
                    }
                }
                this.base_wall = Some(base_wall);
                let desired = if this.settings.committed.dynamic_color {
                    this.environments.get(this.index).cloned().flatten()
                } else {
                    this.base_wall.clone()
                };
                if let Some(wall) = desired {
                    this.begin_wall_transition(wall, cx);
                }
                trace(&format!(
                    "wall_rebuild_ready layers={layer_count} brightness={brightness:.3} elapsed_ms={:.3}",
                    started.elapsed().as_secs_f64() * 1000.0
                ));
                cx.notify();
            });
        })
        .detach();
    }
}
