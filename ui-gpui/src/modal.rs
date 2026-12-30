//! Quick-Look preview modal, LRU cache, neighbor prefetching, ZIP browser, and media player.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ObjectFit, ParentElement, ScrollStrategy, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, img, prelude::*, px, uniform_list,
};

use crate::assets::ui_icons;
use crate::ffi::{self, MediaPlayer, MediaState, OssItem, PreviewKind};
use crate::login::char_to_byte;
use crate::preview::{
    self, IMAGE_MAX_BYTES, MAIN_CODE_MAX_COLS, PreparedText, PreviewBody, PreviewState,
    TEXT_CHUNK_BYTES, ZIP_CODE_MAX_COLS, ZIP_ENTRY_MAX_BYTES, ZipMemberPreview,
};
use crate::ui::{format_size, render_thumb, ui_icon};
use crate::{
    ActiveInput, CachedTextPreview, DeleteConfirmModalState, NewFolderModalState, OssupApp,
    PREFETCH_MAX_BYTES, PREVIEW_CACHE_CAP, theme,
};

impl OssupApp {
    pub(crate) fn close_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(prev) = self.preview.take() {
            if let PreviewBody::Media { frame: Some(old), .. } = prev.body {
                cx.drop_image(old, None);
            }
        }
    }

    fn get_cached_preview(&mut self, cache_key: &str) -> Option<CachedTextPreview> {
        let pos = self.preview_cache.iter().position(|(k, _)| k == cache_key)?;
        let entry = self.preview_cache.remove(pos)?;
        let val = entry.1.clone();
        self.preview_cache.push_back(entry);
        Some(val)
    }

    fn put_cached_preview(&mut self, cache_key: String, val: CachedTextPreview) {
        if let Some(pos) = self.preview_cache.iter().position(|(k, _)| k == &cache_key) {
            self.preview_cache.remove(pos);
        }
        if self.preview_cache.len() >= PREVIEW_CACHE_CAP {
            self.preview_cache.pop_front();
        }
        self.preview_cache.push_back((cache_key, val));
    }

    fn neighbor_preview_item(&self, current_key: &str, delta: isize) -> Option<OssItem> {
        let files: Vec<&OssItem> = self.visible_cache.iter().filter(|i| !i.is_dir).collect();
        let pos = files.iter().position(|i| i.key == current_key)?;
        let next = pos as isize + delta;
        if next < 0 || (next as usize) >= files.len() {
            return None;
        }
        Some(files[next as usize].clone())
    }

    pub(crate) fn step_preview(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.sync_visible_cache();
        let Some(cur_key) = self.preview.as_ref().map(|p| p.key.clone()) else {
            return;
        };
        let Some(next_item) = self.neighbor_preview_item(&cur_key, delta) else {
            return;
        };
        self.selected_key = Some(next_item.key.clone());
        self.open_preview(next_item, cx);
    }

    fn prefetch_next_preview(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(cur_key) = self.preview.as_ref().map(|p| p.key.clone()) else {
            return;
        };
        let Some(next_item) = self.neighbor_preview_item(&cur_key, 1) else {
            return;
        };
        if next_item.size > PREFETCH_MAX_BYTES {
            return;
        }
        let kind = ffi::classify_name(&next_item.name);
        if matches!(
            kind,
            PreviewKind::Image | PreviewKind::Zip | PreviewKind::Video | PreviewKind::Audio
        ) {
            return;
        }
        let bucket = self.current_bucket.clone();
        let cache_key = format!("{bucket}/{}", next_item.key);
        if self.preview_cache.iter().any(|(k, _)| k == &cache_key)
            || self.prefetch_inflight.as_deref() == Some(cache_key.as_str())
        {
            return;
        }
        self.prefetch_inflight = Some(cache_key.clone());

        let bg = cx.background_executor().clone();
        let key_bg = next_item.key.clone();
        let name_bg = next_item.name.clone();
        let cache_key_bg = cache_key.clone();
        cx.spawn(async move |this, cx| {
            let fetched = bg
                .spawn(async move {
                    let guard = client.lock().ok()?;
                    let chunk = guard.preview_text(&bucket, &key_bg, 0, TEXT_CHUNK_BYTES).ok()?;
                    if chunk.is_binary {
                        return None;
                    }
                    let prepared =
                        PreparedText::build(&name_bg, kind, chunk.text, MAIN_CODE_MAX_COLS);
                    Some(CachedTextPreview {
                        prepared,
                        next_offset: chunk.next_offset,
                        total_size: chunk.total_size,
                        eof: chunk.eof,
                    })
                })
                .await;

            let _ = this.update(cx, |app, _| {
                if app.prefetch_inflight.as_deref() == Some(cache_key_bg.as_str()) {
                    app.prefetch_inflight = None;
                }
                if let Some(cached) = fetched {
                    app.put_cached_preview(cache_key_bg, cached);
                }
            });
        })
        .detach();
    }

    fn start_media_pump(
        &mut self,
        key: String,
        is_video: bool,
        player: Arc<Mutex<MediaPlayer>>,
        cx: &mut Context<Self>,
    ) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let mut scratch: Vec<u8> = Vec::new();
            loop {
                bg.timer(Duration::from_millis(33)).await;
                let (state, new_frame) = {
                    let Ok(guard) = player.lock() else { break };
                    let st = guard.poll();
                    let frame = if is_video && st.frame_ready {
                        let (rw, rh) = if st.video_w > 0 && st.video_h > 0 {
                            let s = (896.0 / st.video_w as f32)
                                .min(504.0 / st.video_h as f32)
                                .min(1.0);
                            (
                                ((st.video_w as f32 * s) as u32).max(2) & !1,
                                ((st.video_h as f32 * s) as u32).max(2) & !1,
                            )
                        } else {
                            (800, 450)
                        };
                        let need = (rw as usize) * (rh as usize) * 4;
                        if scratch.len() != need {
                            scratch.resize(need, 0);
                        }
                        if guard.render_bgra(rw, rh, &mut scratch) {
                            preview::bgra_to_render_image(rw, rh, scratch.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    (st, frame)
                };

                let alive = this
                    .update(cx, |app, cx| {
                        let Some(p) = &mut app.preview else {
                            if let Some(f) = new_frame {
                                cx.drop_image(f, None);
                            }
                            return false;
                        };
                        if p.key != key {
                            if let Some(f) = new_frame {
                                cx.drop_image(f, None);
                            }
                            return false;
                        }
                        if let PreviewBody::Media {
                            state: cur_st,
                            frame: cur_frame,
                            ..
                        } = &mut p.body
                        {
                            *cur_st = state;
                            if let Some(f) = new_frame {
                                if let Some(old) = cur_frame.replace(f) {
                                    cx.drop_image(old, None);
                                }
                            }
                            cx.notify();
                            return true;
                        }
                        if let Some(f) = new_frame {
                            cx.drop_image(f, None);
                        }
                        false
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn open_preview(&mut self, item: OssItem, cx: &mut Context<Self>) {
        if item.is_dir {
            return;
        }
        self.close_preview(cx);
        self.close_popovers();
        self.active_input = ActiveInput::None;

        let kind = ffi::classify_name(&item.name);
        let bucket = self.current_bucket.clone();
        let key = item.key.clone();
        let title = item.name.clone();
        let file_size = item.size;

        let make_state = |title: String, bucket: String, key: String, body: PreviewBody| PreviewState {
            title,
            bucket,
            key,
            file_size,
            kind,
            raw_mode: false,
            lazy_load: false,
            loading_more: false,
            scroll: UniformListScrollHandle::new(),
            zip_list_scroll: UniformListScrollHandle::new(),
            zip_member_scroll: UniformListScrollHandle::new(),
            body,
        };

        if matches!(kind, PreviewKind::Video | PreviewKind::Audio) {
            let is_video = kind == PreviewKind::Video;
            let (mut stream_url, mut player_opt, mut error_opt) = (String::new(), None, None);

            if !ffi::media_available() {
                error_opt = Some("当前环境不支持内置播放，可复制下方链接用系统播放器打开。".into());
            } else if let Some(sp) = &self.stream_proxy {
                match sp.register(&bucket, &key, file_size) {
                    Ok(url) => {
                        stream_url = url.clone();
                        match MediaPlayer::new(!is_video) {
                            Ok(mp) => match mp.open(&url) {
                                Ok(()) => player_opt = Some(Arc::new(Mutex::new(mp))),
                                Err(e) => error_opt = Some(format!("打开媒体失败：{e}")),
                            },
                            Err(e) => error_opt = Some(format!("初始化播放器失败：{e}")),
                        }
                    }
                    Err(e) => error_opt = Some(format!("准备播放失败：{e}")),
                }
            } else {
                error_opt = Some("播放服务尚未就绪".into());
            }

            let pump_pl = player_opt.clone();
            self.preview = Some(make_state(
                title,
                bucket,
                key.clone(),
                PreviewBody::Media {
                    is_video,
                    player: player_opt,
                    stream_url,
                    state: MediaState::default(),
                    frame: None,
                    error: error_opt,
                },
            ));
            if let Some(pl) = pump_pl {
                self.start_media_pump(key, is_video, pl, cx);
            }
            cx.notify();
            return;
        }

        let is_text_like = !matches!(kind, PreviewKind::Image | PreviewKind::Zip);
        let cache_key = format!("{bucket}/{key}");
        if is_text_like {
            if let Some(cached) = self.get_cached_preview(&cache_key) {
                self.preview = Some(make_state(
                    title,
                    bucket,
                    key,
                    PreviewBody::Text {
                        prepared: cached.prepared,
                        next_offset: cached.next_offset,
                        total_size: cached.total_size,
                        eof: cached.eof,
                    },
                ));
                self.prefetch_next_preview(cx);
                cx.notify();
                return;
            }
        }

        let Some(client) = self.client.clone() else {
            return;
        };
        self.preview = Some(make_state(title.clone(), bucket.clone(), key.clone(), PreviewBody::Loading));
        cx.notify();

        let bg = cx.background_executor().clone();
        let key_bg = key.clone();
        let cache_key_bg = cache_key.clone();
        cx.spawn(async move |this, cx| {
            let result: Result<(PreviewBody, Option<CachedTextPreview>), String> = bg
                .spawn(async move {
                    let guard = client.lock().map_err(|_| "内部状态繁忙，请重试".to_string())?;
                    match kind {
                        PreviewKind::Image => {
                            let fetched = guard.fetch_bytes(&bucket, &key_bg, 0, IMAGE_MAX_BYTES)?;
                            if fetched.truncated {
                                return Err(format!(
                                    "图片大小 {} 超过 16 MB 预览上限，请生成临时链接查看原图",
                                    format_size(fetched.total_size)
                                ));
                            }
                            let info = ffi::sniff_image(&fetched.data);
                            let fmt = preview::gpui_image_format(&title, info.as_ref())
                                .ok_or_else(|| "暂不支持解码该图片格式".to_string())?;
                            let byte_len = fetched.data.len();
                            let image = Arc::new(gpui::Image::from_bytes(fmt, fetched.data));
                            Ok((PreviewBody::Image { image, info, byte_len }, None))
                        }
                        PreviewKind::Zip => {
                            let zip = guard.zip_open(&bucket, &key_bg, file_size)?;
                            let entries = Arc::new(zip.entries());
                            let archive_size = zip.archive_size();
                            Ok((
                                PreviewBody::Zip {
                                    zip: Arc::new(zip),
                                    entries,
                                    archive_size,
                                    selected_idx: None,
                                    member: ZipMemberPreview::Empty,
                                },
                                None,
                            ))
                        }
                        _ => {
                            let chunk = guard.preview_text(&bucket, &key_bg, 0, TEXT_CHUNK_BYTES)?;
                            if chunk.is_binary {
                                Ok((
                                    PreviewBody::Binary {
                                        note: "检测到二进制内容，已跳过文本渲染；可生成临时链接下载查看。"
                                            .into(),
                                    },
                                    None,
                                ))
                            } else {
                                let prepared = PreparedText::build(
                                    &title,
                                    kind,
                                    chunk.text,
                                    MAIN_CODE_MAX_COLS,
                                );
                                let cached = CachedTextPreview {
                                    prepared: prepared.clone(),
                                    next_offset: chunk.next_offset,
                                    total_size: chunk.total_size,
                                    eof: chunk.eof,
                                };
                                Ok((
                                    PreviewBody::Text {
                                        prepared,
                                        next_offset: chunk.next_offset,
                                        total_size: chunk.total_size,
                                        eof: chunk.eof,
                                    },
                                    Some(cached),
                                ))
                            }
                        }
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                let mut should_prefetch = false;
                if let Some(p) = &mut app.preview {
                    if p.key == key {
                        match result {
                            Ok((body, cached)) => {
                                p.body = body;
                                if let Some(c) = cached {
                                    app.put_cached_preview(cache_key_bg, c);
                                    should_prefetch = true;
                                }
                            }
                            Err(e) => p.body = PreviewBody::Error(e),
                        }
                    }
                }
                if should_prefetch {
                    app.prefetch_next_preview(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_more_preview(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let Some(p) = &mut self.preview else { return };
        if p.loading_more {
            return;
        }
        let (bucket, key, title, kind, mut prepared_copy, next_off) = match &p.body {
            PreviewBody::Text { prepared, next_offset, eof, .. } if !*eof => (
                p.bucket.clone(),
                p.key.clone(),
                p.title.clone(),
                p.kind,
                prepared.clone(),
                *next_offset,
            ),
            _ => return,
        };
        p.loading_more = true;
        cx.notify();

        let bg = cx.background_executor().clone();
        let key_bg = key.clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    let guard = client.lock().map_err(|_| "内部状态繁忙，请重试".to_string())?;
                    let chunk = guard.preview_text(&bucket, &key_bg, next_off, TEXT_CHUNK_BYTES)?;
                    prepared_copy.append_chunk(&title, kind, &chunk.text);
                    Ok::<_, String>((prepared_copy, chunk.next_offset, chunk.total_size, chunk.eof))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if let Some(p) = &mut app.preview {
                    if p.key == key {
                        p.loading_more = false;
                        match res {
                            Ok((new_prep, next_off, total_sz, is_eof)) => {
                                if let PreviewBody::Text {
                                    prepared,
                                    next_offset,
                                    total_size,
                                    eof,
                                } = &mut p.body
                                {
                                    *prepared = new_prep;
                                    *next_offset = next_off;
                                    *total_size = total_sz;
                                    *eof = is_eof;
                                }
                            }
                            Err(err) => app.status_msg = Some(format!("加载更多失败：{err}")),
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_zip_member(&mut self, entry_idx: usize, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let Some(p) = &mut self.preview else { return };
        let (zip, entry_name, parent_key) = match &mut p.body {
            PreviewBody::Zip { zip, entries, selected_idx, member, .. } => {
                let Some(entry) = entries.iter().find(|e| e.index == entry_idx) else { return };
                if entry.is_dir {
                    return;
                }
                *selected_idx = Some(entry_idx);
                let name = entry.name.clone();
                *member = ZipMemberPreview::Loading(name.clone());
                p.zip_member_scroll.scroll_to_item(0, ScrollStrategy::Top);
                (zip.clone(), name, p.key.clone())
            }
            _ => return,
        };
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res: Result<ZipMemberPreview, String> = bg
                .spawn(async move {
                    let guard = client.lock().map_err(|_| "内部状态繁忙，请重试".to_string())?;
                    let bytes = guard.zip_read_entry(&zip, entry_idx, ZIP_ENTRY_MAX_BYTES)?;
                    let kind = ffi::classify_name(&entry_name);

                    if kind == PreviewKind::Image {
                        let info = ffi::sniff_image(&bytes.data);
                        if let Some(fmt) = preview::gpui_image_format(&entry_name, info.as_ref()) {
                            let byte_len = bytes.data.len();
                            let image = Arc::new(gpui::Image::from_bytes(fmt, bytes.data));
                            return Ok(ZipMemberPreview::Image {
                                name: entry_name,
                                image,
                                info,
                                byte_len,
                            });
                        }
                    }

                    if ffi::is_binary_bytes(&bytes.data) {
                        Ok(ZipMemberPreview::Binary {
                            name: entry_name,
                            total_size: bytes.total_size,
                        })
                    } else {
                        let content = ffi::utf8_safe_text(&bytes.data, bytes.truncated);
                        let eff_kind = match kind {
                            PreviewKind::Csv | PreviewKind::Markdown | PreviewKind::Code => kind,
                            _ => PreviewKind::Text,
                        };
                        let prepared =
                            PreparedText::build(&entry_name, eff_kind, content, ZIP_CODE_MAX_COLS);
                        Ok(ZipMemberPreview::Text {
                            name: entry_name,
                            kind: eff_kind,
                            prepared,
                            truncated: bytes.truncated,
                            total_size: bytes.total_size,
                        })
                    }
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if let Some(p) = &mut app.preview {
                    if p.key == parent_key {
                        if let PreviewBody::Zip { selected_idx, member, .. } = &mut p.body {
                            if *selected_idx == Some(entry_idx) {
                                *member = match res {
                                    Ok(m) => m,
                                    Err(e) => ZipMemberPreview::Error(e),
                                };
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_preview_modal(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (has_prev, has_next) = {
            let cur_key = &self.preview.as_ref()?.key;
            (
                self.neighbor_preview_item(cur_key, -1).is_some(),
                self.neighbor_preview_item(cur_key, 1).is_some(),
            )
        };
        let p = self.preview.as_mut()?;
        let badge = preview::render_kind_badge(p.kind);
        let can_toggle_raw = matches!(p.body, PreviewBody::Text { .. })
            && matches!(p.kind, PreviewKind::Csv | PreviewKind::Markdown);

        let subtitle = match &p.body {
            PreviewBody::Image { info: Some(info), byte_len, .. }
                if info.width > 0 && info.height > 0 =>
            {
                format!(
                    "{} · {} × {} · {}",
                    info.format.to_ascii_uppercase(),
                    info.width,
                    info.height,
                    format_size(*byte_len as u64)
                )
            }
            PreviewBody::Zip { entries, archive_size, .. } => {
                format!("{} 项 · {}", entries.len(), format_size(*archive_size))
            }
            PreviewBody::Text { prepared, total_size, .. } => format!(
                "{badge} · {} / {}",
                format_size(prepared.content.len() as u64),
                format_size(*total_size),
            ),
            PreviewBody::Media { state, .. } if state.has_video => format!(
                "{badge} · {} × {} · {} / {}",
                state.video_w,
                state.video_h,
                preview::format_timecode(state.time_pos),
                preview::format_timecode(state.duration)
            ),
            PreviewBody::Media { state, .. } if state.duration > 0.0 => format!(
                "{badge} · {} / {}{}",
                preview::format_timecode(state.time_pos),
                preview::format_timecode(state.duration),
                if state.eof { " · 已播放完毕" } else { "" }
            ),
            _ => format!("{badge} · {}", format_size(p.file_size)),
        };

        let copy_text_payload = match &p.body {
            PreviewBody::Text { prepared, .. } => Some(prepared.content.clone()),
            PreviewBody::Zip { member: ZipMemberPreview::Text { prepared, .. }, .. } => {
                Some(prepared.content.clone())
            }
            _ => None,
        };

        let has_more = matches!(&p.body, PreviewBody::Text { eof: false, .. });
        let raw_mode = p.raw_mode;
        let lazy_load = p.lazy_load;
        let kind = p.kind;
        let title = p.title.clone();
        let loading_more = p.loading_more;
        let scroll = p.scroll.clone();
        let zip_list_scroll = p.zip_list_scroll.clone();
        let zip_member_scroll = p.zip_member_scroll.clone();

        let near_end_cb: Option<preview::NearEndCallback> =
            if has_more && lazy_load && !loading_more {
                let entity = cx.entity().downgrade();
                Some(Box::new(move |window, cx| {
                    let entity = entity.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = entity.update(cx, |app, cx| app.load_more_preview(cx));
                    });
                }))
            } else {
                None
            };

        let body_el: AnyElement = match &mut p.body {
            PreviewBody::Loading => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme::text_dull())
                .child("正在加载…")
                .into_any_element(),

            PreviewBody::Error(err) => div()
                .flex_1()
                .p(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme::dot_close())
                .child(format!("预览失败：{err}"))
                .into_any_element(),

            PreviewBody::Text { prepared, .. } => {
                if !raw_mode && kind == PreviewKind::Csv {
                    if let Some(rows) = &prepared.csv_rows {
                        preview::render_csv_table("main", rows.clone(), &scroll, near_end_cb)
                    } else {
                        preview::render_code_view(
                            "main",
                            prepared.formatted_lines.clone(),
                            &scroll,
                            near_end_cb,
                        )
                    }
                } else if !raw_mode && kind == PreviewKind::Markdown {
                    preview::render_markdown_view("main", &prepared.content)
                } else {
                    preview::render_code_view(
                        "main",
                        prepared.formatted_lines.clone(),
                        &scroll,
                        near_end_cb,
                    )
                }
            }

            PreviewBody::Image { image, .. } => preview::render_image_stage(image.clone()),

            PreviewBody::Zip { entries, selected_idx, member, .. } => {
                let entries_arc = entries.clone();
                let entry_count = entries_arc.len();
                let sel_entry = *selected_idx;

                let left_list = div()
                    .w(px(300.))
                    .flex_shrink_0()
                    .h_full()
                    .border_r_1()
                    .border_color(theme::border())
                    .bg(theme::bg_inspector())
                    .p(px(8.))
                    .flex()
                    .flex_col()
                    .child(
                        uniform_list(
                            "zip-entry-ulist",
                            entry_count,
                            cx.processor(move |_this, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|i| {
                                        let entry = &entries_arc[i];
                                        let is_sel = sel_entry == Some(entry.index);
                                        let eidx = entry.index;
                                        let is_dir = entry.is_dir;
                                        div().w_full().h(px(32.)).pb(px(2.)).child(
                                            div()
                                                .id(ElementId::Name(format!("ze-{eidx}").into()))
                                                .w_full()
                                                .min_w_0()
                                                .h(px(30.))
                                                .px(px(8.))
                                                .rounded(px(7.))
                                                .when(is_sel, |d| d.bg(theme::bg_selected()))
                                                .hover(|s| s.bg(theme::bg_hover()))
                                                .flex()
                                                .items_center()
                                                .gap(px(7.))
                                                .when(!is_dir, |d| {
                                                    d.cursor_pointer().on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.open_zip_member(eidx, cx);
                                                        },
                                                    ))
                                                })
                                                .child(
                                                    img(preview::render_entry_icon(
                                                        &entry.name,
                                                        is_dir,
                                                    ))
                                                    .size(px(16.))
                                                    .flex_shrink_0()
                                                    .object_fit(ObjectFit::Contain),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .truncate()
                                                        .text_xs()
                                                        .text_color(if is_sel {
                                                            theme::text()
                                                        } else if is_dir {
                                                            theme::text_faint()
                                                        } else {
                                                            theme::text_dull()
                                                        })
                                                        .child(entry.name.clone()),
                                                )
                                                .when(!is_dir, |d| {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_xs()
                                                            .text_color(theme::text_faint())
                                                            .child(format_size(entry.uncomp_size)),
                                                    )
                                                }),
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&zip_list_scroll)
                        .flex_1()
                        .w_full(),
                    );

                let right_pane: AnyElement = match member {
                    ZipMemberPreview::Empty => div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(theme::text_faint())
                        .child("选择左侧文件查看预览")
                        .into_any_element(),
                    ZipMemberPreview::Loading(name) => div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(theme::text_dull())
                        .child(format!("正在加载 {name}…"))
                        .into_any_element(),
                    ZipMemberPreview::Error(err) => div()
                        .flex_1()
                        .p(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(theme::dot_close())
                        .child(format!("读取压缩条目失败：{err}"))
                        .into_any_element(),
                    ZipMemberPreview::Image { name, image, info, byte_len } => div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(32.))
                                .px(px(12.))
                                .bg(theme::bg_topbar())
                                .border_b_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .child(div().min_w_0().flex_1().truncate().text_color(theme::text()).child(name.clone()))
                                .child(div().text_color(theme::text_faint()).child(match info {
                                    Some(i) if i.width > 0 => format!(
                                        "{} × {} · {}",
                                        i.width,
                                        i.height,
                                        format_size(*byte_len as u64)
                                    ),
                                    _ => format_size(*byte_len as u64),
                                })),
                        )
                        .child(preview::render_image_stage(image.clone()))
                        .into_any_element(),
                    ZipMemberPreview::Text { name, kind: mkind, prepared, truncated, total_size } => {
                        let viewer = match mkind {
                            PreviewKind::Csv => match &prepared.csv_rows {
                                Some(rows) => preview::render_csv_table(
                                    "zip",
                                    rows.clone(),
                                    &zip_member_scroll,
                                    None,
                                ),
                                None => preview::render_code_view(
                                    "zip",
                                    prepared.formatted_lines.clone(),
                                    &zip_member_scroll,
                                    None,
                                ),
                            },
                            PreviewKind::Markdown => {
                                preview::render_markdown_view("zip", &prepared.content)
                            }
                            _ => preview::render_code_view(
                                "zip",
                                prepared.formatted_lines.clone(),
                                &zip_member_scroll,
                                None,
                            ),
                        };
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(32.))
                                    .px(px(12.))
                                    .bg(theme::bg_topbar())
                                    .border_b_1()
                                    .border_color(theme::border())
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(div().min_w_0().flex_1().truncate().text_color(theme::text()).child(name.clone()))
                                    .child(div().text_color(theme::text_faint()).child(if *truncated {
                                        format!(
                                            "已读取前 {} / {}",
                                            format_size(prepared.content.len() as u64),
                                            format_size(*total_size)
                                        )
                                    } else {
                                        format_size(*total_size)
                                    })),
                            )
                            .child(viewer)
                            .into_any_element()
                    }
                    ZipMemberPreview::Binary { name, total_size } => div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .text_xs()
                        .child(div().text_color(theme::text()).child(name.clone()))
                        .child(
                            div()
                                .text_color(theme::text_faint())
                                .child(format!("二进制条目 · {}", format_size(*total_size))),
                        )
                        .into_any_element(),
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(left_list)
                    .child(right_pane)
                    .into_any_element()
            }

            PreviewBody::Media { is_video, player, stream_url, state, frame, error } => {
                let stage: AnyElement = if let Some(err) = error {
                    div()
                        .flex_1()
                        .p(px(28.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .child(render_thumb(&title, false, 84.))
                        .child(div().text_xs().text_color(theme::text_dull()).child(err.clone()))
                        .into_any_element()
                } else if *is_video {
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .bg(gpui::rgb(0x000000))
                        .flex()
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .child(if let Some(f) = frame {
                            img(f.clone())
                                .max_w_full()
                                .max_h_full()
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        } else {
                            div()
                                .text_xs()
                                .text_color(theme::text_dull())
                                .child("正在缓冲…")
                                .into_any_element()
                        })
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .w_full()
                        .bg(theme::bg_shell())
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .child(render_thumb(&title, false, 112.))
                        .child(div().text_sm().text_color(theme::text()).child(title.clone()))
                        .child(div().text_xs().text_color(theme::text_faint()).child(if state.eof {
                            "已播放完毕"
                        } else if state.paused {
                            "已暂停"
                        } else {
                            "正在播放"
                        }))
                        .into_any_element()
                };

                let dur = state.duration.max(0.0);
                let pos = state.time_pos.clamp(0.0, if dur > 0.0 { dur } else { 1.0 });
                let ratio = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) } else { 0.0 };
                let (paused, vol) = (state.paused, state.volume);
                let (pl_play, pl_back, pl_fwd, pl_vol) =
                    (player.clone(), player.clone(), player.clone(), player.clone());
                let url_copy = stream_url.clone();

                let ctrl_btn = |id: &'static str, label: String| {
                    div()
                        .id(id)
                        .h(px(28.))
                        .px(px(9.))
                        .rounded(px(7.))
                        .bg(theme::bg_box())
                        .border_1()
                        .border_color(theme::border())
                        .hover(|s| s.bg(theme::bg_hover()))
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(theme::text_dull())
                        .cursor_pointer()
                        .child(label)
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(stage)
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .rounded_b(px(13.))
                            .bg(theme::bg_inspector())
                            .flex()
                            .flex_col()
                            .child(div().w_full().h(px(1.)).bg(theme::border()))
                            .child(div().w_full().px(px(14.)).pt(px(10.)).flex().items_center().gap(px(2.)).children(
                                (0..20usize).map(|seg| {
                                    let filled = ((seg as f64 + 0.5) / 20.0) <= ratio;
                                    let target_sec = (seg as f64 / 20.0) * dur;
                                    let pl_seek = player.clone();
                                    div()
                                        .id(ElementId::Name(format!("seek-{seg}").into()))
                                        .flex_1()
                                        .h(px(6.))
                                        .rounded(px(3.))
                                        .bg(if filled { theme::accent() } else { theme::bg_selected() })
                                        .hover(|s| s.bg(theme::accent()))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            if dur > 0.0 {
                                                if let Some(pl) = &pl_seek {
                                                    if let Ok(g) = pl.lock() {
                                                        g.seek(target_sec);
                                                    }
                                                }
                                            }
                                            cx.notify();
                                        }))
                                }),
                            ))
                            .child(
                                div()
                                    .h(px(44.))
                                    .px(px(14.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .id("mp-toggle")
                                                    .h(px(28.))
                                                    .px(px(12.))
                                                    .rounded(px(7.))
                                                    .bg(theme::accent())
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(gpui::rgb(0xffffff))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(move |_, _, _, cx| {
                                                        if let Some(pl) = &pl_play {
                                                            if let Ok(g) = pl.lock() {
                                                                g.set_pause(!paused);
                                                            }
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(if paused { "播放" } else { "暂停" }),
                                            )
                                            .child(ctrl_btn("mp-back10", "-10s".into()).on_click(
                                                cx.listener(move |_, _, _, cx| {
                                                    if let Some(pl) = &pl_back {
                                                        if let Ok(g) = pl.lock() {
                                                            g.seek((pos - 10.0).max(0.0));
                                                        }
                                                    }
                                                    cx.notify();
                                                }),
                                            ))
                                            .child(ctrl_btn("mp-fwd10", "+10s".into()).on_click(
                                                cx.listener(move |_, _, _, cx| {
                                                    if let Some(pl) = &pl_fwd {
                                                        if let Ok(g) = pl.lock() {
                                                            g.seek(pos + 10.0);
                                                        }
                                                    }
                                                    cx.notify();
                                                }),
                                            ))
                                            .child(div().pl(px(6.)).text_xs().text_color(theme::text_dull()).child(
                                                format!(
                                                    "{} / {}",
                                                    preview::format_timecode(pos),
                                                    preview::format_timecode(dur)
                                                ),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                ctrl_btn(
                                                    "mp-vol",
                                                    if vol <= 1.0 {
                                                        "静音".into()
                                                    } else {
                                                        format!("音量 {:.0}%", vol)
                                                    },
                                                )
                                                .on_click(cx.listener(move |_, _, _, cx| {
                                                    let next = if vol > 60.0 {
                                                        50.0
                                                    } else if vol > 5.0 {
                                                        0.0
                                                    } else {
                                                        100.0
                                                    };
                                                    if let Some(pl) = &pl_vol {
                                                        if let Ok(g) = pl.lock() {
                                                            g.set_volume(next);
                                                        }
                                                    }
                                                    cx.notify();
                                                })),
                                            )
                                            .when(!url_copy.is_empty(), |el| {
                                                el.child(
                                                    ctrl_btn("media-copy-stream", "复制链接".into())
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            cx.write_to_clipboard(
                                                                ClipboardItem::new_string(
                                                                    url_copy.clone(),
                                                                ),
                                                            );
                                                            this.status_msg = Some("已复制播放链接".into());
                                                            cx.notify();
                                                        })),
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .into_any_element()
            }

            PreviewBody::Binary { note } => div()
                .flex_1()
                .p(px(28.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(render_thumb(&title, false, 84.))
                .child(div().text_xs().text_color(theme::text_dull()).child(note.clone()))
                .into_any_element(),
        };

        Some(
            div()
                .id("preview-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x000000b8))
                .flex()
                .items_center()
                .justify_center()
                .p(px(32.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.close_preview(cx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("preview-dialog")
                        .w(px(960.))
                        .max_w_full()
                        .h(px(660.))
                        .max_h_full()
                        .rounded(px(14.))
                        .border_1()
                        .border_color(theme::border_strong())
                        .bg(theme::bg_workspace())
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .w_full()
                                .flex_shrink_0()
                                .rounded_t(px(13.))
                                .bg(theme::bg_topbar())
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(46.))
                                        .px(px(14.))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(10.))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.))
                                                .child(render_thumb(&title, false, 22.))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .flex()
                                                        .flex_col()
                                                        .child(div().truncate().text_sm().text_color(theme::text()).child(title))
                                                        .child(div().truncate().text_xs().text_color(theme::text_faint()).child(subtitle)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .when(has_prev || has_next, |el| {
                                                    el.child(
                                                        div()
                                                            .id("prev-file-prev")
                                                            .size(px(26.))
                                                            .rounded(px(7.))
                                                            .bg(theme::bg_box())
                                                            .border_1()
                                                            .border_color(theme::border())
                                                            .when(has_prev, |d| {
                                                                d.hover(|s| s.bg(theme::bg_hover()))
                                                                    .cursor_pointer()
                                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                                        this.step_preview(-1, cx);
                                                                    }))
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(ui_icon(
                                                                ui_icons::BACK,
                                                                12.,
                                                                if has_prev {
                                                                    theme::text_dull()
                                                                } else {
                                                                    theme::text_faint()
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("prev-file-next")
                                                            .size(px(26.))
                                                            .rounded(px(7.))
                                                            .bg(theme::bg_box())
                                                            .border_1()
                                                            .border_color(theme::border())
                                                            .when(has_next, |d| {
                                                                d.hover(|s| s.bg(theme::bg_hover()))
                                                                    .cursor_pointer()
                                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                                        this.step_preview(1, cx);
                                                                    }))
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(ui_icon(
                                                                ui_icons::FORWARD,
                                                                12.,
                                                                if has_next {
                                                                    theme::text_dull()
                                                                } else {
                                                                    theme::text_faint()
                                                                },
                                                            )),
                                                    )
                                                })
                                                .when(can_toggle_raw, |el| {
                                                    let label = if raw_mode {
                                                        if kind == PreviewKind::Csv {
                                                            "表格视图"
                                                        } else {
                                                            "渲染视图"
                                                        }
                                                    } else {
                                                        "源码视图"
                                                    };
                                                    el.child(
                                                        div()
                                                            .id("prev-toggle-raw")
                                                            .h(px(26.))
                                                            .px(px(9.))
                                                            .rounded(px(7.))
                                                            .bg(theme::bg_box())
                                                            .border_1()
                                                            .border_color(theme::border())
                                                            .hover(|s| s.bg(theme::bg_hover()))
                                                            .flex()
                                                            .items_center()
                                                            .text_xs()
                                                            .text_color(theme::text_dull())
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                if let Some(pv) = &mut this.preview {
                                                                    pv.raw_mode = !pv.raw_mode;
                                                                    pv.scroll.scroll_to_item(
                                                                        0,
                                                                        ScrollStrategy::Top,
                                                                    );
                                                                }
                                                                cx.notify();
                                                            }))
                                                            .child(label),
                                                    )
                                                })
                                                .when_some(copy_text_payload, |el, txt| {
                                                    el.child(
                                                        div()
                                                            .id("prev-copy-txt")
                                                            .h(px(26.))
                                                            .px(px(9.))
                                                            .rounded(px(7.))
                                                            .bg(theme::bg_box())
                                                            .border_1()
                                                            .border_color(theme::border())
                                                            .hover(|s| s.bg(theme::bg_hover()))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.))
                                                            .text_xs()
                                                            .text_color(theme::text_dull())
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                                cx.write_to_clipboard(
                                                                    ClipboardItem::new_string(txt.clone()),
                                                                );
                                                                this.status_msg = Some("已复制预览文本".into());
                                                                cx.notify();
                                                            }))
                                                            .child(ui_icon(ui_icons::COPY, 12., theme::text_dull()))
                                                            .child("复制"),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id("prev-close")
                                                        .size(px(28.))
                                                        .rounded(px(7.))
                                                        .hover(|s| s.bg(theme::bg_hover()))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.close_preview(cx);
                                                            cx.notify();
                                                        }))
                                                        .child(ui_icon(ui_icons::CLOSE, 14., theme::text_dull())),
                                                ),
                                        ),
                                )
                                .child(div().w_full().h(px(1.)).bg(theme::border())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(body_el),
                        )
                        .when(has_more && (!lazy_load || loading_more), |el| {
                            el.child(
                                div()
                                    .w_full()
                                    .flex_shrink_0()
                                    .rounded_b(px(13.))
                                    .bg(theme::bg_inspector())
                                    .flex()
                                    .flex_col()
                                    .child(div().w_full().h(px(1.)).bg(theme::border()))
                                    .child(
                                        div().h(px(38.)).px(px(14.)).flex().items_center().justify_end().child(
                                            if lazy_load {
                                                div()
                                                    .text_xs()
                                                    .text_color(theme::text_faint())
                                                    .child("正在加载更多…")
                                                    .into_any_element()
                                            } else {
                                                div()
                                                    .id("prev-load-more")
                                                    .h(px(26.))
                                                    .px(px(10.))
                                                    .rounded(px(7.))
                                                    .bg(theme::accent())
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(gpui::rgb(0xffffff))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if let Some(pv) = &mut this.preview {
                                                            pv.lazy_load = true;
                                                        }
                                                        this.load_more_preview(cx);
                                                    }))
                                                    .child("加载更多")
                                                    .into_any_element()
                                            },
                                        ),
                                    ),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn render_presign_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pm = self.presign_modal.as_ref()?;
        let name = pm.name.clone();
        let uri = format!("oss://{}/{}", pm.bucket, pm.key);
        let cur_secs = pm.expires_sec;
        let url = pm.url.clone();
        let err = pm.error.clone();
        let copied = pm.copied;

        const OPTIONS: &[(&str, u32)] = &[
            ("15 分钟", 900),
            ("1 小时", 3600),
            ("6 小时", 21600),
            ("24 小时", 86400),
            ("7 天", 604800),
        ];

        Some(
            div()
                .id("presign-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x000000aa))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.presign_modal = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("presign-card")
                        .w(px(460.))
                        .max_w_full()
                        .rounded(px(14.))
                        .bg(theme::bg_menu())
                        .border_1()
                        .border_color(theme::border_strong())
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        // Header
                        .child(
                            div()
                                .h(px(46.))
                                .px(px(16.))
                                .border_b_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .text_sm()
                                        .text_color(theme::text())
                                        .child(ui_icon(ui_icons::SHARE, 15., theme::accent()))
                                        .child("生成临时链接"),
                                )
                                .child(
                                    div()
                                        .id("presign-close")
                                        .size(px(26.))
                                        .rounded(px(7.))
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.presign_modal = None;
                                            cx.notify();
                                        }))
                                        .child(ui_icon(ui_icons::CLOSE, 13., theme::text_dull())),
                                ),
                        )
                        // Body
                        .child(
                            div()
                                .p(px(18.))
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_sm()
                                                .text_color(theme::text())
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(theme::text_faint())
                                                .child(uri),
                                        ),
                                )
                                // Duration picker
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme::text_dull())
                                                .child("选择有效期"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(px(6.))
                                                .children(OPTIONS.iter().enumerate().map(
                                                    |(i, &(label, secs))| {
                                                        let active = secs == cur_secs;
                                                        div()
                                                            .id(ElementId::Name(
                                                                format!("presign-ttl-{i}").into(),
                                                            ))
                                                            .h(px(30.))
                                                            .px(px(12.))
                                                            .rounded(px(8.))
                                                            .bg(if active {
                                                                gpui::rgba(0x249cff26)
                                                            } else {
                                                                theme::bg_box()
                                                            })
                                                            .border_1()
                                                            .border_color(if active {
                                                                theme::accent()
                                                            } else {
                                                                theme::border()
                                                            })
                                                            .hover(|s| {
                                                                if active {
                                                                    s
                                                                } else {
                                                                    s.bg(theme::bg_hover())
                                                                }
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .text_xs()
                                                            .text_color(if active {
                                                                theme::accent()
                                                            } else {
                                                                theme::text_dull()
                                                            })
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.set_presign_ttl(secs, cx);
                                                                },
                                                            ))
                                                            .child(label)
                                                    },
                                                )),
                                        ),
                                )
                                // Generated URL preview or error
                                .when_some(url.clone(), |el, link| {
                                    el.child(
                                        div()
                                            .w_full()
                                            .px(px(10.))
                                            .py(px(8.))
                                            .rounded(px(8.))
                                            .bg(theme::bg_input())
                                            .border_1()
                                            .border_color(theme::border())
                                            .truncate()
                                            .text_xs()
                                            .text_color(theme::text_dull())
                                            .child(link),
                                    )
                                })
                                .when_some(err, |el, msg| {
                                    el.child(
                                        div()
                                            .px(px(10.))
                                            .py(px(8.))
                                            .rounded(px(8.))
                                            .bg(gpui::rgba(0xff5f571c))
                                            .border_1()
                                            .border_color(gpui::rgba(0xff5f5744))
                                            .text_xs()
                                            .text_color(theme::dot_close())
                                            .child(format!("签名失败：{msg}")),
                                    )
                                }),
                        )
                        // Footer actions
                        .child(
                            div()
                                .h(px(50.))
                                .px(px(16.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .id("presign-cancel")
                                        .h(px(30.))
                                        .px(px(12.))
                                        .rounded(px(8.))
                                        .bg(theme::bg_box())
                                        .border_1()
                                        .border_color(theme::border())
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(theme::text_dull())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.presign_modal = None;
                                            cx.notify();
                                        }))
                                        .child("关闭"),
                                )
                                .when(url.is_some(), |el| {
                                    el.child(
                                        div()
                                            .id("presign-copy")
                                            .h(px(30.))
                                            .px(px(14.))
                                            .rounded(px(8.))
                                            .bg(theme::accent())
                                            .hover(|s| s.bg(gpui::rgb(0x1b8ae8)))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .text_xs()
                                            .text_color(gpui::rgb(0xffffff))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_presign_url(cx);
                                            }))
                                            .child(ui_icon(ui_icons::COPY, 12., gpui::rgb(0xffffff)))
                                            .child(if copied { "已复制" } else { "复制链接" }),
                                    )
                                }),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn open_new_folder_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popovers();
        self.active_input = ActiveInput::None;
        if self.current_bucket.is_empty() {
            return;
        }
        self.new_folder_modal = Some(NewFolderModalState {
            name: String::new(),
            cursor: 0,
            selected_all: false,
            submitting: false,
            error: None,
        });
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn handle_new_folder_key_down(
        &mut self,
        ev: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let cmd = ks.modifiers.control || ks.modifiers.platform;
        let Some(nf) = &mut self.new_folder_modal else {
            return;
        };
        if nf.submitting {
            return;
        }
        if ks.key == "escape" {
            self.new_folder_modal = None;
            cx.notify();
            return;
        }
        if ks.key == "enter" {
            self.submit_new_folder(cx);
            return;
        }
        let len = nf.name.chars().count();
        nf.cursor = nf.cursor.min(len);

        if cmd && ks.key.eq_ignore_ascii_case("a") {
            nf.selected_all = true;
            cx.notify();
        } else if cmd && ks.key.eq_ignore_ascii_case("c") {
            cx.write_to_clipboard(ClipboardItem::new_string(nf.name.clone()));
        } else if cmd && ks.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                let clean = text.trim().replace(['\r', '\n'], "");
                if nf.selected_all {
                    nf.name.clear();
                    nf.cursor = 0;
                    nf.selected_all = false;
                }
                let b = char_to_byte(&nf.name, nf.cursor);
                nf.name.insert_str(b, &clean);
                nf.cursor += clean.chars().count();
                nf.error = None;
                cx.notify();
            }
        } else if ks.key == "left" {
            if nf.selected_all {
                nf.selected_all = false;
                nf.cursor = 0;
            } else {
                nf.cursor = nf.cursor.saturating_sub(1);
            }
            cx.notify();
        } else if ks.key == "right" {
            if nf.selected_all {
                nf.selected_all = false;
                nf.cursor = len;
            } else {
                nf.cursor = (nf.cursor + 1).min(len);
            }
            cx.notify();
        } else if ks.key == "home" {
            nf.selected_all = false;
            nf.cursor = 0;
            cx.notify();
        } else if ks.key == "end" {
            nf.selected_all = false;
            nf.cursor = len;
            cx.notify();
        } else if ks.key == "backspace" {
            if nf.selected_all {
                nf.name.clear();
                nf.cursor = 0;
                nf.selected_all = false;
            } else if nf.cursor > 0 {
                let s = char_to_byte(&nf.name, nf.cursor - 1);
                let e = char_to_byte(&nf.name, nf.cursor);
                nf.name.drain(s..e);
                nf.cursor -= 1;
            }
            nf.error = None;
            cx.notify();
        } else if ks.key == "delete" {
            if nf.selected_all {
                nf.name.clear();
                nf.cursor = 0;
                nf.selected_all = false;
            } else if nf.cursor < len {
                let s = char_to_byte(&nf.name, nf.cursor);
                let e = char_to_byte(&nf.name, nf.cursor + 1);
                nf.name.drain(s..e);
            }
            nf.error = None;
            cx.notify();
        } else if !cmd && !ks.modifiers.alt {
            if let Some(ch) = &ks.key_char {
                if !ch.chars().any(|c| c.is_control()) {
                    if nf.selected_all {
                        nf.name.clear();
                        nf.cursor = 0;
                        nf.selected_all = false;
                    }
                    let b = char_to_byte(&nf.name, nf.cursor);
                    nf.name.insert_str(b, ch);
                    nf.cursor += ch.chars().count();
                    nf.error = None;
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn submit_new_folder(&mut self, cx: &mut Context<Self>) {
        let Some(clean) = self.new_folder_modal.as_ref().and_then(|nf| {
            if nf.submitting {
                None
            } else {
                Some(nf.name.trim().trim_matches('/').to_string())
            }
        }) else {
            return;
        };
        if clean.is_empty() {
            if let Some(nf) = &mut self.new_folder_modal {
                nf.error = Some("请输入文件夹名称".into());
            }
            cx.notify();
            return;
        }
        if clean.contains('\\')
            || clean.chars().any(|c| c.is_control())
            || clean.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..")
        {
            if let Some(nf) = &mut self.new_folder_modal {
                nf.error = Some("文件夹名称包含非法路径字符".into());
            }
            cx.notify();
            return;
        }
        if self.current_bucket.is_empty() || self.access_key_id.is_empty() {
            if let Some(nf) = &mut self.new_folder_modal {
                nf.error = Some("当前未连接到有效的 Bucket".into());
            }
            cx.notify();
            return;
        }

        let oss_uri = format!("oss://{}/{}{}/", self.current_bucket, self.current_prefix, clean);
        let ak = self.access_key_id.clone();
        let sk = self.access_key_secret.clone();
        let ep = if self.endpoint.trim().is_empty() {
            "oss-cn-hangzhou.aliyuncs.com".to_string()
        } else {
            self.endpoint.clone()
        };
        let ossutil_bin = self.resolve_ossutil_bin();
        let proxy_url = if self.direct {
            self.direct_tunnel.as_ref().map(|t| t.proxy_url())
        } else {
            None
        };
        let gen = self.session_gen;

        if let Some(nf) = &mut self.new_folder_modal {
            nf.submitting = true;
            nf.error = None;
        }
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    ffi::ossutil_mkdir(&ak, &sk, &ep, &ossutil_bin, proxy_url.as_deref(), &oss_uri)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_gen != gen {
                    return;
                }
                match res {
                    Ok(()) => {
                        app.new_folder_modal = None;
                        app.status_msg = Some(format!("已新建文件夹：{clean}"));
                        app.refresh(cx);
                    }
                    Err(e) => {
                        if let Some(m) = &mut app.new_folder_modal {
                            m.submitting = false;
                            m.error = Some(format!("创建失败：{e}"));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_new_folder_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let nf = self.new_folder_modal.as_ref()?;
        let parent_uri = format!("oss://{}/{}", self.current_bucket, self.current_prefix);
        let submitting = nf.submitting;
        let sel_all = nf.selected_all;
        let err = nf.error.clone();
        let char_len = nf.name.chars().count();
        let cur = nf.cursor.min(char_len);
        let split_b = char_to_byte(&nf.name, cur);
        let before = nf.name[..split_b].to_string();
        let after = nf.name[split_b..].to_string();
        let empty = nf.name.is_empty();

        Some(
            div()
                .id("new-folder-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x000000aa))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if !this.new_folder_modal.as_ref().is_some_and(|m| m.submitting) {
                            this.new_folder_modal = None;
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .id("new-folder-card")
                        .w(px(420.))
                        .max_w_full()
                        .rounded(px(14.))
                        .bg(theme::bg_menu())
                        .border_1()
                        .border_color(theme::border_strong())
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .h(px(46.))
                                .px(px(16.))
                                .border_b_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .text_sm()
                                        .text_color(theme::text())
                                        .child(ui_icon(ui_icons::FOLDER_PLUS, 15., theme::accent()))
                                        .child("新建文件夹"),
                                )
                                .child(
                                    div()
                                        .id("new-folder-close")
                                        .size(px(26.))
                                        .rounded(px(7.))
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this
                                                .new_folder_modal
                                                .as_ref()
                                                .is_some_and(|m| m.submitting)
                                            {
                                                this.new_folder_modal = None;
                                                cx.notify();
                                            }
                                        }))
                                        .child(ui_icon(ui_icons::CLOSE, 13., theme::text_dull())),
                                ),
                        )
                        .child(
                            div()
                                .p(px(18.))
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme::text_faint())
                                        .child(parent_uri),
                                )
                                .child(
                                    div()
                                        .id("new-folder-input")
                                        .h(px(36.))
                                        .px(px(10.))
                                        .rounded(px(8.))
                                        .bg(theme::bg_input())
                                        .border_1()
                                        .border_color(theme::accent())
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(m) = &mut this.new_folder_modal {
                                                m.selected_all = false;
                                            }
                                            window.focus(&this.focus_handle, cx);
                                            cx.notify();
                                        }))
                                        .child(if empty {
                                            div()
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .w(px(1.5))
                                                        .h(px(14.))
                                                        .mr(px(2.))
                                                        .flex_shrink_0()
                                                        .bg(theme::accent()),
                                                )
                                                .child(
                                                    div()
                                                        .whitespace_nowrap()
                                                        .text_xs()
                                                        .text_color(theme::text_faint())
                                                        .child("输入文件夹名称"),
                                                )
                                                .into_any_element()
                                        } else if sel_all {
                                            div()
                                                .bg(gpui::rgba(0x249cff44))
                                                .rounded(px(3.))
                                                .px(px(2.))
                                                .whitespace_nowrap()
                                                .text_xs()
                                                .text_color(theme::text())
                                                .child(nf.name.clone())
                                                .into_any_element()
                                        } else {
                                            div()
                                                .flex()
                                                .items_center()
                                                .whitespace_nowrap()
                                                .text_xs()
                                                .text_color(theme::text())
                                                .when(!before.is_empty(), |d| d.child(before))
                                                .child(
                                                    div()
                                                        .w(px(1.5))
                                                        .h(px(14.))
                                                        .flex_shrink_0()
                                                        .bg(theme::accent()),
                                                )
                                                .when(!after.is_empty(), |d| d.child(after))
                                                .into_any_element()
                                        }),
                                )
                                .when_some(err, |el, msg| {
                                    el.child(
                                        div()
                                            .px(px(10.))
                                            .py(px(8.))
                                            .rounded(px(8.))
                                            .bg(gpui::rgba(0xff5f571c))
                                            .border_1()
                                            .border_color(gpui::rgba(0xff5f5744))
                                            .text_xs()
                                            .text_color(theme::dot_close())
                                            .child(msg),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .h(px(50.))
                                .px(px(16.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .id("new-folder-cancel")
                                        .h(px(30.))
                                        .px(px(12.))
                                        .rounded(px(8.))
                                        .bg(theme::bg_box())
                                        .border_1()
                                        .border_color(theme::border())
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(theme::text_dull())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this
                                                .new_folder_modal
                                                .as_ref()
                                                .is_some_and(|m| m.submitting)
                                            {
                                                this.new_folder_modal = None;
                                                cx.notify();
                                            }
                                        }))
                                        .child("取消"),
                                )
                                .child(
                                    div()
                                        .id("new-folder-confirm")
                                        .h(px(30.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .bg(if submitting {
                                            theme::bg_selected()
                                        } else {
                                            theme::accent()
                                        })
                                        .hover(|s| {
                                            if submitting { s } else { s.bg(gpui::rgb(0x1b8ae8)) }
                                        })
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(gpui::rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.submit_new_folder(cx);
                                        }))
                                        .child(if submitting { "创建中…" } else { "创建" }),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(crate) fn open_delete_confirm_modal(&mut self, item: OssItem, cx: &mut Context<Self>) {
        self.close_popovers();
        self.active_input = ActiveInput::None;
        if self.current_bucket.is_empty() {
            return;
        }
        self.delete_confirm_modal = Some(DeleteConfirmModalState {
            bucket: self.current_bucket.clone(),
            item,
            submitting: false,
            error: None,
        });
        cx.notify();
    }

    pub(crate) fn submit_delete_item(&mut self, cx: &mut Context<Self>) {
        let Some((bucket, item)) = self.delete_confirm_modal.as_ref().and_then(|dm| {
            if dm.submitting {
                None
            } else {
                Some((dm.bucket.clone(), dm.item.clone()))
            }
        }) else {
            return;
        };
        if self.access_key_id.is_empty() {
            if let Some(dm) = &mut self.delete_confirm_modal {
                dm.error = Some("请先配置 OSS 账号凭证".into());
            }
            cx.notify();
            return;
        }
        let key = if item.is_dir && !item.key.ends_with('/') {
            format!("{}/", item.key)
        } else {
            item.key.clone()
        };
        let oss_uri = format!("oss://{bucket}/{key}");
        let recursive = item.is_dir;
        let ak = self.access_key_id.clone();
        let sk = self.access_key_secret.clone();
        let ep = if self.endpoint.trim().is_empty() {
            "oss-cn-hangzhou.aliyuncs.com".to_string()
        } else {
            self.endpoint.clone()
        };
        let ossutil_bin = self.resolve_ossutil_bin();
        let proxy_url = if self.direct {
            self.direct_tunnel.as_ref().map(|t| t.proxy_url())
        } else {
            None
        };
        let gen = self.session_gen;

        if let Some(dm) = &mut self.delete_confirm_modal {
            dm.submitting = true;
            dm.error = None;
        }
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    ffi::ossutil_rm(
                        &ak,
                        &sk,
                        &ep,
                        &ossutil_bin,
                        proxy_url.as_deref(),
                        &oss_uri,
                        recursive,
                    )
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_gen != gen {
                    return;
                }
                match res {
                    Ok(()) => {
                        app.delete_confirm_modal = None;
                        if app.selected_key.as_deref() == Some(item.key.as_str()) {
                            app.selected_key = None;
                        }
                        app.status_msg = Some(format!("已删除：{}", item.name));
                        app.refresh(cx);
                    }
                    Err(e) => {
                        if let Some(m) = &mut app.delete_confirm_modal {
                            m.submitting = false;
                            m.error = Some(format!("删除失败：{e}"));
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_delete_confirm_modal(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dm = self.delete_confirm_modal.as_ref()?;
        let is_dir = dm.item.is_dir;
        let title = if is_dir { "确认删除文件夹" } else { "确认删除文件" };
        let hint = if is_dir {
            "将通过 ossutil 递归删除该文件夹及其中所有文件，此操作不可恢复。"
        } else {
            "将通过 ossutil 永久删除该 OSS 文件，此操作不可恢复。"
        };
        let name = dm.item.name.clone();
        let uri = format!("oss://{}/{}", dm.bucket, dm.item.key);
        let submitting = dm.submitting;
        let err = dm.error.clone();

        Some(
            div()
                .id("delete-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::rgba(0x000000aa))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if !this
                            .delete_confirm_modal
                            .as_ref()
                            .is_some_and(|m| m.submitting)
                        {
                            this.delete_confirm_modal = None;
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .id("delete-card")
                        .w(px(440.))
                        .max_w_full()
                        .rounded(px(14.))
                        .bg(theme::bg_menu())
                        .border_1()
                        .border_color(theme::border_strong())
                        .flex()
                        .flex_col()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .h(px(46.))
                                .px(px(16.))
                                .border_b_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .text_sm()
                                        .text_color(theme::text())
                                        .child(ui_icon(ui_icons::TRASH, 15., theme::dot_close()))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .id("delete-close")
                                        .size(px(26.))
                                        .rounded(px(7.))
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this
                                                .delete_confirm_modal
                                                .as_ref()
                                                .is_some_and(|m| m.submitting)
                                            {
                                                this.delete_confirm_modal = None;
                                                cx.notify();
                                            }
                                        }))
                                        .child(ui_icon(ui_icons::CLOSE, 13., theme::text_dull())),
                                ),
                        )
                        .child(
                            div()
                                .p(px(18.))
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme::text_dull())
                                        .child(hint),
                                )
                                .child(
                                    div()
                                        .px(px(10.))
                                        .py(px(8.))
                                        .rounded(px(8.))
                                        .bg(theme::bg_input())
                                        .border_1()
                                        .border_color(theme::border())
                                        .flex()
                                        .flex_col()
                                        .gap(px(3.))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_sm()
                                                .text_color(theme::text())
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(theme::text_faint())
                                                .child(uri),
                                        ),
                                )
                                .when_some(err, |el, msg| {
                                    el.child(
                                        div()
                                            .px(px(10.))
                                            .py(px(8.))
                                            .rounded(px(8.))
                                            .bg(gpui::rgba(0xff5f571c))
                                            .border_1()
                                            .border_color(gpui::rgba(0xff5f5744))
                                            .text_xs()
                                            .text_color(theme::dot_close())
                                            .child(msg),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .h(px(50.))
                                .px(px(16.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .id("delete-cancel")
                                        .h(px(30.))
                                        .px(px(12.))
                                        .rounded(px(8.))
                                        .bg(theme::bg_box())
                                        .border_1()
                                        .border_color(theme::border())
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(theme::text_dull())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if !this
                                                .delete_confirm_modal
                                                .as_ref()
                                                .is_some_and(|m| m.submitting)
                                            {
                                                this.delete_confirm_modal = None;
                                                cx.notify();
                                            }
                                        }))
                                        .child("取消"),
                                )
                                .child(
                                    div()
                                        .id("delete-confirm")
                                        .h(px(30.))
                                        .px(px(14.))
                                        .rounded(px(8.))
                                        .bg(if submitting {
                                            theme::bg_selected()
                                        } else {
                                            theme::dot_close()
                                        })
                                        .hover(|s| {
                                            if submitting { s } else { s.bg(gpui::rgb(0xe04840)) }
                                        })
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(gpui::rgb(0xffffff))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.submit_delete_item(cx);
                                        }))
                                        .child(if submitting { "删除中…" } else { "确认删除" }),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
