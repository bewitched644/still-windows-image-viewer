use super::*;

impl StillApp {
    /// Album wall and covers are loaded only when the album is entered; ordinary
    /// photo viewing never pays their retained texture memory or idle decode.
    pub(super) fn request_album_wall_assets(&mut self, cx: &mut Context<Self>) {
        self.begin_album_wall_assets("album_entry", cx);
    }

    /// Starts the one-time native PNG decode on the GPUI worker. Album entry
    /// calls this as a fallback if the post-first-frame warm-up has not begun
    /// or has failed. The 2752 x 1536 wall and six dedicated portrait
    /// covers are prepared together off the UI thread and retained in memory.
    pub(super) fn begin_album_wall_assets(
        &mut self,
        trigger: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.album_wall.is_some() || self.album_wall_loading {
            return;
        }
        self.album_wall_loading = true;
        self.album_wall_error = None;
        self.album_assets_generation = self.album_assets_generation.wrapping_add(1);
        let generation = self.album_assets_generation;
        let started = Instant::now();
        trace(&format!(
            "album_wall_decode_begin runtime=2752x1536 master=5504x3072 trigger={trigger}"
        ));
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { album::decode_album_wall_assets() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.album_assets_generation != generation {
                    return;
                }
                this.album_wall_loading = false;
                if !this.album_open {
                    return;
                }
                match result {
                    Ok(assets) => {
                        let wall_size = assets.wall.size(0);
                        let cover_count = assets.covers.iter().flatten().count();
                        this.album_wall = Some(assets.wall);
                        this.album_covers = assets.covers;
                        this.album_print_shadow = Some(assets.print_shadow);
                        trace(&format!(
                            "album_wall_ready elapsed_ms={:.3} wall={}x{} covers={cover_count}",
                            started.elapsed().as_secs_f64() * 1000.0,
                            wall_size.width.0,
                            wall_size.height.0
                        ));
                    }
                    Err(error) => {
                        trace(&format!("album_wall_decode_error {error}"));
                        this.album_wall_error = Some(error);
                    }
                }
                // A completed warm-up while ordinary viewing is on screen must
                // not request an unnecessary repaint. Album entry notifies for
                // itself; if it raced an already-running job, this completion
                // is the one that reveals the ready wall.
                if this.album_open {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Releases the 2K gallery wall and dedicated covers as soon as the album
    /// view is left. The generation bump discards any decode already in flight.
    pub(super) fn release_album_assets(&mut self, reason: &'static str) {
        let has_assets = self.album_wall.is_some()
            || self.album_print_shadow.is_some()
            || self.album_covers.iter().any(Option::is_some);
        if !has_assets && !self.album_wall_loading {
            return;
        }
        self.album_assets_generation = self.album_assets_generation.wrapping_add(1);
        self.album_wall_loading = false;
        self.album_wall_error = None;
        self.album_wall = None;
        self.album_covers = vec![None; model::PHOTOS.len()];
        self.album_print_shadow = None;
        trace(&format!("album_assets_released reason={reason}"));
    }

    pub(super) fn delete_imported_album(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(index) = self.imported_albums.iter().position(|album| album.id == id) else {
            return;
        };
        let removed = self.imported_albums[index].clone();
        let mut remaining = self.imported_albums.clone();
        remaining.remove(index);
        if let Err(error) = library::save_imported_library(&remaining) {
            trace(&format!("album_delete_error id={id} {error}"));
            self.show_notice(
                tfmt("无法删除相册：{error}", &[("error", &error)]),
                NoticeTone::Error,
                cx,
            );
            return;
        }

        self.imported_albums = remaining;
        if let Err(error) = library::discard_imported_album_cache(&removed) {
            // Catalog membership is already removed. Failure to clear STILL's
            // own derived cache is only an orphan-cache issue and must never
            // trigger deletion against the user's source directory.
            trace(&format!("album_delete_cache_cleanup_error id={id} {error}"));
        }
        self.album_wall_hovered = None;
        if self.album_salon == Some(album::AlbumSelection::Imported(id)) {
            self.album_salon = None;
            self.salon_page = 0;
        }
        self.reset_album_paging();
        let total_albums = album::curated_album_count() + self.imported_albums.len();
        self.album_wall_page = self
            .album_wall_page
            .min(album::wall_page_count(total_albums).saturating_sub(1));
        trace(&format!(
            "album_deleted id={id} record_only=true source_photos_untouched=true albums={}",
            self.imported_albums.len()
        ));
        self.show_notice(
            tfmt("已删除相册「{}」· 原图片未删除", &[("", &(removed.name))]),
            NoticeTone::Info,
            cx,
        );
        self.persist_session();
        cx.notify();
    }

    pub(crate) fn open_album_launch(&mut self, launch: album::AlbumLaunch, cx: &mut Context<Self>) {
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
        // Any new open request invalidates a restored-album hydration still in
        // flight, including one superseded by a curated album that opens now.
        self.album_hydrate_seq = self.album_hydrate_seq.wrapping_add(1);
        let seq = self.album_hydrate_seq;
        if let album::AlbumSelection::Imported(id) = selection {
            let Some(album) = self.imported_albums.iter().find(|album| album.id == id) else {
                return;
            };
            let needs_hydration =
                album.thumbs.is_empty() || album.thumbs.len() != album.photos.len();
            if needs_hydration {
                let mut album = album.clone();
                let started = Instant::now();
                trace(&format!(
                    "imported_library_hydrate_begin id={id} photos={}",
                    album.photos.len()
                ));
                cx.spawn(async move |this, cx| {
                    let hydrated = cx
                        .background_executor()
                        .spawn(async move {
                            library::hydrate_imported_album(&mut album).map(|()| album)
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.album_hydrate_seq != seq || !this.album_open {
                            return;
                        }
                        match hydrated {
                            Ok(album) => {
                                let Some(slot) = this
                                    .imported_albums
                                    .iter_mut()
                                    .find(|slot| slot.id == album.id)
                                else {
                                    return;
                                };
                                *slot = album;
                                trace(&format!(
                                    "imported_library_hydrate_ready id={id} elapsed_ms={:.3}",
                                    started.elapsed().as_secs_f64() * 1000.0
                                ));
                                this.finish_open_album_salon(selection, cx);
                            }
                            Err(error) => {
                                trace(&format!("imported_library_hydrate_error id={id} {error}"));
                                this.show_notice(
                                    tfmt("无法打开本地预览缓存：{error}", &[("error", &error)]),
                                    NoticeTone::Error,
                                    cx,
                                );
                            }
                        }
                    });
                })
                .detach();
                return;
            }
        }
        self.finish_open_album_salon(selection, cx);
    }

    pub(super) fn finish_open_album_salon(
        &mut self,
        selection: album::AlbumSelection,
        cx: &mut Context<Self>,
    ) {
        self.reset_album_paging();
        self.album_salon = Some(selection);
        let pages = self.current_salon_page_count().max(1);
        self.salon_page = self
            .pending_restore_salon_page
            .take()
            .unwrap_or(0)
            .min(pages - 1);
        let detail = match selection {
            album::AlbumSelection::Curated(index) => format!("kind=curated index={index}"),
            album::AlbumSelection::Imported(id) => {
                let album = self
                    .imported_albums
                    .iter()
                    .find(|album| album.id == id)
                    .expect("validated imported album");
                format!("kind=imported id={id} photos={}", album.photos.len())
            }
        };
        trace(&format!("album_salon_opened {detail}"));
        if self.session_ready {
            self.persist_session();
        }
        cx.notify();
    }

    pub(crate) fn album_salon_back_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_album_paging();
        self.album_salon = None;
        self.salon_page = 0;
        trace("album_salon_closed_to_wall");
        self.persist_session();
        cx.notify();
    }

    pub(super) fn reset_album_paging(&mut self) {
        self.album_page_transition = None;
        self.album_scroll_input = album::AlbumScrollInput::default();
    }

    pub(super) fn album_page_motion_active(&self) -> bool {
        self.album_page_transition.is_some_and(|transition| {
            transition.started.elapsed() < album::ALBUM_PAGE_MOTION_DURATION
        })
    }

    pub(super) fn begin_album_page_transition(
        &mut self,
        scope: album::PagerScope,
        direction: album::AlbumPageTurn,
        from_page: usize,
        to_page: usize,
    ) -> bool {
        if self.album_page_motion_active() {
            return false;
        }
        self.album_page_generation = self.album_page_generation.wrapping_add(1).max(1);
        self.album_page_transition = Some(album::AlbumPageTransition {
            generation: self.album_page_generation,
            scope,
            direction,
            from_page,
            to_page,
            started: Instant::now(),
        });
        true
    }

    pub(super) fn turn_album_wall_page(
        &mut self,
        direction: album::AlbumPageTurn,
        source: &'static str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.album_page_motion_active() {
            return false;
        }
        let total = album::curated_album_count() + self.imported_albums.len();
        let pages = total.div_ceil(5).max(1);
        let from = self.album_wall_page.min(pages - 1);
        let to = match direction {
            album::AlbumPageTurn::Previous if from > 0 => from - 1,
            album::AlbumPageTurn::Next if from + 1 < pages => from + 1,
            _ => {
                trace(&format!(
                    "album_wall_turn_rejected from={} pages={} direction={}",
                    from + 1,
                    pages,
                    direction.key()
                ));
                return false;
            }
        };
        if !self.begin_album_page_transition(album::PagerScope::Wall, direction, from, to) {
            return false;
        }
        self.album_wall_page = to;
        trace(&format!(
            "album_wall_page={} direction={} source={source}",
            to + 1,
            direction.key()
        ));
        self.persist_session();
        cx.notify();
        true
    }

    pub(super) fn current_salon_page_count(&self) -> usize {
        match self.album_salon {
            Some(album::AlbumSelection::Imported(id)) => self
                .imported_albums
                .iter()
                .find(|album| album.id == id)
                .map_or(1, |album| album::salon_page_count(album.photos.len())),
            Some(album::AlbumSelection::Curated(_)) => 1,
            None => 1,
        }
    }

    pub(super) fn turn_album_salon_page(
        &mut self,
        direction: album::AlbumPageTurn,
        source: &'static str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.album_page_motion_active() || self.album_salon.is_none() {
            return false;
        }
        let pages = self.current_salon_page_count();
        let from = self.salon_page.min(pages - 1);
        let to = match direction {
            album::AlbumPageTurn::Previous if from > 0 => from - 1,
            album::AlbumPageTurn::Next if from + 1 < pages => from + 1,
            _ => {
                trace(&format!(
                    "album_salon_turn_rejected from={} pages={} direction={}",
                    from + 1,
                    pages,
                    direction.key()
                ));
                return false;
            }
        };
        if !self.begin_album_page_transition(album::PagerScope::Salon, direction, from, to) {
            return false;
        }
        self.salon_page = to;
        trace(&format!(
            "album_salon_page={} direction={} source={source}",
            to + 1,
            direction.key()
        ));
        self.persist_session();
        cx.notify();
        true
    }

    pub(crate) fn on_album_scroll(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        let Some(direction) = self
            .album_scroll_input
            .accept(event.delta, event.touch_phase, now)
        else {
            trace("album_scroll_ignored reason=gate_or_inertia");
            return;
        };
        if self.album_page_motion_active() {
            trace(&format!(
                "album_scroll_ignored reason=motion direction={}",
                direction.key()
            ));
            return;
        }
        let turned = if self.album_salon.is_some() {
            self.turn_album_salon_page(direction, "wheel", cx)
        } else if self.album_open {
            self.turn_album_wall_page(direction, "wheel", cx)
        } else {
            false
        };
        if !turned && !self.album_page_motion_active() {
            self.album_scroll_input.release_boundary_notch();
            trace(&format!(
                "album_scroll_boundary direction={}",
                direction.key()
            ));
        }
    }

    pub(crate) fn album_wall_previous_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_album_wall_page(album::AlbumPageTurn::Previous, "pager", cx);
    }

    pub(crate) fn album_wall_next_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_album_wall_page(album::AlbumPageTurn::Next, "pager", cx);
    }

    pub(crate) fn album_salon_previous_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_album_salon_page(album::AlbumPageTurn::Previous, "pager", cx);
    }

    pub(crate) fn album_salon_next_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_album_salon_page(album::AlbumPageTurn::Next, "pager", cx);
    }

    /// Clicking a work in an opened album switches directly to Exhibition and
    /// makes that album the complete browsing collection (main image, rail,
    /// keyboard and next/previous all share the same member list).
    pub(crate) fn open_salon_photo(
        &mut self,
        selection: album::AlbumSelection,
        member_index: usize,
        cx: &mut Context<Self>,
    ) {
        let (photos, paths, thumb_sources): (Vec<PhotoSpec>, Vec<PathBuf>, Vec<Arc<RenderImage>>) =
            match selection {
                album::AlbumSelection::Curated(album_index) => {
                    let Some(indices) = album::curated_photo_indices(album_index) else {
                        return;
                    };
                    let photos: Vec<PhotoSpec> =
                        indices.iter().map(|&i| model::PHOTOS[i].clone()).collect();
                    let paths = photos.iter().map(|spec| photo_path(&spec.file)).collect();
                    let thumbs = indices
                        .iter()
                        .map(|&i| self.builtin_thumbs[i].clone())
                        .collect();
                    (photos, paths, thumbs)
                }
                album::AlbumSelection::Imported(id) => {
                    let Some(album) = self.imported_albums.iter().find(|album| album.id == id)
                    else {
                        return;
                    };
                    (
                        album
                            .photos
                            .iter()
                            .map(|photo| photo.spec.clone())
                            .collect(),
                        album
                            .photos
                            .iter()
                            .map(|photo| photo.path.clone())
                            .collect(),
                        album.thumbs.clone(),
                    )
                }
            };
        if photos.is_empty() {
            return;
        }
        let count = photos.len();
        let selected = member_index.min(count - 1);
        let favorites = paths
            .iter()
            .map(|path| self.favorites_store.contains(path))
            .collect();
        let subject_aware_crop = self.settings.committed.tray_subject_aware_crop;
        let thumbs: Vec<_> = thumb_sources
            .iter()
            .map(|source| thumbnail_display_image_with_crop(source, subject_aware_crop))
            .collect();
        // Derive the selected member's histogram for the first exhibition
        // frame; the other members fill theirs when selected so entering a
        // large imported album does not analyse every thumbnail on the UI
        // thread.
        let mut histograms: Vec<Option<HistogramData>> = (0..count).map(|_| None).collect();
        if let Some(thumb) = thumbs.get(selected) {
            histograms[selected] = Some(HistogramData::analyze(thumb));
        }

        self.cancel_hdr_original_preview("collection_replace");
        self.photo_collection_epoch = self.photo_collection_epoch.wrapping_add(1);
        self.reset_tray_windows();
        self.wall_rebuild_epoch = self.wall_rebuild_epoch.wrapping_add(1);
        self.recent_photo_cache.clear();
        self.photos = photos;
        self.paths = paths;
        self.thumbs = thumbs;
        self.thumb_sources = thumb_sources;
        self.full_frames = vec![None; count];
        self.exif_facts = vec![None; count];
        self.motion_facts = vec![None; count];
        self.histograms = histograms;
        self.environments = vec![None; count];
        self.wall_recipes = vec![None; count];
        self.loading = vec![false; count];
        self.favorites = favorites;
        self.index = selected;
        self.album_browse_active = true;
        self.exhibition_frame = None;
        self.clear_zoom_for_new_photo();
        self.photo_transition = None;

        trace(&format!(
            "album_detail_photo_entered kind={selection:?} member={member_index} index={selected} collection={count}"
        ));
        // Starts the normal on-demand full decode for the selected member.
        self.select(selected, cx);
        // Forced Exhibition is persisted through the normal settings path; this
        // also clears parked salon state, zoom/playback and restarts the ticker.
        self.switch_viewer_appearance(
            settings::AppearanceMode::Exhibition,
            "album_detail_photo",
            cx,
        );
    }
    pub(crate) fn import_folder_click(
        &mut self,
        _: &ClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.album_import_loading {
            return;
        }
        trace("folder_dialog_requested");
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(tr("导入此文件夹"))),
        });
        cx.spawn(async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => {
                    trace("folder_dialog_cancelled");
                    None
                }
                _ => {
                    trace("folder_dialog_failed");
                    None
                }
            };
            let Some(path) = path else {
                return;
            };
            trace(&format!("folder_dialog_selected {}", path.display()));
            let _ = this.update(cx, |this, cx| this.start_folder_import(path, cx));
        })
        .detach();
    }

    pub(super) fn start_folder_import(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.album_import_loading {
            return;
        }
        self.album_import_seq = self.album_import_seq.wrapping_add(1);
        let import_id = self.album_import_seq.max(1);
        self.album_import_loading = true;
        // The titlebar import pill already changes to「正在读取文件夹…」.
        // Keep one progress cue only. Completion and failure use the same
        // transient stage notice as image actions, including its timeout.
        let started = Instant::now();
        trace(&format!(
            "folder_import_begin id={import_id} path={}",
            path.display()
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut imported = album::load_imported_folder(&path, import_id)?;
                    match library::cache_imported_album(&imported) {
                        Ok(cached) => {
                            imported.cached_thumbs = cached;
                            trace(&format!(
                                "folder_import_cache_ready id={import_id} previews={}",
                                imported.cached_thumbs.len()
                            ));
                        }
                        Err(error) => trace(&format!("folder_import_cache_error id={import_id} {error}")),
                    }
                    Ok::<_, String>(imported)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.album_import_loading = false;
                match result {
                    Ok(mut imported) => {
                        let existing = this
                            .imported_albums
                            .iter()
                            .position(|album| album.root == imported.root);
                        let actual_id = if let Some(index) = existing {
                            let old_id = this.imported_albums[index].id;
                            imported.id = old_id;
                            this.imported_albums[index] = imported;
                            old_id
                        } else {
                            let id = imported.id;
                            this.imported_albums.push(imported);
                            this.imported_albums.last().expect("just pushed").id.max(id)
                        };
                        let Some(album_index) = this
                            .imported_albums
                            .iter()
                            .position(|album| album.id == actual_id)
                        else {
                            return;
                        };
                        let album_ref = &this.imported_albums[album_index];
                        let count = album_ref.photos.len();
                        let skipped = album_ref.skipped;
                        let name = album_ref.name.clone();
                        let cached_previews = album_ref.cached_thumbs.len();
                        this.reset_album_paging();
                        this.album_wall_page = (album::curated_album_count() + album_index) / 5;
                        if this.album_open {
                            this.album_salon = Some(album::AlbumSelection::Imported(actual_id));
                            this.salon_page = 0;
                            trace(&format!(
                                "album_salon_opened kind=imported id={actual_id} photos={count} source=folder_import"
                            ));
                        }
                        let status = if skipped > 0 {
                            tfmt("已导入「{name}」· {count} 张，跳过 {skipped} 个无法读取的文件", &[("name", &name), ("count", &count), ("skipped", &skipped)])
                        } else {
                            tfmt("已导入「{name}」· {count} 张", &[("name", &name), ("count", &count)])
                        };
                        this.show_notice(status, NoticeTone::Info, cx);
                        trace(&format!(
                            "folder_import_ready id={actual_id} name={name} photos={count} skipped={skipped} wall_page={} elapsed_ms={:.3}",
                            this.album_wall_page + 1,
                            started.elapsed().as_secs_f64() * 1000.0
                        ));
                        if cached_previews == count {
                            if let Err(error) = library::save_imported_library(&this.imported_albums) {
                                trace(&format!("imported_library_save_error {error}"));
                            } else {
                                trace(&format!(
                                    "imported_library_saved albums={} photos={}",
                                    this.imported_albums.len(),
                                    this.imported_albums.iter().map(|album| album.photos.len()).sum::<usize>()
                                ));
                            }
                        }
                    }
                    Err(error) => {
                        this.show_notice(tfmt("导入失败：{error}", &[("error", &error)]), NoticeTone::Error, cx);
                        trace(&format!("folder_import_error {error}"));
                    }
                }
                cx.notify();
                this.start_next_folder_import(cx);
            });
        })
        .detach();
    }
}
