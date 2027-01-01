use super::*;

impl StillApp {
    pub(crate) fn nav_wallpaper_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.wallpaper_open {
            return;
        }
        self.album_open = false;
        self.release_album_assets("leave_album");
        self.album_salon = None;
        self.salon_page = 0;
        self.reset_album_paging();
        self.photo_transition = None;
        self.clear_thumbnail_hover();
        self.cancel_hdr_original_preview("wallpaper_entry");
        self.stop_motion_playback("wallpaper", cx);
        self.clear_zoom_for_new_photo();
        self.raw_details_open = false;
        self.motion_details_open = false;
        self.wallpaper_open = true;
        self.wallpaper_detail_open = false;
        self.wallpaper_detail_index = 0;
        self.wallpaper_hovered = None;
        self.wallpaper_download_feedback = None;
        self.wallpaper_upload_feedback = None;
        if self.wallpaper_source == wallpaper::WallpaperSource::Curated {
            self.request_wallpaper_frames("wallpaper_entry", cx);
        } else {
            self.request_qiniu(false, cx);
        }
        self.ensure_ambient_ticker(cx);
        trace("nav_wallpaper_opened surface=exhibition");
        self.persist_session();
        cx.notify();
    }

    pub(crate) fn wallpaper_card_click(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.wallpapers.len() {
            return;
        }
        self.wallpaper_detail_open = true;
        self.wallpaper_detail_index = index;
        self.wallpaper_hovered = None;
        self.wallpaper_download_hovered = false;
        self.wallpaper_download_feedback = None;
        self.wallpaper_detail_direction = 0;
        self.wallpaper_detail_animation = self.wallpaper_detail_animation.wrapping_add(1);
        trace(&format!(
            "wallpaper_detail_opened index={index} motion={} direction=fade",
            self.wallpaper_detail_animation
        ));
        cx.notify();
    }

    pub(super) fn set_wallpaper_scope(
        &mut self,
        device: wallpaper::WallpaperDevice,
        source: wallpaper::WallpaperSource,
        cx: &mut Context<Self>,
    ) {
        if self.wallpaper_device == device && self.wallpaper_source == source {
            return;
        }
        if self.wallpaper_device != device {
            self.wallpaper_phone_home = true;
        }
        self.wallpaper_device = device;
        self.wallpaper_source = source;
        self.wallpaper_gallery_page = 0;
        self.wallpaper_page_direction = 0;
        self.wallpaper_page_animation = self.wallpaper_page_animation.wrapping_add(1);
        self.wallpaper_detail_open = false;
        self.wallpaper_hovered = None;
        self.wallpaper_download_hovered = false;
        self.wallpaper_download_feedback = None;
        self.reset_qiniu_detail_state();
        trace(&format!(
            "wallpaper_scope_changed device={} source={}",
            match device {
                wallpaper::WallpaperDevice::Desktop => "desktop",
                wallpaper::WallpaperDevice::Phone => "phone",
            },
            match source {
                wallpaper::WallpaperSource::Curated => "curated",
                wallpaper::WallpaperSource::Online => "online",
            }
        ));
        if source == wallpaper::WallpaperSource::Online {
            self.request_qiniu(false, cx);
        } else {
            // Results that arrive after leaving the online shelf remain stale.
            self.qiniu_generation = self.qiniu_generation.wrapping_add(1);
            self.qiniu_loading = false;
            self.qiniu_query = None;
            // Local curated cards are the only consumer of the built-in
            // wallpaper frames; warm them when that shelf is actually selected.
            self.request_wallpaper_frames("curated_scope", cx);
        }
        cx.notify();
    }

    pub(crate) fn wallpaper_device_desktop_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_wallpaper_scope(
            wallpaper::WallpaperDevice::Desktop,
            self.wallpaper_source,
            cx,
        );
    }

    pub(super) fn set_wallpaper_ratio(
        &mut self,
        ratio: wallpaper::WallpaperRatio,
        cx: &mut Context<Self>,
    ) {
        if self.wallpaper_ratio == ratio {
            return;
        }
        self.wallpaper_ratio = ratio;
        self.wallpaper_gallery_page = 0;
        self.wallpaper_hovered = None;
        self.wallpaper_download_hovered = false;
        self.wallpaper_download_feedback = None;
        self.wallpaper_page_direction = 0;
        self.wallpaper_page_animation = self.wallpaper_page_animation.wrapping_add(1);
        trace(&format!("wallpaper_ratio_changed ratio={}", ratio.label()));
        if self.wallpaper_source == wallpaper::WallpaperSource::Online {
            self.request_qiniu(false, cx);
        }
        cx.notify();
    }

    pub(super) fn reset_qiniu_detail_state(&mut self) {
        self.qiniu_detail_generation = self.qiniu_detail_generation.wrapping_add(1);
        self.qiniu_detail_image = None;
        self.qiniu_detail_bytes = None;
        self.qiniu_detail_loading = false;
        self.qiniu_detail_error = None;
        if self.qiniu_download_generation.take().is_some() {
            self.wallpaper_download_pending = None;
        }
        self.wallpaper_download_hovered = false;
        self.wallpaper_download_feedback = None;
    }

    pub(super) fn request_qiniu(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.wallpaper_source != wallpaper::WallpaperSource::Online {
            return;
        }
        let device = self.wallpaper_device;
        let phone_category = self
            .wallpaper_phone_category
            .min(qiniu::phone_categories().len() - 1);
        let page = self.wallpaper_gallery_page;
        let desktop_home =
            device == wallpaper::WallpaperDevice::Desktop && self.wallpaper_phone_home;
        let desktop_carousel = device == wallpaper::WallpaperDevice::Desktop
            && !self.wallpaper_phone_home
            && self.wallpaper_detail_open;
        let phone_home = device == wallpaper::WallpaperDevice::Phone && self.wallpaper_phone_home;
        let phone_carousel = device == wallpaper::WallpaperDevice::Phone
            && !self.wallpaper_phone_home
            && self.wallpaper_detail_open;
        let carousel_center = self.wallpaper_detail_index;
        let catalog_key = if device == wallpaper::WallpaperDevice::Desktop {
            qiniu::desktop_catalog_key(phone_category)
        } else {
            qiniu::catalog_key(device, phone_category)
        };
        let key = if desktop_home {
            qiniu::desktop_home_key().to_owned()
        } else if desktop_carousel {
            qiniu::desktop_carousel_key(phone_category, carousel_center)
        } else if phone_home {
            qiniu::phone_home_key().to_owned()
        } else if phone_carousel {
            qiniu::phone_carousel_key(phone_category, carousel_center)
        } else {
            qiniu::query_key(device, phone_category, page)
        };
        if !force
            && self.qiniu_query.as_deref() == Some(key.as_str())
            && !self.qiniu_loading
            && self.qiniu_error.is_none()
        {
            return;
        }
        // Rotating inside one category keeps both metadata and already-resident
        // previews; only the shifted seven-slot window is refreshed.
        let preserve_catalog = !(phone_home || desktop_home)
            && !self.qiniu_items.is_empty()
            && self
                .qiniu_query
                .as_deref()
                .is_some_and(|query| query.starts_with(&(catalog_key.clone() + "/carousel=")));
        self.reset_qiniu_detail_state();
        self.qiniu_generation = self.qiniu_generation.wrapping_add(1);
        let generation = self.qiniu_generation;
        self.qiniu_query = Some(key.to_owned());
        self.qiniu_loading = true;
        self.qiniu_error = None;
        if preserve_catalog {
            if !(phone_carousel || desktop_carousel) {
                for frame in &mut self.qiniu_frames {
                    *frame = None;
                }
            }
        } else {
            self.qiniu_items.clear();
            self.qiniu_frames.clear();
        }
        let loaded_preview_mask: Vec<bool> =
            if (phone_carousel || desktop_carousel) && preserve_catalog {
                self.qiniu_frames.iter().map(Option::is_some).collect()
            } else {
                Vec::new()
            };
        trace(&format!(
            "qiniu_view_begin key={key} force={force} category={phone_category} page={page}"
        ));
        cx.spawn(async move |this, cx| {
            // Reqwest's blocking client owns its own connection thread and can
            // wait up to 30 seconds. Keep that wait on a dedicated OS thread
            // instead of parking a GPUI background worker for the whole fetch.
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let result = match std::thread::Builder::new()
                .name("still-qiniu-view".into())
                .spawn(move || {
                    let result = if desktop_home {
                        qiniu::fetch_desktop_home()
                    } else if desktop_carousel {
                        qiniu::fetch_desktop_carousel(
                            phone_category,
                            carousel_center,
                            &loaded_preview_mask,
                        )
                    } else if phone_home {
                        qiniu::fetch_phone_home()
                    } else if phone_carousel {
                        qiniu::fetch_phone_carousel(
                            phone_category,
                            carousel_center,
                            &loaded_preview_mask,
                        )
                    } else {
                        qiniu::fetch_view(device, phone_category, page)
                    };
                    let _ = sender.send(result);
                }) {
                Ok(_) => loop {
                    match receiver.try_recv() {
                        Ok(result) => break result,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(15))
                                .await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            break Err(tr("在线壁纸传输线程意外结束。").to_owned());
                        }
                    }
                },
                Err(error) => Err(tfmt(
                    "无法启动在线壁纸网络线程：{error}",
                    &[("error", &error)],
                )),
            };
            let _ = this.update(cx, |this, cx| {
                if this.qiniu_generation != generation {
                    return;
                }
                this.qiniu_loading = false;
                match result {
                    Ok(payload) => {
                        trace(&format!(
                            "qiniu_view_ready items={} frames={}",
                            payload.items.len(),
                            payload.frames.iter().flatten().count()
                        ));
                        this.qiniu_items = payload.items;
                        if (phone_carousel || desktop_carousel) && preserve_catalog {
                            for (position, frame) in payload.frames.into_iter().enumerate() {
                                if let Some(frame) = frame
                                    && let Some(slot) = this.qiniu_frames.get_mut(position)
                                {
                                    *slot = Some(frame);
                                }
                            }
                        } else {
                            this.qiniu_frames = payload.frames;
                        }
                        this.qiniu_error = None;
                        if phone_carousel || desktop_carousel {
                            this.request_qiniu_detail(cx);
                        }
                    }
                    Err(error) => {
                        trace(&format!("qiniu_view_error {error}"));
                        this.qiniu_items.clear();
                        this.qiniu_frames.clear();
                        this.qiniu_error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Retries the gallery request after the online wallpaper view failed or came back
    /// empty. Kept separate from the detail retry so an open detail view does
    /// not replace the tuned expression used by the gallery state card.
    pub(crate) fn qiniu_retry_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_qiniu(true, cx);
    }

    /// A category cover opens its complete image collection directly in the
    /// circular viewer. No intermediate thumbnail grid is shown.
    pub(crate) fn wallpaper_phone_category_open_click(
        &mut self,
        category: usize,
        cx: &mut Context<Self>,
    ) {
        let (categories, device_name) = match self.wallpaper_device {
            wallpaper::WallpaperDevice::Desktop => (qiniu::desktop_categories(), "desktop"),
            wallpaper::WallpaperDevice::Phone => (qiniu::phone_categories(), "phone"),
        };
        if self.wallpaper_source != wallpaper::WallpaperSource::Online
            || !self.wallpaper_phone_home
            || category >= categories.len()
        {
            return;
        }
        self.wallpaper_phone_category = category;
        self.wallpaper_phone_home = false;
        self.wallpaper_gallery_page = 0;
        self.wallpaper_detail_open = true;
        self.wallpaper_detail_index = 0;
        self.wallpaper_detail_direction = 0;
        self.wallpaper_detail_animation = self.wallpaper_detail_animation.wrapping_add(1);
        self.wallpaper_hovered = None;
        self.reset_qiniu_detail_state();
        trace(&format!(
            "qiniu_{device_name}_category_opened category={category} name={}",
            categories[category]
        ));
        self.request_qiniu(false, cx);
        cx.notify();
    }

    /// Legacy single-item entry retained for the dormant desktop/old-grid
    /// render helpers; the active phone home opens whole categories above.
    pub(crate) fn qiniu_card_click(&mut self, position: usize, cx: &mut Context<Self>) {
        if self.wallpaper_source != wallpaper::WallpaperSource::Online
            || position >= self.qiniu_items.len()
        {
            return;
        }
        self.reset_qiniu_detail_state();
        self.wallpaper_detail_open = true;
        self.wallpaper_detail_index = position;
        self.wallpaper_hovered = None;
        self.request_qiniu_detail(cx);
        cx.notify();
    }

    /// Rotate the phone cover-flow. All four previews on the current category
    /// page are already resident, so the motion is immediate; only the active
    /// original is requested again for download verification.
    pub(crate) fn qiniu_detail_select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.wallpaper_source != wallpaper::WallpaperSource::Online
            || !self.wallpaper_detail_open
        {
            return;
        }
        let total = self.qiniu_items.len();
        if index >= total || self.wallpaper_detail_index == index {
            return;
        }
        let old = self.wallpaper_detail_index.min(total - 1);
        let forward = (index + total - old) % total;
        self.wallpaper_detail_direction = if forward <= total - forward { 1 } else { -1 };
        self.wallpaper_detail_animation = self.wallpaper_detail_animation.wrapping_add(1);
        self.wallpaper_detail_index = index;
        self.wallpaper_hovered = None;
        self.reset_qiniu_detail_state();
        trace(&format!(
            "qiniu_detail_index={index} source=carousel motion={} direction={}",
            self.wallpaper_detail_animation, self.wallpaper_detail_direction
        ));
        self.request_qiniu(false, cx);
        cx.notify();
    }

    pub(super) fn request_qiniu_detail(&mut self, cx: &mut Context<Self>) {
        if self.wallpaper_source != wallpaper::WallpaperSource::Online
            || !self.wallpaper_detail_open
            || self.qiniu_detail_loading
            || self.qiniu_detail_image.is_some()
        {
            return;
        }
        let position = self.wallpaper_detail_index;
        let Some(item) = self.qiniu_items.get(position).cloned() else {
            self.qiniu_detail_error = Some(tr("这张自托管壁纸已不在当前列表中。").to_owned());
            return;
        };
        let item_id = item.id.clone();
        self.qiniu_detail_generation = self.qiniu_detail_generation.wrapping_add(1);
        let generation = self.qiniu_detail_generation;
        self.qiniu_detail_loading = true;
        self.qiniu_detail_error = None;
        self.qiniu_detail_image = None;
        self.qiniu_detail_bytes = None;
        self.wallpaper_download_hovered = false;
        self.wallpaper_download_feedback = None;
        trace(&format!(
            "qiniu_detail_begin index={position} id={item_id} source=self_hosted"
        ));
        cx.spawn(async move |this, cx| {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let result = match std::thread::Builder::new()
                .name("still-qiniu-detail".into())
                .spawn(move || {
                    let _ = sender.send(qiniu::fetch_original(&item));
                }) {
                Ok(_) => loop {
                    match receiver.try_recv() {
                        Ok(result) => break result,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(15))
                                .await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            break Err(tr("壁纸详情传输线程意外结束。").to_owned());
                        }
                    }
                },
                Err(error) => Err(tfmt(
                    "无法启动壁纸详情网络线程：{error}",
                    &[("error", &error)],
                )),
            };
            let _ = this.update(cx, |this, cx| {
                if this.qiniu_detail_generation != generation {
                    return;
                }
                let current = this.wallpaper_detail_open
                    && this.wallpaper_source == wallpaper::WallpaperSource::Online
                    && this.wallpaper_detail_index == position
                    && this
                        .qiniu_items
                        .get(position)
                        .is_some_and(|entry| entry.id == item_id);
                if !current {
                    return;
                }
                this.qiniu_detail_loading = false;
                match result {
                    Ok(original) => {
                        trace(&format!(
                            "qiniu_detail_ready index={position} id={item_id} bytes={}",
                            original.bytes.len()
                        ));
                        this.qiniu_detail_image = Some((position, original.image));
                        this.qiniu_detail_bytes = Some(original.bytes);
                        this.qiniu_detail_error = None;
                    }
                    Err(error) => {
                        trace(&format!(
                            "qiniu_detail_error index={position} id={item_id} {error}"
                        ));
                        this.qiniu_detail_image = None;
                        this.qiniu_detail_bytes = None;
                        this.qiniu_detail_error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[allow(dead_code)]
    pub(crate) fn qiniu_detail_retry_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_qiniu_detail(cx);
    }

    pub(crate) fn qiniu_download_click(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.wallpaper_download_pending.is_some()
            || self.wallpaper_source != wallpaper::WallpaperSource::Online
            || !self.wallpaper_detail_open
            || self.wallpaper_detail_index != index
            || (self.wallpaper_device == wallpaper::WallpaperDevice::Desktop
                && self.qiniu_detail_image.as_ref().map(|(ready, _)| *ready) != Some(index))
        {
            return;
        }
        let Some(item) = self.qiniu_items.get(index).cloned() else {
            return;
        };
        let detail_generation = self.qiniu_detail_generation;
        if let Some(override_dir) = std::env::var_os("STILL_WALLPAPER_DOWNLOAD_DIR") {
            let directory = PathBuf::from(override_dir);
            if !directory.as_os_str().is_empty() {
                self.wallpaper_download_pending = Some(index);
                self.qiniu_download_generation = Some(detail_generation);
                self.wallpaper_download_feedback = None;
                trace(&format!(
                    "qiniu_download_directory_selected index={index} id={} path={} source=test_override",
                    item.id,
                    directory.display()
                ));
                let cached = self.qiniu_detail_bytes.clone();
                self.begin_qiniu_download(index, item, detail_generation, cached, directory, cx);
                return;
            }
        }
        self.wallpaper_download_pending = Some(index);
        self.qiniu_download_generation = Some(detail_generation);
        self.wallpaper_download_feedback = None;
        trace(&format!(
            "qiniu_download_dialog_requested index={index} id={}",
            item.id
        ));
        cx.notify();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(tr("选择在线壁纸下载文件夹"))),
        });
        cx.spawn(async move |this, cx| {
            let chosen = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                _ => {
                    let _ = this.update(cx, |this, cx| {
                        if this.qiniu_download_generation == Some(detail_generation)
                            && this.qiniu_detail_generation == detail_generation
                        {
                            this.qiniu_download_generation = None;
                            this.wallpaper_download_pending = None;
                            this.set_wallpaper_download_feedback(index, false, cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let Some(directory) = chosen else {
                let _ = this.update(cx, |this, cx| {
                    if this.qiniu_download_generation == Some(detail_generation)
                        && this.qiniu_detail_generation == detail_generation
                    {
                        this.qiniu_download_generation = None;
                        this.wallpaper_download_pending = None;
                        cx.notify();
                    }
                });
                return;
            };
            trace(&format!(
                "qiniu_download_directory_selected index={index} id={} path={}",
                item.id,
                directory.display()
            ));
            let _ = this.update(cx, |this, cx| {
                if this.qiniu_download_generation != Some(detail_generation)
                    || this.qiniu_detail_generation != detail_generation
                {
                    return;
                }
                let cached = this.qiniu_detail_bytes.clone();
                this.begin_qiniu_download(index, item, detail_generation, cached, directory, cx);
            });
        })
        .detach();
    }

    pub(super) fn begin_qiniu_download(
        &mut self,
        index: usize,
        item: qiniu::QiniuItem,
        detail_generation: u64,
        cached_bytes: Option<Arc<Vec<u8>>>,
        directory: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let item_id = item.id.clone();
        let target_directory = directory.clone();
        let bytes_source = if cached_bytes.is_some() {
            "detail_memory"
        } else {
            "verified_self_hosted_original"
        };
        trace(&format!(
            "qiniu_download_begin index={index} id={item_id} source={bytes_source}"
        ));
        cx.spawn(async move |this, cx| {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let result = match std::thread::Builder::new()
                .name("still-qiniu-download".into())
                .spawn(move || {
                    let result = (|| {
                        let bytes = match cached_bytes {
                            Some(bytes) => bytes,
                            None => qiniu::fetch_original_bytes(&item)?,
                        };
                        qiniu::save_original_to_directory(
                            bytes.as_slice(),
                            &item,
                            &target_directory,
                        )
                    })();
                    let _ = sender.send(result);
                }) {
                Ok(_) => loop {
                    match receiver.try_recv() {
                        Ok(result) => break result,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(15))
                                .await;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            break Err(tr("壁纸下载线程意外结束。").to_owned());
                        }
                    }
                },
                Err(error) => Err(tfmt("无法启动壁纸下载线程：{error}", &[("error", &error)])),
            };
            let _ = this.update(cx, |this, cx| {
                if this.qiniu_download_generation != Some(detail_generation)
                    || this.qiniu_detail_generation != detail_generation
                {
                    return;
                }
                this.qiniu_download_generation = None;
                this.wallpaper_download_pending = None;
                match result {
                    Ok(path) => {
                        trace(&format!(
                            "qiniu_download_ok index={index} id={item_id} directory={} path={}",
                            directory.display(),
                            path.display()
                        ));
                        this.set_wallpaper_download_feedback(index, true, cx);
                    }
                    Err(error) => {
                        trace(&format!(
                            "qiniu_download_failed index={index} id={item_id} error={error}"
                        ));
                        this.set_wallpaper_download_feedback(index, false, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn wallpaper_ratio_16_9_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_wallpaper_ratio(wallpaper::WallpaperRatio::Wide16x9, cx);
    }

    pub(crate) fn wallpaper_ratio_21_9_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_wallpaper_ratio(wallpaper::WallpaperRatio::Ultra21x9, cx);
    }

    pub(crate) fn wallpaper_device_phone_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_wallpaper_scope(wallpaper::WallpaperDevice::Phone, self.wallpaper_source, cx);
    }

    pub(crate) fn wallpaper_phone_category_click(
        &mut self,
        category: usize,
        cx: &mut Context<Self>,
    ) {
        if self.wallpaper_source != wallpaper::WallpaperSource::Online
            || self.wallpaper_device != wallpaper::WallpaperDevice::Phone
            || category >= qiniu::phone_categories().len()
            || category == self.wallpaper_phone_category
        {
            return;
        }
        self.wallpaper_phone_category = category;
        self.wallpaper_gallery_page = 0;
        self.wallpaper_page_direction = 0;
        self.wallpaper_page_animation = self.wallpaper_page_animation.wrapping_add(1);
        self.wallpaper_hovered = None;
        self.wallpaper_download_feedback = None;
        self.reset_qiniu_detail_state();
        trace(&format!(
            "wallpaper_phone_category_changed category={category} name={}",
            qiniu::phone_categories()[category]
        ));
        self.request_qiniu(false, cx);
        cx.notify();
    }

    pub(crate) fn wallpaper_source_curated_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_wallpaper_scope(
            self.wallpaper_device,
            wallpaper::WallpaperSource::Curated,
            cx,
        );
    }

    pub(crate) fn wallpaper_source_online_click(
        &mut self,
        _: &ClickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_wallpaper_scope(
            self.wallpaper_device,
            wallpaper::WallpaperSource::Online,
            cx,
        );
    }

    /// Opens the newly added online phone shelf explicitly from the original
    /// local gallery. The online source never takes over the default entry.
    pub(crate) fn wallpaper_open_online_phone_click(&mut self, cx: &mut Context<Self>) {
        self.set_wallpaper_scope(
            wallpaper::WallpaperDevice::Phone,
            wallpaper::WallpaperSource::Online,
            cx,
        );
    }

    /// Returns from the independent online shelf to the original four-card
    /// "山海之间" gallery and its circular cover-flow detail view.
    pub(crate) fn wallpaper_return_curated_click(&mut self, cx: &mut Context<Self>) {
        self.set_wallpaper_scope(
            wallpaper::WallpaperDevice::Desktop,
            wallpaper::WallpaperSource::Curated,
            cx,
        );
    }

    pub(crate) fn download_wallpaper_click(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.wallpaper_download_pending.is_some() {
            return;
        }
        let Some(entry) = self.wallpapers.get(index).cloned() else {
            return;
        };
        if let Some(override_dir) = std::env::var_os("STILL_WALLPAPER_DOWNLOAD_DIR") {
            let directory = PathBuf::from(override_dir);
            if !directory.as_os_str().is_empty() {
                self.wallpaper_download_pending = Some(index);
                self.wallpaper_download_feedback = None;
                trace(&format!(
                    "wallpaper_download_directory_selected index={index} path={} source=test_override",
                    directory.display()
                ));
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let target_directory = directory.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            wallpaper::copy_wallpaper_to_directory(&entry, &target_directory)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        this.wallpaper_download_pending = None;
                        match result {
                            Ok(path) => {
                                trace(&format!(
                                    "wallpaper_download_ok index={index} directory={} path={}",
                                    directory.display(),
                                    path.display()
                                ));
                                this.set_wallpaper_download_feedback(index, true, cx);
                            }
                            Err(error) => {
                                trace(&format!(
                                    "wallpaper_download_failed index={index} error={error}"
                                ));
                                this.set_wallpaper_download_feedback(index, false, cx);
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
                return;
            }
        }
        self.wallpaper_download_pending = Some(index);
        self.wallpaper_download_feedback = None;
        trace(&format!(
            "wallpaper_download_dialog_requested index={index}"
        ));
        cx.notify();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(tr("选择壁纸下载文件夹"))),
        });
        cx.spawn(async move |this, cx| {
            let chosen = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => {
                    trace(&format!("wallpaper_download_cancelled index={index}"));
                    let _ = this.update(cx, |this, cx| {
                        this.wallpaper_download_pending = None;
                        cx.notify();
                    });
                    return;
                }
                _ => {
                    trace(&format!("wallpaper_download_dialog_failed index={index}"));
                    let _ = this.update(cx, |this, cx| {
                        this.wallpaper_download_pending = None;
                        this.set_wallpaper_download_feedback(index, false, cx);
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(directory) = chosen else {
                return;
            };
            trace(&format!(
                "wallpaper_download_directory_selected index={index} path={}",
                directory.display()
            ));
            let target_directory = directory.clone();
            let result =
                cx.background_executor()
                    .spawn(async move {
                        wallpaper::copy_wallpaper_to_directory(&entry, &target_directory)
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                this.wallpaper_download_pending = None;
                match result {
                    Ok(path) => {
                        trace(&format!(
                            "wallpaper_download_ok index={index} directory={} path={}",
                            directory.display(),
                            path.display()
                        ));
                        this.set_wallpaper_download_feedback(index, true, cx);
                    }
                    Err(error) => {
                        trace(&format!(
                            "wallpaper_download_failed index={index} error={error}"
                        ));
                        this.set_wallpaper_download_feedback(index, false, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn wallpaper_upload_click(&mut self, cx: &mut Context<Self>) {
        if !self.wallpaper_developer_mode || self.wallpaper_uploading {
            return;
        }
        if let Some(override_files) = std::env::var_os("STILL_WALLPAPER_UPLOAD_FILES") {
            let paths: Vec<PathBuf> = std::env::split_paths(&override_files)
                .filter(|path| !path.as_os_str().is_empty())
                .collect();
            if paths.is_empty() {
                self.wallpaper_upload_feedback = Some((tr("未选择壁纸").to_owned(), false));
                trace("wallpaper_upload_cancelled");
                cx.notify();
                return;
            }
            trace(&format!(
                "wallpaper_upload_files_selected count={} source=test_override",
                paths.len()
            ));
            self.start_wallpaper_upload(paths, cx);
            return;
        }
        self.wallpaper_uploading = true;
        self.wallpaper_upload_feedback = None;
        trace("wallpaper_upload_dialog_requested");
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(tr("选择要上传的壁纸"))),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => paths,
                Ok(Ok(_)) => {
                    trace("wallpaper_upload_cancelled");
                    let _ = this.update(cx, |this, cx| {
                        this.wallpaper_uploading = false;
                        cx.notify();
                    });
                    return;
                }
                _ => {
                    trace("wallpaper_upload_dialog_failed");
                    let _ = this.update(cx, |this, cx| {
                        this.wallpaper_uploading = false;
                        this.wallpaper_upload_feedback =
                            Some((tr("无法打开文件选择器").to_owned(), false));
                        cx.notify();
                    });
                    return;
                }
            };
            trace(&format!(
                "wallpaper_upload_files_selected count={}",
                paths.len()
            ));
            let _ = this.update(cx, |this, cx| {
                // The dialog phase owns the busy flag while the native picker
                // is open. Hand ownership to the import task before invoking
                // its re-entry guard.
                this.wallpaper_uploading = false;
                this.start_wallpaper_upload(paths, cx);
            });
        })
        .detach();
    }

    pub(super) fn start_wallpaper_upload(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.wallpaper_uploading {
            return;
        }
        self.wallpaper_uploading = true;
        self.wallpaper_upload_feedback = None;
        cx.notify();
        let mut library = self.wallpaper_library.clone();
        cx.spawn(async move |this, cx| {
            let (library, report) = cx
                .background_executor()
                .spawn(async move {
                    let report = library.import_paths(&paths);
                    (library, report)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.wallpaper_uploading = false;
                this.wallpaper_library = library;
                let entries = this.wallpaper_library.entries();
                let added = report.frames.len();
                let skipped = report.skipped.len();
                for (name, error) in &report.skipped {
                    trace(&format!(
                        "wallpaper_upload_skipped name={name} error={error}"
                    ));
                }
                this.wallpaper_frames
                    .extend(report.frames.into_iter().map(Some));
                this.wallpapers = entries;
                debug_assert_eq!(this.wallpapers.len(), this.wallpaper_frames.len());
                if added > 0 {
                    let last = this.wallpapers.len().saturating_sub(1);
                    let visible = wallpaper::visible_wallpaper_indices(this);
                    let last_position =
                        visible.iter().position(|index| *index == last).unwrap_or(0);
                    let target_page = last_position / this.wallpaper_device.page_size();
                    if target_page != this.wallpaper_gallery_page {
                        this.wallpaper_page_direction = 1;
                        this.wallpaper_page_animation =
                            this.wallpaper_page_animation.wrapping_add(1);
                    }
                    this.wallpaper_gallery_page = target_page;
                    this.wallpaper_detail_open = false;
                    this.wallpaper_hovered = None;
                    this.wallpaper_download_feedback = None;
                }
                let message = match (added, skipped) {
                    (0, 0) => tr("未选择壁纸").to_owned(),
                    (0, count) => tfmt("上传失败 · 跳过 {count} 张", &[("count", &count)]),
                    (count, 0) => tfmt("已上传 {count} 张", &[("count", &count)]),
                    (count, failed) => tfmt(
                        "已上传 {count} 张 · 跳过 {failed} 张",
                        &[("count", &count), ("failed", &failed)],
                    ),
                };
                trace(&format!(
                    "wallpaper_upload_done imported={added} skipped={skipped} total={} page={}",
                    wallpaper::visible_wallpaper_indices(this).len(),
                    this.wallpaper_gallery_page
                ));
                this.wallpaper_upload_feedback = Some((message, added > 0));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn wallpaper_page_previous_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_wallpaper_page(false, cx);
    }

    pub(crate) fn wallpaper_page_next_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_wallpaper_page(true, cx);
    }

    pub(super) fn step_wallpaper_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let visible_count = if self.wallpaper_source == wallpaper::WallpaperSource::Online {
            self.qiniu_items.len()
        } else {
            wallpaper::visible_wallpaper_indices(self).len()
        };
        let pages = visible_count
            .div_ceil(self.wallpaper_device.page_size())
            .max(1);
        let current = self.wallpaper_gallery_page.min(pages - 1);
        let next = if forward {
            (current + 1).min(pages - 1)
        } else {
            current.saturating_sub(1)
        };
        if next != current {
            self.wallpaper_gallery_page = next;
            self.wallpaper_page_direction = if forward { 1 } else { -1 };
            self.wallpaper_page_animation = self.wallpaper_page_animation.wrapping_add(1);
            self.wallpaper_hovered = None;
            self.wallpaper_download_feedback = None;
            trace(&format!(
                "wallpaper_gallery_page={} pages={} motion={} direction={}",
                next + 1,
                pages,
                self.wallpaper_page_animation,
                self.wallpaper_page_direction
            ));
            if self.wallpaper_source == wallpaper::WallpaperSource::Online {
                self.request_qiniu(false, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn wallpaper_back_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_wallpaper_detail("back", cx);
    }

    pub(super) fn close_wallpaper_detail(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        if self.wallpaper_source == wallpaper::WallpaperSource::Online && !self.wallpaper_phone_home
        {
            self.wallpaper_detail_open = false;
            self.wallpaper_phone_home = true;
            self.wallpaper_hovered = None;
            self.reset_qiniu_detail_state();
            trace(&format!("wallpaper_detail_closed reason={reason}"));
            self.request_qiniu(false, cx);
            cx.notify();
            return;
        }
        if self.wallpaper_source != wallpaper::WallpaperSource::Online {
            let visible = wallpaper::visible_wallpaper_indices(self);
            let position = visible
                .iter()
                .position(|index| *index == self.wallpaper_detail_index)
                .unwrap_or(0);
            self.wallpaper_gallery_page = position / self.wallpaper_device.page_size();
        }
        self.wallpaper_detail_open = false;
        self.wallpaper_hovered = None;
        trace(&format!("wallpaper_detail_closed reason={reason}"));
        cx.notify();
    }

    pub(crate) fn wallpaper_detail_select(&mut self, index: usize, cx: &mut Context<Self>) {
        let visible = wallpaper::visible_wallpaper_indices(self);
        let Some(target_position) = visible.iter().position(|candidate| *candidate == index) else {
            return;
        };
        let total = visible.len();
        let current_position = visible
            .iter()
            .position(|candidate| *candidate == self.wallpaper_detail_index)
            .unwrap_or(0);
        let forward = (target_position + total - current_position % total) % total;
        self.wallpaper_detail_direction = if forward == 0 {
            0
        } else if forward <= total - forward {
            1
        } else {
            -1
        };
        self.wallpaper_detail_animation = self.wallpaper_detail_animation.wrapping_add(1);
        self.wallpaper_detail_index = index;
        self.wallpaper_download_hovered = false;
        self.wallpaper_download_feedback = None;
        trace(&format!(
            "wallpaper_detail_index={index} source=select motion={} direction={}",
            self.wallpaper_detail_animation, self.wallpaper_detail_direction
        ));
        cx.notify();
    }

    pub(crate) fn on_wallpaper_hover(
        &mut self,
        index: usize,
        hovered: &bool,
        cx: &mut Context<Self>,
    ) {
        let next = if *hovered {
            Some(index)
        } else if self.wallpaper_hovered == Some(index) {
            None
        } else {
            return;
        };
        if self.wallpaper_hovered != next {
            self.wallpaper_hovered = next;
            trace(&format!(
                "wallpaper_hover index={index} entered={}",
                hovered
            ));
            cx.notify();
        }
    }

    pub(super) fn set_wallpaper_download_feedback(
        &mut self,
        index: usize,
        success: bool,
        cx: &mut Context<Self>,
    ) {
        self.wallpaper_download_feedback_generation =
            self.wallpaper_download_feedback_generation.wrapping_add(1);
        let generation = self.wallpaper_download_feedback_generation;
        self.wallpaper_download_feedback = Some((index, success));
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(WALLPAPER_DOWNLOAD_FEEDBACK_DURATION)
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.wallpaper_download_feedback_generation != generation {
                    return;
                }
                this.wallpaper_download_feedback = None;
                trace(&format!(
                    "wallpaper_download_feedback_timeout index={index}"
                ));
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn on_wallpaper_download_hover(&mut self, hovered: &bool, cx: &mut Context<Self>) {
        if *hovered && !self.wallpaper_detail_open {
            return;
        }
        if self.wallpaper_download_hovered == *hovered {
            return;
        }
        self.wallpaper_download_hovered = *hovered;
        let feedback_cleared = self.wallpaper_download_pending.is_none();
        if feedback_cleared {
            // Success/failure belongs only to the focus session that produced
            // it. Leaving off or re-entering without a pending click restores
            // the original idle glass instead of carrying feedback forward.
            self.wallpaper_download_feedback = None;
        }
        trace(&format!(
            "wallpaper_download_hover hovered={hovered} feedback_cleared={}",
            feedback_cleared
        ));
        cx.notify();
    }

    pub(crate) fn warm_wallpaper_frames(&mut self, cx: &mut Context<Self>) {
        // The original local gallery is the default wallpaper entry again.
        if self.wallpaper_source != wallpaper::WallpaperSource::Curated {
            return;
        }
        self.request_wallpaper_frames("post_first_frame", cx);
    }

    pub(super) fn request_wallpaper_frames(
        &mut self,
        trigger: &'static str,
        cx: &mut Context<Self>,
    ) {
        let total = self.wallpapers.len();
        if total == 0
            || self.wallpaper_frames_loading
            || self.wallpaper_frames.iter().all(|frame| frame.is_some())
        {
            return;
        }
        self.wallpaper_frames_loading = true;
        let started = Instant::now();
        let entries = self.wallpapers.clone();
        trace(&format!(
            "wallpaper_frames_begin count={} trigger={trigger}",
            total
        ));
        cx.spawn(async move |this, cx| {
            let frames = cx
                .background_executor()
                .spawn(async move { wallpaper::decode_wallpaper_frames(&entries) })
                .await;
            let ready = frames.iter().filter(|frame| frame.is_some()).count();
            let _ = this.update(cx, |this, cx| {
                this.wallpaper_frames_loading = false;
                for (slot, frame) in this.wallpaper_frames.iter_mut().zip(frames) {
                    if frame.is_some() {
                        *slot = frame;
                    }
                }
                trace(&format!("wallpaper_frames_ready count={ready}/{}", total));
                if ready < total {
                    trace(&format!(
                        "wallpaper_frames_placeholder count={}",
                        total - ready
                    ));
                }
                if this.wallpaper_open {
                    cx.notify();
                }
            });
        })
        .detach();
        if trace_enabled() {
            trace(&format!(
                "wallpaper_frames_scheduled elapsed_ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.0
            ));
        }
    }
}
