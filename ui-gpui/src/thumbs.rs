//! Lazy viewport-driven image & video thumbnail loader with bounded cache.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{
    AnyElement, Context, Image as GpuiImage, ImageFormat, ImageSource, IntoElement, ObjectFit,
    ParentElement, Styled, Window, div, img, prelude::*, px,
};

use crate::assets::resolve_icon;
use crate::ffi::{self, MediaPlayer, OssClient, OssItem, PreviewKind};
use crate::preview;
use crate::ui::render_thumb;
use crate::{OssupApp, theme};

const THUMB_CACHE_CAP: usize = 160;
const THUMB_QUEUE_CAP: usize = 32;
const THUMB_MAX_WORKERS: usize = 3;
const FALLBACK_IMAGE_MAX: u64 = 512 * 1024;

static MPV_THUMB_BUSY: AtomicBool = AtomicBool::new(false);

pub(crate) enum ThumbState {
    Pending,
    Ready(Arc<GpuiImage>),
    Failed,
}

pub(crate) fn thumb_kind(item: &OssItem) -> Option<PreviewKind> {
    if item.is_dir {
        return None;
    }
    match resolve_icon(&item.name, false).category {
        "image" => Some(PreviewKind::Image),
        "video" => Some(PreviewKind::Video),
        _ => None,
    }
}

/// Render a real thumbnail image when loaded, or fall back cleanly to the file-type icon.
pub(crate) fn render_item_thumb(
    item: &OssItem,
    thumb: Option<&Arc<GpuiImage>>,
    size_px: f32,
) -> AnyElement {
    let Some(image) = thumb else {
        return render_thumb(&item.name, item.is_dir, size_px).into_any_element();
    };
    let is_video = resolve_icon(&item.name, false).category == "video";
    let radius = (size_px * 0.12).clamp(4.0, 10.0);

    div()
        .relative()
        .size(px(size_px))
        .flex_shrink_0()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(theme::bg_shell())
        .flex()
        .items_center()
        .justify_center()
        .child(
            img(image.clone())
                .max_w_full()
                .max_h_full()
                .object_fit(ObjectFit::Contain),
        )
        .when(is_video && size_px >= 36.0, |el| {
            let badge = (size_px * 0.34).clamp(18.0, 34.0);
            el.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(badge))
                            .rounded_full()
                            .bg(gpui::rgba(0x00000099))
                            .border_1()
                            .border_color(gpui::rgba(0xffffff44))
                            .flex()
                            .items_center()
                            .justify_center()
                            .pl(px(2.))
                            .text_xs()
                            .text_color(gpui::rgb(0xffffff))
                            .child("▶"),
                    ),
            )
        })
        .into_any_element()
}

/// Wrap raw top-down BGRA pixels from libmpv into a standard 32-bit BMP without extra crates.
fn bgra_to_bmp(width: u32, height: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    let pixel_bytes = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if bgra.len() < pixel_bytes {
        return None;
    }
    let file_size = 54u32.checked_add(pixel_bytes as u32)?;
    let mut bmp = Vec::with_capacity(file_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes); negative height encodes top-down BGRA scanlines.
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&(width as i32).to_le_bytes());
    bmp.extend_from_slice(&(-(height as i32)).to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&32u16.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&2835i32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&bgra[..pixel_bytes]);
    Some(bmp)
}

fn decode_image_bytes(name: &str, bytes: Vec<u8>) -> Option<Arc<GpuiImage>> {
    if bytes.is_empty() {
        return None;
    }
    let sniff = ffi::sniff_image(&bytes);
    let fmt = preview::gpui_image_format(name, sniff.as_ref())?;
    Some(Arc::new(GpuiImage::from_bytes(fmt, bytes)))
}

fn grab_video_frame_mpv(stream_url: &str) -> Option<Arc<GpuiImage>> {
    if stream_url.is_empty() || !ffi::media_available() {
        return None;
    }
    if MPV_THUMB_BUSY.swap(true, Ordering::AcqRel) {
        return None;
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            MPV_THUMB_BUSY.store(false, Ordering::Release);
        }
    }
    let _guard = Guard;

    let mp = MediaPlayer::new(false).ok()?;
    mp.set_volume(0.0);
    mp.open(stream_url).ok()?;

    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        let st = mp.poll();
        if st.frame_ready && st.video_w > 0 && st.video_h > 0 {
            let scale = (240.0 / st.video_w as f32)
                .min(160.0 / st.video_h as f32)
                .min(1.0);
            let rw = ((st.video_w as f32 * scale) as u32).max(2) & !1;
            let rh = ((st.video_h as f32 * scale) as u32).max(2) & !1;
            let mut buf = vec![0u8; (rw as usize) * (rh as usize) * 4];
            if mp.render_bgra(rw, rh, &mut buf) {
                let bmp = bgra_to_bmp(rw, rh, &buf)?;
                return Some(Arc::new(GpuiImage::from_bytes(ImageFormat::Bmp, bmp)));
            }
            break;
        }
        if st.eof {
            break;
        }
    }
    None
}

impl OssupApp {
    pub(crate) fn thumb_for_item(&self, item: &OssItem) -> Option<&Arc<GpuiImage>> {
        if self.current_bucket.is_empty() || thumb_kind(item).is_none() {
            return None;
        }
        let key = format!("{}/{}", self.current_bucket, item.key);
        match self.thumbs.get(&key) {
            Some(ThumbState::Ready(img)) => Some(img),
            _ => None,
        }
    }

    pub(crate) fn clear_pending_thumbs(&mut self) {
        while let Some((cache_key, _, _, _)) = self.thumb_queue.pop_front() {
            if matches!(self.thumbs.get(&cache_key), Some(ThumbState::Pending)) {
                self.thumbs.remove(&cache_key);
            }
        }
    }

    pub(crate) fn clear_all_thumbs(&mut self, cx: &mut Context<Self>) {
        self.thumb_queue.clear();
        for (_, state) in self.thumbs.drain() {
            if let ThumbState::Ready(img) = state {
                ImageSource::Image(img).remove_asset(cx);
            }
        }
    }

    pub(crate) fn request_visible_thumb(
        &mut self,
        item: &OssItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = thumb_kind(item) else {
            return;
        };
        if self.current_bucket.is_empty() || self.access_key_id.is_empty() {
            return;
        }
        let cache_key = format!("{}/{}", self.current_bucket, item.key);
        if self.thumbs.contains_key(&cache_key) {
            return;
        }
        if self.thumbs.len() >= THUMB_CACHE_CAP {
            let mut drop_keys = Vec::new();
            for (k, v) in &self.thumbs {
                if !matches!(v, ThumbState::Pending) {
                    drop_keys.push(k.clone());
                }
            }
            for k in drop_keys {
                if let Some(ThumbState::Ready(img)) = self.thumbs.remove(&k) {
                    ImageSource::Image(img).remove_asset(cx);
                }
            }
        }
        if self.thumb_queue.len() >= THUMB_QUEUE_CAP {
            if let Some((old_key, _, _, _)) = self.thumb_queue.pop_front() {
                if matches!(self.thumbs.get(&old_key), Some(ThumbState::Pending)) {
                    self.thumbs.remove(&old_key);
                }
            }
        }
        self.thumbs.insert(cache_key.clone(), ThumbState::Pending);
        self.thumb_queue.push_back((
            cache_key,
            self.current_bucket.clone(),
            item.clone(),
            kind,
        ));
        if self.thumb_workers < THUMB_MAX_WORKERS && !self.thumb_pump_scheduled {
            self.thumb_pump_scheduled = true;
            cx.defer_in(window, |this, _, cx| {
                this.thumb_pump_scheduled = false;
                this.pump_thumb_workers(cx);
            });
        }
    }

    pub(crate) fn pump_thumb_workers(&mut self, cx: &mut Context<Self>) {
        while self.thumb_workers < THUMB_MAX_WORKERS {
            let Some((cache_key, bucket, item, kind)) = self.thumb_queue.pop_back() else {
                break;
            };
            let gen = self.session_gen;
            let ak = self.access_key_id.clone();
            let sk = self.access_key_secret.clone();
            let ep = self.endpoint.clone();
            let proxy_url = if self.direct {
                self.direct_tunnel.as_ref().map(|t| t.proxy_url())
            } else {
                None
            };
            let stream_url = if kind == PreviewKind::Video {
                self.stream_proxy
                    .as_ref()
                    .and_then(|sp| sp.register(&bucket, &item.key, item.size).ok())
                    .unwrap_or_default()
            } else {
                String::new()
            };

            self.thumb_workers += 1;
            let bg = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let loaded = bg
                    .spawn(async move {
                        let client = OssClient::new(&ak, &sk, &ep).ok()?;
                        client.set_timeout(3, 8);
                        if let Some(ref p) = proxy_url {
                            let _ = client.set_proxy(p);
                        }
                        match kind {
                            PreviewKind::Image => {
                                if let Ok(bytes) = client.fetch_processed(
                                    &bucket,
                                    &item.key,
                                    "image/resize,m_lfit,w_256,h_256",
                                ) {
                                    if let Some(img) = decode_image_bytes(&item.name, bytes) {
                                        return Some(img);
                                    }
                                }
                                if item.size > 0 && item.size <= FALLBACK_IMAGE_MAX {
                                    let fetched = client
                                        .fetch_bytes(
                                            &bucket,
                                            &item.key,
                                            0,
                                            FALLBACK_IMAGE_MAX as usize,
                                        )
                                        .ok()?;
                                    return decode_image_bytes(&item.name, fetched.data);
                                }
                                None
                            }
                            PreviewKind::Video => {
                                for proc_arg in [
                                    "video/snapshot,t_1000,f_jpg,w_256,m_fast",
                                    "video/snapshot,t_0,f_jpg,w_256,m_fast",
                                ] {
                                    if let Ok(bytes) =
                                        client.fetch_processed(&bucket, &item.key, proc_arg)
                                    {
                                        if let Some(img) = decode_image_bytes("snap.jpg", bytes) {
                                            return Some(img);
                                        }
                                    }
                                }
                                grab_video_frame_mpv(&stream_url)
                            }
                            _ => None,
                        }
                    })
                    .await;

                let _ = this.update(cx, |app, cx| {
                    app.thumb_workers = app.thumb_workers.saturating_sub(1);
                    if app.session_gen == gen {
                        app.thumbs.insert(
                            cache_key,
                            match loaded {
                                Some(img) => ThumbState::Ready(img),
                                None => ThumbState::Failed,
                            },
                        );
                        app.pump_thumb_workers(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}
