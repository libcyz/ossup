#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod assets;
mod ffi;
mod file_list;
mod inspector;
mod login;
mod modal;
mod preview;
mod sidebar;
mod sync_view;
mod theme;
mod thumbs;
mod topbar;
mod ui;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use gpui::{
    App, Bounds, ClipboardItem, Context, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Pixels, Point, Render, ScrollStrategy, Styled, TitlebarOptions, UniformListScrollHandle,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use gpui_platform::application;

use crate::assets::{SpacedriveAssets, resolve_icon, ui_icons};
use crate::ffi::{
    Account, Bucket, Config, DirectTunnel, OssClient, OssItem, PreviewKind, StreamProxy,
    TransferStatus, TransferTask,
};
use crate::login::LoginForm;
use crate::preview::{PreparedText, PreviewBody, PreviewState};
use crate::thumbs::ThumbState;
use crate::ui::ui_font;

pub(crate) const SIDEBAR_MIN_W: f32 = 172.0;
pub(crate) const SIDEBAR_MAX_W: f32 = 420.0;
pub(crate) const PREVIEW_CACHE_CAP: usize = 24;
pub(crate) const PREFETCH_MAX_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewMode {
    Grid,
    Details,
    List,
    Tiles,
}

impl ViewMode {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Grid => "网格视图",
            Self::Details => "详细信息",
            Self::List => "紧凑列表",
            Self::Tiles => "平铺视图",
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Grid | Self::Tiles => ui_icons::GRID,
            Self::Details | Self::List => ui_icons::VIEW,
        }
    }

    pub(crate) fn button_text(self) -> &'static str {
        match self {
            Self::Grid => "Views",
            Self::Details => "Details",
            Self::List => "List",
            Self::Tiles => "Tiles",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CategoryFilter {
    All,
    Folder,
    Image,
    Video,
    Audio,
    Archive,
    Document,
    Code,
}

impl CategoryFilter {
    pub(crate) const ALL: [Self; 8] = [
        Self::All,
        Self::Folder,
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Archive,
        Self::Document,
        Self::Code,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "全部类型",
            Self::Folder => "文件夹",
            Self::Image => "图片",
            Self::Video => "视频",
            Self::Audio => "音频",
            Self::Archive => "压缩包",
            Self::Document => "文档 / PDF",
            Self::Code => "代码 / 配置",
        }
    }

    pub(crate) fn matches(self, item: &OssItem) -> bool {
        if self == Self::All {
            return true;
        }
        let cat = resolve_icon(&item.name, item.is_dir).category;
        match self {
            Self::All => true,
            Self::Folder => item.is_dir,
            Self::Image => cat == "image",
            Self::Video => cat == "video",
            Self::Audio => cat == "audio",
            Self::Archive => cat == "archive",
            Self::Document => matches!(cat, "document" | "book"),
            Self::Code => matches!(cat, "code" | "key" | "database"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortBy {
    Name,
    Modified,
    Kind,
    Size,
}

impl SortBy {
    pub(crate) const ALL: [Self; 4] = [Self::Name, Self::Modified, Self::Kind, Self::Size];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Modified => "修改日期",
            Self::Kind => "类型",
            Self::Size => "大小",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TopMenu {
    Star,
    Views,
    Filter,
    Sort,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActiveInput {
    None,
    Path,
    Search,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InspectorTab {
    Info,
    Storage,
}

#[derive(Clone, Debug)]
pub(crate) struct StarEntry {
    pub(crate) name: String,
    pub(crate) bucket: String,
    pub(crate) prefix: String,
}

pub(crate) struct TransferEntry {
    pub(crate) id: u64,
    pub(crate) is_upload: bool,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) task: Option<Arc<Mutex<TransferTask>>>,
    pub(crate) status: TransferStatus,
}

pub(crate) enum ContextMenuTarget {
    Blank,
    Item(OssItem),
}

pub(crate) struct ContextMenuState {
    pub(crate) pos: Point<Pixels>,
    pub(crate) target: ContextMenuTarget,
}

pub(crate) struct NewFolderModalState {
    pub(crate) name: String,
    pub(crate) cursor: usize,
    pub(crate) selected_all: bool,
    pub(crate) submitting: bool,
    pub(crate) error: Option<String>,
}

pub(crate) struct DeleteConfirmModalState {
    pub(crate) bucket: String,
    pub(crate) item: OssItem,
    pub(crate) submitting: bool,
    pub(crate) error: Option<String>,
}

pub(crate) struct PresignModalState {
    pub(crate) bucket: String,
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) expires_sec: u32,
    pub(crate) url: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) copied: bool,
}

#[derive(Clone)]
pub(crate) struct CachedTextPreview {
    pub(crate) prepared: PreparedText,
    pub(crate) next_offset: u64,
    pub(crate) total_size: u64,
    pub(crate) eof: bool,
}

pub(crate) struct OssupApp {
    pub(crate) client: Option<Arc<Mutex<OssClient>>>,
    pub(crate) direct_tunnel: Option<DirectTunnel>,
    pub(crate) stream_proxy: Option<StreamProxy>,
    pub(crate) accounts: Vec<Account>,
    pub(crate) active_account: Option<String>,
    pub(crate) access_key_id: String,
    pub(crate) access_key_secret: String,
    pub(crate) ossutil_path: String,
    pub(crate) jobs: u32,
    pub(crate) parallel: u32,
    pub(crate) part_size_mb: u32,
    pub(crate) endpoint: String,
    pub(crate) direct: bool,
    pub(crate) session_gen: u64,
    pub(crate) login_open: bool,
    pub(crate) login: LoginForm,
    pub(crate) sync_view: bool,
    pub(crate) transfers: Vec<TransferEntry>,
    pub(crate) next_transfer_id: u64,
    pub(crate) context_menu: Option<ContextMenuState>,

    pub(crate) buckets: Vec<Bucket>,
    pub(crate) bucket_candidates: Vec<Bucket>,
    pub(crate) bucket_probe_cursor: usize,
    pub(crate) bucket_probe_target: usize,
    pub(crate) bucket_verified_count: usize,
    pub(crate) bucket_probing: bool,
    pub(crate) buckets_scroll: UniformListScrollHandle,
    pub(crate) current_bucket: String,
    pub(crate) current_prefix: String,
    pub(crate) items: Vec<OssItem>,
    pub(crate) latest_modified: Option<String>,
    pub(crate) list_gen: u64,
    pub(crate) selected_key: Option<String>,

    pub(crate) stars: Vec<StarEntry>,
    pub(crate) history: Vec<(String, String)>,
    pub(crate) history_idx: usize,

    pub(crate) page_size: u32,
    pub(crate) page_index: usize,
    pub(crate) page_tokens: Vec<String>,
    pub(crate) has_next: bool,

    pub(crate) sidebar_open: bool,
    pub(crate) sidebar_width: f32,
    pub(crate) resizing_sidebar: bool,
    pub(crate) buckets_open: bool,
    pub(crate) star_open: bool,

    pub(crate) inspector_open: bool,
    pub(crate) inspector_tab: InspectorTab,

    pub(crate) view_mode: ViewMode,
    pub(crate) category_filter: CategoryFilter,
    pub(crate) sort_by: SortBy,
    pub(crate) sort_asc: bool,

    pub(crate) open_menu: Option<TopMenu>,
    pub(crate) account_menu_open: bool,
    pub(crate) pager_menu_open: bool,
    pub(crate) loading: bool,
    pub(crate) status_msg: Option<String>,

    pub(crate) focus_handle: FocusHandle,
    pub(crate) active_input: ActiveInput,
    pub(crate) path_draft: String,
    pub(crate) path_selected_all: bool,
    pub(crate) search_query: String,
    pub(crate) preview: Option<PreviewState>,
    pub(crate) presign_modal: Option<PresignModalState>,
    pub(crate) new_folder_modal: Option<NewFolderModalState>,
    pub(crate) delete_confirm_modal: Option<DeleteConfirmModalState>,

    pub(crate) items_gen: u64,
    pub(crate) visible_sig: (u64, String, CategoryFilter, SortBy, bool),
    pub(crate) visible_cache: Arc<Vec<OssItem>>,
    pub(crate) files_scroll: UniformListScrollHandle,
    pub(crate) preview_cache: VecDeque<(String, CachedTextPreview)>,
    pub(crate) prefetch_inflight: Option<String>,
    pub(crate) thumbs: HashMap<String, ThumbState>,
    pub(crate) thumb_queue: VecDeque<(String, String, OssItem, PreviewKind)>,
    pub(crate) thumb_workers: usize,
    pub(crate) thumb_pump_scheduled: bool,
}

impl OssupApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut app = Self {
            client: None,
            direct_tunnel: None,
            stream_proxy: None,
            accounts: Vec::new(),
            active_account: None,
            access_key_id: String::new(),
            access_key_secret: String::new(),
            ossutil_path: String::new(),
            jobs: 8,
            parallel: 4,
            part_size_mb: 10,
            endpoint: String::new(),
            direct: true,
            session_gen: 0,
            login_open: false,
            login: LoginForm::default(),
            sync_view: false,
            transfers: Vec::new(),
            next_transfer_id: 1,
            context_menu: None,
            buckets: Vec::new(),
            bucket_candidates: Vec::new(),
            bucket_probe_cursor: 0,
            bucket_probe_target: 0,
            bucket_verified_count: 0,
            bucket_probing: false,
            buckets_scroll: UniformListScrollHandle::new(),
            current_bucket: String::new(),
            current_prefix: String::new(),
            items: Vec::new(),
            latest_modified: None,
            list_gen: 0,
            selected_key: None,
            stars: load_stars(),
            history: vec![(String::new(), String::new())],
            history_idx: 0,
            page_size: 500,
            page_index: 0,
            page_tokens: vec![String::new()],
            has_next: false,
            sidebar_open: true,
            sidebar_width: 228.0,
            resizing_sidebar: false,
            buckets_open: true,
            star_open: true,
            inspector_open: true,
            inspector_tab: InspectorTab::Info,
            view_mode: ViewMode::Grid,
            category_filter: CategoryFilter::All,
            sort_by: SortBy::Name,
            sort_asc: true,
            open_menu: None,
            account_menu_open: false,
            pager_menu_open: false,
            loading: false,
            status_msg: None,
            focus_handle: cx.focus_handle(),
            active_input: ActiveInput::None,
            path_draft: String::new(),
            path_selected_all: false,
            search_query: String::new(),
            preview: None,
            presign_modal: None,
            new_folder_modal: None,
            delete_confirm_modal: None,
            items_gen: 0,
            visible_sig: (u64::MAX, String::new(), CategoryFilter::All, SortBy::Name, true),
            visible_cache: Arc::new(Vec::new()),
            files_scroll: UniformListScrollHandle::new(),
            preview_cache: VecDeque::with_capacity(PREVIEW_CACHE_CAP),
            prefetch_inflight: None,
            thumbs: HashMap::new(),
            thumb_queue: VecDeque::new(),
            thumb_workers: 0,
            thumb_pump_scheduled: false,
        };

        match ffi::load_default_config() {
            Ok(cfg) if !cfg.access_key_id.is_empty() && !cfg.access_key_secret.is_empty() => {
                app.apply_config(cfg, cx);
            }
            Ok(cfg) => {
                app.accounts = cfg.accounts;
                app.login_open = true;
                app.start_login_blink(cx);
            }
            Err(_) => {
                app.login_open = true;
                app.start_login_blink(cx);
            }
        }
        app
    }

    pub(crate) fn reset_workspace_state(&mut self) {
        self.session_gen = self.session_gen.wrapping_add(1);
        self.buckets.clear();
        self.bucket_candidates.clear();
        self.bucket_probe_cursor = 0;
        self.bucket_probe_target = 0;
        self.bucket_verified_count = 0;
        self.bucket_probing = false;
        self.items.clear();
        self.latest_modified = None;
        self.list_gen = self.list_gen.wrapping_add(1);
        self.items_gen = self.items_gen.wrapping_add(1);
        self.current_bucket.clear();
        self.current_prefix.clear();
        self.selected_key = None;
        self.preview = None;
        self.presign_modal = None;
        self.new_folder_modal = None;
        self.delete_confirm_modal = None;
        self.preview_cache.clear();
        self.prefetch_inflight = None;
        self.thumbs.clear();
        self.thumb_queue.clear();
        self.context_menu = None;
        self.sync_view = false;
        self.history = vec![(String::new(), String::new())];
        self.history_idx = 0;
        self.page_index = 0;
        self.page_tokens = vec![String::new()];
        self.has_next = false;
    }

    pub(crate) fn close_popovers(&mut self) {
        self.open_menu = None;
        self.account_menu_open = false;
        self.pager_menu_open = false;
        self.context_menu = None;
    }

    pub(crate) fn begin_path_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.path_draft = if self.current_bucket.is_empty() {
            "oss://".to_string()
        } else if self.current_prefix.is_empty() {
            format!("oss://{}/", self.current_bucket)
        } else {
            format!("oss://{}/{}", self.current_bucket, self.current_prefix)
        };
        self.active_input = ActiveInput::Path;
        self.path_selected_all = !self.current_bucket.is_empty();
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn begin_search_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.active_input = ActiveInput::Search;
        self.path_selected_all = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn commit_path_edit(&mut self, cx: &mut Context<Self>) {
        let raw = self.path_draft.trim().to_string();
        self.active_input = ActiveInput::None;
        self.path_selected_all = false;

        let stripped = raw
            .strip_prefix("oss://")
            .or_else(|| raw.strip_prefix("OSS://"))
            .unwrap_or(&raw)
            .trim_start_matches('/');
        if stripped.is_empty() {
            cx.notify();
            return;
        }

        let (bucket, prefix) = match stripped.split_once('/') {
            Some((b, rest)) => {
                let rest = rest.trim_matches('/');
                let pfx = if rest.is_empty() { String::new() } else { format!("{rest}/") };
                (b.to_string(), pfx)
            }
            None => (stripped.to_string(), String::new()),
        };

        if !bucket.is_empty() {
            self.navigate_to(bucket, prefix, cx);
        } else {
            cx.notify();
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.login_open {
            self.handle_login_key_down(ev, cx);
            return;
        }
        if self.new_folder_modal.is_some() {
            self.handle_new_folder_key_down(ev, cx);
            return;
        }
        if let Some(dm) = &self.delete_confirm_modal {
            if ev.keystroke.key == "escape" && !dm.submitting {
                self.delete_confirm_modal = None;
                cx.notify();
            }
            return;
        }
        let ks = &ev.keystroke;
        let cmd = ks.modifiers.control || ks.modifiers.platform;

        if cmd && ks.key.eq_ignore_ascii_case("l") {
            self.begin_path_edit(window, cx);
            return;
        }
        if cmd && ks.key.eq_ignore_ascii_case("f") {
            self.begin_search_edit(window, cx);
            return;
        }

        match self.active_input {
            ActiveInput::None => match ks.key.as_str() {
                "escape" => {
                    if self.presign_modal.is_some() {
                        self.presign_modal = None;
                    } else if self.preview.is_some() {
                        self.close_preview(cx);
                    } else {
                        self.close_popovers();
                    }
                    cx.notify();
                }
                "left" if self.preview.is_some() => self.step_preview(-1, cx),
                "right" if self.preview.is_some() => self.step_preview(1, cx),
                "space" => {
                    if let Some(p) = &self.preview {
                        if let PreviewBody::Media { player: Some(pl), state, .. } = &p.body {
                            if let Ok(g) = pl.lock() {
                                g.set_pause(!state.paused);
                            }
                            cx.notify();
                            return;
                        }
                        self.close_preview(cx);
                        cx.notify();
                    } else if let Some(item) = self.selected_item().cloned() {
                        if !item.is_dir {
                            self.open_preview(item, cx);
                        }
                    }
                }
                _ => {}
            },
            ActiveInput::Path => {
                if ks.key == "enter" {
                    self.commit_path_edit(cx);
                } else if ks.key == "escape" {
                    self.active_input = ActiveInput::None;
                    self.path_selected_all = false;
                    cx.notify();
                } else if cmd && ks.key.eq_ignore_ascii_case("a") {
                    self.path_selected_all = true;
                    cx.notify();
                } else if cmd && ks.key.eq_ignore_ascii_case("c") {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.path_draft.clone()));
                } else if cmd && ks.key.eq_ignore_ascii_case("v") {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        let clean = text.trim().replace(['\r', '\n'], "");
                        if self.path_selected_all {
                            self.path_draft = clean;
                            self.path_selected_all = false;
                        } else {
                            self.path_draft.push_str(&clean);
                        }
                        cx.notify();
                    }
                } else if matches!(ks.key.as_str(), "left" | "right" | "end") {
                    if self.path_selected_all {
                        self.path_selected_all = false;
                        cx.notify();
                    }
                } else if ks.key == "backspace" {
                    if self.path_selected_all {
                        self.path_draft.clear();
                        self.path_selected_all = false;
                    } else {
                        self.path_draft.pop();
                    }
                    cx.notify();
                } else if !cmd && !ks.modifiers.alt {
                    if let Some(ch) = &ks.key_char {
                        if !ch.chars().any(|c| c.is_control()) {
                            if self.path_selected_all {
                                self.path_draft.clear();
                                self.path_selected_all = false;
                            }
                            self.path_draft.push_str(ch);
                            cx.notify();
                        }
                    }
                }
            }
            ActiveInput::Search => {
                if ks.key == "escape" {
                    if !self.search_query.is_empty() {
                        self.search_query.clear();
                    } else {
                        self.active_input = ActiveInput::None;
                    }
                    cx.notify();
                } else if ks.key == "enter" {
                    self.active_input = ActiveInput::None;
                    cx.notify();
                } else if cmd && ks.key.eq_ignore_ascii_case("v") {
                    if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        self.search_query.push_str(&text.trim().replace(['\r', '\n'], ""));
                        cx.notify();
                    }
                } else if ks.key == "backspace" {
                    self.search_query.pop();
                    cx.notify();
                } else if !cmd && !ks.modifiers.alt {
                    if let Some(ch) = &ks.key_char {
                        if !ch.chars().any(|c| c.is_control()) {
                            self.search_query.push_str(ch);
                            cx.notify();
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn init_session_services(
        &mut self,
        ak: &str,
        sk: &str,
        endpoint: &str,
    ) -> Result<(), String> {
        let ep = if endpoint.trim().is_empty() {
            "oss-cn-hangzhou.aliyuncs.com"
        } else {
            endpoint.trim()
        };
        let client = OssClient::new(ak, sk, ep)?;
        let proxy_url = if self.direct {
            if self.direct_tunnel.is_none() {
                self.direct_tunnel = DirectTunnel::start().ok();
            }
            self.direct_tunnel.as_ref().map(|t| t.proxy_url())
        } else {
            None
        };
        if let Some(ref p) = proxy_url {
            let _ = client.set_proxy(p);
        }
        self.stream_proxy = StreamProxy::start(ak, sk, ep, proxy_url.as_deref()).ok();
        self.client = Some(Arc::new(Mutex::new(client)));
        Ok(())
    }

    fn apply_config(&mut self, cfg: Config, cx: &mut Context<Self>) {
        self.accounts = cfg.accounts;
        self.access_key_id = cfg.access_key_id.clone();
        self.access_key_secret = cfg.access_key_secret.clone();
        self.ossutil_path = cfg.ossutil_path.clone();
        self.jobs = cfg.jobs;
        self.parallel = cfg.parallel;
        self.part_size_mb = cfg.part_size_mb;
        self.endpoint = cfg.endpoint.clone();
        self.direct = cfg.direct;
        self.active_account = self
            .accounts
            .iter()
            .find(|a| a.access_key_id == cfg.access_key_id)
            .map(|a| a.access_key_id.clone());

        match self.init_session_services(&cfg.access_key_id, &cfg.access_key_secret, &cfg.endpoint) {
            Ok(()) => self.load_buckets(cx),
            Err(e) => self.status_msg = Some(format!("连接初始化失败：{e}")),
        }
    }

    pub(crate) fn has_more_bucket_candidates(&self) -> bool {
        self.bucket_probe_cursor < self.bucket_candidates.len()
    }

    pub(crate) fn start_bucket_probe(&mut self, all_buckets: Vec<Bucket>, cx: &mut Context<Self>) {
        // Immediately show cached accessible buckets if available for this account.
        if self.buckets.is_empty() {
            let cached = load_cached_buckets(&self.access_key_id);
            if !cached.is_empty() {
                self.buckets = cached;
                if let Some(first) = self.buckets.first().cloned() {
                    self.navigate_to(first.name, String::new(), cx);
                }
            }
        }

        // Drop any cached buckets that no longer exist on the account.
        self.buckets
            .retain(|b| all_buckets.iter().any(|c| c.name == b.name));

        self.bucket_candidates = all_buckets;
        self.bucket_probe_cursor = 0;
        self.bucket_verified_count = 0;
        self.bucket_probe_target = 14;
        self.bucket_probing = false;

        if self.bucket_candidates.is_empty() {
            self.buckets.clear();
            save_cached_buckets(&self.access_key_id, &[]);
            self.loading = false;
            self.status_msg = Some("该账号暂无可访问的 Bucket".into());
            cx.notify();
            return;
        }

        self.pump_bucket_probe(cx);
    }

    pub(crate) fn request_more_buckets(&mut self, min_target: usize, cx: &mut Context<Self>) {
        if min_target > self.bucket_probe_target {
            self.bucket_probe_target = min_target;
            self.pump_bucket_probe(cx);
        }
    }

    fn pump_bucket_probe(&mut self, cx: &mut Context<Self>) {
        if self.bucket_probing {
            return;
        }
        if self.bucket_verified_count >= self.bucket_probe_target
            || self.bucket_probe_cursor >= self.bucket_candidates.len()
        {
            self.loading = false;
            cx.notify();
            return;
        }

        const BATCH_SIZE: usize = 12;
        let start = self.bucket_probe_cursor;
        let end = (start + BATCH_SIZE).min(self.bucket_candidates.len());
        let batch = self.bucket_candidates[start..end].to_vec();
        self.bucket_probe_cursor = end;
        self.bucket_probing = true;

        let gen = self.session_gen;
        let ak = self.access_key_id.clone();
        let sk = self.access_key_secret.clone();
        let ep = if self.endpoint.trim().is_empty() {
            "oss-cn-hangzhou.aliyuncs.com".to_string()
        } else {
            self.endpoint.clone()
        };
        let proxy_url = if self.direct {
            self.direct_tunnel.as_ref().map(|t| t.proxy_url())
        } else {
            None
        };

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let ak_bg = ak.clone();
            let results = bg
                .spawn(async move {
                    ffi::probe_bucket_batch(&ak_bg, &sk, &ep, proxy_url.as_deref(), batch)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_gen != gen {
                    return;
                }
                app.bucket_probing = false;

                let mut changed = false;
                for (b, ok) in results {
                    if ok {
                        app.bucket_verified_count += 1;
                        if let Some(pos) = app.buckets.iter().position(|x| x.name == b.name) {
                            app.buckets[pos] = b;
                        } else {
                            let idx = app
                                .buckets
                                .binary_search_by(|x| x.name.cmp(&b.name))
                                .unwrap_or_else(|i| i);
                            app.buckets.insert(idx, b);
                            changed = true;
                        }
                    } else if let Some(pos) = app.buckets.iter().position(|x| x.name == b.name) {
                        app.buckets.remove(pos);
                        changed = true;
                    }
                }
                if changed {
                    save_cached_buckets(&ak, &app.buckets);
                }

                if app.current_bucket.is_empty() {
                    if let Some(first) = app.buckets.first().cloned() {
                        app.navigate_to(first.name, String::new(), cx);
                    }
                }

                if app.bucket_verified_count < app.bucket_probe_target
                    && app.bucket_probe_cursor < app.bucket_candidates.len()
                {
                    app.pump_bucket_probe(cx);
                    cx.notify();
                    return;
                }

                app.loading = false;
                if app.bucket_probe_cursor >= app.bucket_candidates.len() {
                    save_cached_buckets(&ak, &app.buckets);
                    let cur_valid = !app.current_bucket.is_empty()
                        && app.buckets.iter().any(|b| b.name == app.current_bucket);
                    if !cur_valid {
                        if let Some(first) = app.buckets.first().cloned() {
                            app.navigate_to(first.name, String::new(), cx);
                        } else {
                            app.current_bucket.clear();
                            app.current_prefix.clear();
                            app.items.clear();
                            app.items_gen = app.items_gen.wrapping_add(1);
                        }
                    }
                    if app.buckets.is_empty() {
                        app.status_msg = Some("该账号暂无可访问的 Bucket".into());
                    }
                } else if app.status_msg.as_deref() == Some("正在加载 Bucket…") {
                    app.status_msg = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_buckets(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let gen = self.session_gen;

        // Instant boot from per-account cache before network refresh finishes.
        let cached = load_cached_buckets(&self.access_key_id);
        if !cached.is_empty() {
            self.buckets = cached;
            if let Some(first) = self.buckets.first().cloned() {
                self.navigate_to(first.name, String::new(), cx);
            }
        }

        self.loading = self.buckets.is_empty();
        if self.buckets.is_empty() {
            self.status_msg = Some("正在加载 Bucket…".into());
        }
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    let guard = client.lock().map_err(|_| "内部状态繁忙，请重试".to_string())?;
                    guard.list_buckets()
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_gen != gen {
                    return;
                }
                match res {
                    Ok(all_buckets) => app.start_bucket_probe(all_buckets, cx),
                    Err(err) => {
                        app.loading = false;
                        app.status_msg = Some(format!("加载 Bucket 失败：{err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn navigate_to(&mut self, bucket: String, prefix: String, cx: &mut Context<Self>) {
        if self.history_idx + 1 < self.history.len() {
            self.history.truncate(self.history_idx + 1);
        }
        let target = (bucket.clone(), prefix.clone());
        if self.history.last() != Some(&target) {
            self.history.push(target);
            self.history_idx = self.history.len() - 1;
        }
        self.open_location(bucket, prefix, cx);
    }

    fn open_location(&mut self, bucket: String, prefix: String, cx: &mut Context<Self>) {
        self.sync_view = false;
        self.clear_all_thumbs(cx);
        self.current_bucket = bucket.clone();
        self.current_prefix = prefix;
        self.page_index = 0;
        self.page_tokens = vec![String::new()];
        self.has_next = false;
        self.selected_key = None;
        self.active_input = ActiveInput::None;
        self.search_query.clear();
        self.close_popovers();

        if let Some(b) = self
            .buckets
            .iter()
            .chain(self.bucket_candidates.iter())
            .find(|b| b.name == bucket)
        {
            let ep = if !b.extranet_endpoint.is_empty() {
                b.extranet_endpoint.clone()
            } else if b.location.starts_with("oss-") {
                format!("{}.aliyuncs.com", b.location)
            } else {
                String::new()
            };
            if !ep.is_empty() {
                self.endpoint = ep.clone();
                if let Some(sp) = &self.stream_proxy {
                    let _ = sp.set_endpoint(&ep);
                }
            }
        }
        self.refresh(cx);
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.list_gen = self.list_gen.wrapping_add(1);
        if self.current_bucket.is_empty() {
            self.items.clear();
            self.latest_modified = None;
            self.items_gen = self.items_gen.wrapping_add(1);
            cx.notify();
            return;
        }
        let Some(client) = self.client.clone() else { return };

        let gen = self.list_gen;
        let bucket = self.current_bucket.clone();
        let prefix = self.current_prefix.clone();
        let endpoint = self.endpoint.clone();
        let token = self.page_tokens.get(self.page_index).cloned().unwrap_or_default();
        let page_size = self.page_size;
        let page_idx = self.page_index;

        self.loading = true;
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let res = bg
                .spawn(async move {
                    let guard = client.lock().map_err(|_| "内部状态繁忙，请重试".to_string())?;
                    if !endpoint.is_empty() {
                        let _ = guard.set_endpoint(&endpoint);
                    }
                    guard.list_objects(&bucket, &prefix, &token, page_size)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.list_gen != gen {
                    return;
                }
                app.loading = false;
                match res {
                    Ok(page) => {
                        app.latest_modified = page
                            .items
                            .iter()
                            .filter(|i| !i.modified.is_empty())
                            .map(|i| i.modified.as_str())
                            .max()
                            .map(str::to_string);
                        app.items = page.items;
                        app.items_gen = app.items_gen.wrapping_add(1);
                        app.files_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        app.has_next = page.truncated && !page.next_token.is_empty();
                        if app.has_next {
                            if app.page_tokens.len() <= page_idx + 1 {
                                app.page_tokens.resize(page_idx + 2, String::new());
                            }
                            app.page_tokens[page_idx + 1] = page.next_token;
                        }
                        app.status_msg = Some(format!("{} 项", app.items.len()));
                    }
                    Err(err) => {
                        app.items.clear();
                        app.latest_modified = None;
                        app.items_gen = app.items_gen.wrapping_add(1);
                        app.status_msg = Some(format!("读取失败：{err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.history_idx > 0 {
            self.history_idx -= 1;
            let (b, p) = self.history[self.history_idx].clone();
            self.open_location(b, p, cx);
        }
    }

    pub(crate) fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.history_idx + 1 < self.history.len() {
            self.history_idx += 1;
            let (b, p) = self.history[self.history_idx].clone();
            self.open_location(b, p, cx);
        }
    }

    pub(crate) fn switch_account(&mut self, acct: Account, cx: &mut Context<Self>) {
        self.account_menu_open = false;
        if acct.access_key_secret.is_empty() {
            self.status_msg = Some(format!("账号 {} 缺少密钥", acct.name));
            cx.notify();
            return;
        }
        let ep = if acct.endpoint.trim().is_empty() {
            "oss-cn-hangzhou.aliyuncs.com".to_string()
        } else {
            acct.endpoint.clone()
        };
        self.reset_workspace_state();
        self.login_open = false;
        self.active_account = Some(acct.access_key_id.clone());
        self.access_key_id = acct.access_key_id.clone();
        self.access_key_secret = acct.access_key_secret.clone();
        self.endpoint = ep.clone();
        let _ = ffi::save_login_account(
            &acct.name,
            &acct.access_key_id,
            &acct.access_key_secret,
            &ep,
            self.direct,
        );
        match self.init_session_services(&acct.access_key_id, &acct.access_key_secret, &ep) {
            Ok(()) => self.load_buckets(cx),
            Err(e) => {
                self.status_msg = Some(format!("切换账号失败：{e}"));
                cx.notify();
            }
        }
    }

    pub(crate) fn toggle_star_location(
        &mut self,
        bucket: String,
        prefix: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if bucket.is_empty() {
            return;
        }
        if let Some(idx) = self
            .stars
            .iter()
            .position(|s| s.bucket == bucket && s.prefix == prefix)
        {
            let removed = self.stars.remove(idx);
            save_stars(&self.stars);
            self.status_msg = Some(format!("已取消收藏：{}", removed.name));
            cx.notify();
            return;
        }
        self.stars.push(StarEntry { name: name.clone(), bucket, prefix });
        save_stars(&self.stars);
        self.star_open = true;
        self.status_msg = Some(format!("已收藏：{name}"));
        cx.notify();
    }

    pub(crate) fn toggle_star_current(&mut self, cx: &mut Context<Self>) {
        if self.current_bucket.is_empty() {
            return;
        }
        let name = self
            .current_prefix
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.current_bucket)
            .to_string();
        self.toggle_star_location(
            self.current_bucket.clone(),
            self.current_prefix.clone(),
            name,
            cx,
        );
    }

    fn sign_presign_url(&self, bucket: &str, key: &str, expires_sec: u32) -> Result<String, String> {
        if self.access_key_id.is_empty() || self.access_key_secret.is_empty() {
            return Err("客户端未初始化".to_string());
        }
        let ep = if self.endpoint.trim().is_empty() {
            "oss-cn-hangzhou.aliyuncs.com"
        } else {
            self.endpoint.trim()
        };
        let client = OssClient::new(&self.access_key_id, &self.access_key_secret, ep)?;
        client.presign_url(bucket, key, expires_sec)
    }

    pub(crate) fn open_presign_modal(&mut self, item: OssItem, cx: &mut Context<Self>) {
        self.close_popovers();
        if item.is_dir {
            self.status_msg = Some("目录不支持生成临时链接".into());
            cx.notify();
            return;
        }
        let bucket = self.current_bucket.clone();
        let expires_sec = 3600;
        let (url, error) = match self.sign_presign_url(&bucket, &item.key, expires_sec) {
            Ok(u) => (Some(u), None),
            Err(e) => (None, Some(e)),
        };
        self.presign_modal = Some(PresignModalState {
            bucket,
            key: item.key,
            name: item.name,
            expires_sec,
            url,
            error,
            copied: false,
        });
        cx.notify();
    }

    pub(crate) fn open_presign_selected(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.selected_item().cloned() else {
            self.status_msg = Some("请先选中一个文件再生成临时链接".into());
            cx.notify();
            return;
        };
        self.open_presign_modal(item, cx);
    }

    pub(crate) fn set_presign_ttl(&mut self, expires_sec: u32, cx: &mut Context<Self>) {
        let Some((bucket, key)) = self
            .presign_modal
            .as_ref()
            .map(|p| (p.bucket.clone(), p.key.clone()))
        else {
            return;
        };
        let (url, error) = match self.sign_presign_url(&bucket, &key, expires_sec) {
            Ok(u) => (Some(u), None),
            Err(e) => (None, Some(e)),
        };
        if let Some(pm) = &mut self.presign_modal {
            pm.expires_sec = expires_sec;
            pm.url = url;
            pm.error = error;
            pm.copied = false;
        }
        cx.notify();
    }

    pub(crate) fn copy_presign_url(&mut self, cx: &mut Context<Self>) {
        let Some((url, secs)) = self
            .presign_modal
            .as_ref()
            .and_then(|p| p.url.clone().map(|u| (u, p.expires_sec)))
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        if let Some(pm) = &mut self.presign_modal {
            pm.copied = true;
        }
        let label = match secs {
            900 => "15 分钟",
            3600 => "1 小时",
            21600 => "6 小时",
            86400 => "24 小时",
            604800 => "7 天",
            _ => "临时",
        };
        self.status_msg = Some(format!("已复制 {label} 临时链接"));
        cx.notify();
    }

    pub(crate) fn selected_item(&self) -> Option<&OssItem> {
        let key = self.selected_key.as_ref()?;
        self.items.iter().find(|i| &i.key == key)
    }

    pub(crate) fn current_bucket_info(&self) -> Option<&Bucket> {
        self.buckets
            .iter()
            .chain(self.bucket_candidates.iter())
            .find(|b| b.name == self.current_bucket)
    }

    pub(crate) fn account_label(&self) -> String {
        if let Some(ak) = &self.active_account {
            if let Some(a) = self.accounts.iter().find(|a| &a.access_key_id == ak) {
                if !a.name.is_empty() {
                    return a.name.clone();
                }
            }
        }
        "All Accounts".into()
    }

    pub(crate) fn set_sort(&mut self, sort: SortBy, cx: &mut Context<Self>) {
        if self.sort_by == sort {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_by = sort;
            self.sort_asc = true;
        }
        self.open_menu = None;
        cx.notify();
    }
}

impl Render for OssupApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.login_open {
            return div()
                .size_full()
                .font(ui_font())
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(Self::handle_key_down))
                .child(self.render_login_page(cx))
                .into_any_element();
        }
        self.sync_visible_cache();
        let preview_modal = self.render_preview_modal(cx);
        let presign_modal = self.render_presign_modal(cx);
        let new_folder_modal = self.render_new_folder_modal(cx);
        let delete_confirm_modal = self.render_delete_confirm_modal(cx);
        let open_menu = self.open_menu;
        let win_w: f32 = window.viewport_size().width.into();
        let win_h: f32 = window.viewport_size().height.into();
        let eff_sidebar_w = self
            .sidebar_width
            .min((win_w * 0.34).max(SIDEBAR_MIN_W))
            .clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
        let sidebar_taken = if self.sidebar_open { eff_sidebar_w + 8.0 } else { 8.0 };
        let inspector_taken = if self.inspector_open { 282.0 } else { 0.0 };
        let workspace_w = (win_w - sidebar_taken - inspector_taken - 8.0).max(260.0);
        let context_menu = self.render_context_menu(win_w, win_h, cx);

        div()
            .relative()
            .size_full()
            .font(ui_font())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .bg(theme::bg_shell())
            .p(px(8.))
            .pl(if self.sidebar_open { px(0.) } else { px(8.) })
            .flex()
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if !this.resizing_sidebar {
                    return;
                }
                if ev.pressed_button != Some(MouseButton::Left) {
                    this.resizing_sidebar = false;
                } else {
                    let x: f32 = ev.position.x.into();
                    this.sidebar_width = x.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
                }
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.resizing_sidebar {
                        this.resizing_sidebar = false;
                        cx.notify();
                    }
                }),
            )
            .when(self.sidebar_open, |el| {
                el.child(self.render_sidebar(eff_sidebar_w, cx))
                    .child(self.render_sidebar_resizer(cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(14.))
                    .border_1()
                    .border_color(theme::border())
                    .bg(theme::bg_workspace())
                    .flex()
                    .flex_col()
                    .when(self.sync_view, |el| el.child(self.render_sync_view(cx)))
                    .when(!self.sync_view, |el| {
                        el.child(self.render_topbar(workspace_w, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                                            this.open_blank_context_menu(ev.position, cx);
                                        }),
                                    )
                                    .child(self.render_files(workspace_w, cx)),
                            )
                            .child(self.render_pager(workspace_w, cx))
                            .when_some(open_menu, |d, menu| {
                                d.child(self.render_top_menu_overlay(menu, workspace_w, cx))
                            })
                    }),
            )
            .when(self.inspector_open, |el| el.child(self.render_inspector(cx)))
            .when_some(context_menu, |el, menu| el.child(menu))
            .when_some(preview_modal, |el, modal| el.child(modal))
            .when_some(presign_modal, |el, modal| el.child(modal))
            .when_some(new_folder_modal, |el, modal| el.child(modal))
            .when_some(delete_confirm_modal, |el, modal| el.child(modal))
            .into_any_element()
    }
}

fn stars_file_path() -> Option<std::path::PathBuf> {
    ffi::default_config_dir().map(|d| d.join("stars.tsv"))
}

fn load_stars() -> Vec<StarEntry> {
    let Some(path) = stars_file_path() else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let bucket = parts.next()?.trim();
            let prefix = parts.next()?;
            let name = parts.next()?.trim();
            if bucket.is_empty() || name.is_empty() {
                return None;
            }
            Some(StarEntry {
                name: name.to_string(),
                bucket: bucket.to_string(),
                prefix: prefix.to_string(),
            })
        })
        .collect()
}

fn save_stars(stars: &[StarEntry]) {
    let Some(path) = stars_file_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut out = String::new();
    for s in stars {
        out.push_str(&clean(&s.bucket));
        out.push('\t');
        out.push_str(&clean(&s.prefix));
        out.push('\t');
        out.push_str(&clean(&s.name));
        out.push('\n');
    }
    let _ = std::fs::write(path, out);
}

fn buckets_cache_path(ak: &str) -> Option<std::path::PathBuf> {
    if ak.is_empty() {
        return None;
    }
    let safe: String = ak
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe.is_empty() {
        return None;
    }
    ffi::default_config_dir().map(|d| d.join(format!("buckets-{safe}.tsv")))
}

fn load_cached_buckets(ak: &str) -> Vec<Bucket> {
    let Some(path) = buckets_cache_path(ak) else {
        return Vec::new();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(5, '\t');
            let name = parts.next()?.trim();
            let location = parts.next()?;
            let storage_class = parts.next()?;
            let extranet_endpoint = parts.next()?;
            let creation_date = parts.next()?;
            if name.is_empty() {
                return None;
            }
            Some(Bucket {
                name: name.to_string(),
                location: location.to_string(),
                storage_class: storage_class.to_string(),
                extranet_endpoint: extranet_endpoint.to_string(),
                creation_date: creation_date.to_string(),
            })
        })
        .collect()
}

fn save_cached_buckets(ak: &str, buckets: &[Bucket]) {
    let Some(path) = buckets_cache_path(ak) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], "");
    let mut out = String::new();
    for b in buckets {
        out.push_str(&clean(&b.name));
        out.push('\t');
        out.push_str(&clean(&b.location));
        out.push('\t');
        out.push_str(&clean(&b.storage_class));
        out.push('\t');
        out.push_str(&clean(&b.extranet_endpoint));
        out.push('\t');
        out.push_str(&clean(&b.creation_date));
        out.push('\n');
    }
    let _ = std::fs::write(path, out);
}

fn main() {
    application()
        .with_assets(SpacedriveAssets::discover())
        .run(|cx: &mut App| {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1360.), px(840.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(860.), px(540.))),
                    app_id: Some("ossup".into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("OSSUP".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    focus: true,
                    ..Default::default()
                },
                |window, cx| {
                    cx.new(|cx| {
                        let app = OssupApp::new(cx);
                        window.focus(&app.focus_handle, cx);
                        app
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
