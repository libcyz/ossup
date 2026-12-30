//! Sync transfers page (upload/download queue, real-time progress bars, cancel/clear).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ParentElement, PathPromptOptions,
    StatefulInteractiveElement, Styled, div, prelude::*, px, relative,
};

use crate::assets::ui_icons;
use crate::ffi::{OssItem, TransferState, TransferStatus, TransferTask};
use crate::ui::{box_btn, ui_icon};
use crate::{OssupApp, TransferEntry, theme};

const CURL_UPLOAD_MAX_BYTES: u64 = 100 * 1024 * 1024;

impl OssupApp {
    pub(crate) fn resolve_ossutil_bin(&self) -> String {
        let bin_name = if cfg!(windows) { "ossutil.exe" } else { "ossutil" };
        if !self.ossutil_path.trim().is_empty()
            && std::path::Path::new(self.ossutil_path.trim()).is_file()
        {
            return self.ossutil_path.trim().to_string();
        }
        let candidates = [
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("binaries").join(bin_name))),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("../Resources/binaries").join(bin_name))),
            Some(
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../binaries")
                    .join(bin_name),
            ),
            Some(PathBuf::from("binaries").join(bin_name)),
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".local/bin").join(bin_name)),
            Some(PathBuf::from("/usr/local/bin").join(bin_name)),
            Some(PathBuf::from("/usr/bin").join(bin_name)),
        ];
        for cand in candidates.into_iter().flatten() {
            if cand.is_file() {
                return cand.to_string_lossy().into_owned();
            }
        }
        String::new()
    }

    pub(crate) fn running_transfer_count(&self) -> usize {
        self.transfers
            .iter()
            .filter(|t| t.status.state == TransferState::Running)
            .count()
    }

    pub(crate) fn start_download_item(&mut self, item: OssItem, cx: &mut Context<Self>) {
        if self.access_key_id.is_empty() {
            self.status_msg = Some("请先配置 OSS 账号凭证".into());
            cx.notify();
            return;
        }
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".into());
        let default_dir = PathBuf::from(home).join("Downloads");
        let _ = std::fs::create_dir_all(&default_dir);

        if item.is_dir {
            let rx = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("选择保存目录".into()),
            });
            cx.spawn(async move |this, cx| match rx.await {
                Ok(Ok(Some(mut dirs))) => {
                    let Some(dir) = dirs.pop() else { return };
                    let target = dir.join(&item.name);
                    let _ = this.update(cx, |app, cx| app.launch_download(item, target, cx));
                }
                Ok(Err(_)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.status_msg = Some("无法打开系统目录选择器".into());
                        cx.notify();
                    });
                }
                _ => {}
            })
            .detach();
        } else {
            let rx = cx.prompt_for_new_path(&default_dir, Some(&item.name));
            cx.spawn(async move |this, cx| match rx.await {
                Ok(Ok(Some(target))) => {
                    let _ = this.update(cx, |app, cx| app.launch_download(item, target, cx));
                }
                Ok(Err(_)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.status_msg = Some("无法打开系统保存对话框".into());
                        cx.notify();
                    });
                }
                _ => {}
            })
            .detach();
        }
    }

    fn launch_download(&mut self, item: OssItem, target_path: PathBuf, cx: &mut Context<Self>) {
        // Use built-in C libcurl streaming for single files (exact byte-level progress);
        // use ossutil for recursive directory downloads.
        let ossutil_bin = if item.is_dir {
            self.resolve_ossutil_bin()
        } else {
            String::new()
        };
        if item.is_dir && ossutil_bin.is_empty() {
            self.status_msg = Some("下载目录需要先配置传输组件，单文件可直接下载".into());
            cx.notify();
            return;
        }
        if let Some(parent) = target_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut target = target_path.to_string_lossy().into_owned();
        if item.is_dir {
            let _ = std::fs::create_dir_all(&target_path);
            if !target.ends_with('/') && !target.ends_with('\\') {
                target.push(std::path::MAIN_SEPARATOR);
            }
        }
        let source = format!("oss://{}/{}", self.current_bucket, item.key);
        let detail = format!("保存到 {}", target_path.display());
        self.spawn_transfer(false, item.name, detail, source, target, ossutil_bin, item.is_dir, cx);
    }

    pub(crate) fn start_upload_picker(&mut self, directories: bool, cx: &mut Context<Self>) {
        if self.access_key_id.is_empty() || self.current_bucket.is_empty() {
            self.status_msg = Some("请先选择一个 Bucket 再上传".into());
            cx.notify();
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: !directories,
            prompt: Some(if directories { "选择要上传的目录".into() } else { "选择要上传的文件".into() }),
        });
        cx.spawn(async move |this, cx| match rx.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update(cx, |app, cx| {
                    for path in paths {
                        app.launch_upload(path, directories, cx);
                    }
                });
            }
            Ok(Err(_)) => {
                let _ = this.update(cx, |app, cx| {
                    app.status_msg = Some("无法打开系统文件选择器".into());
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    fn launch_upload(&mut self, local_path: PathBuf, is_dir: bool, cx: &mut Context<Self>) {
        let Some(name) = local_path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return;
        };
        let file_size = std::fs::metadata(&local_path).map(|m| m.len()).unwrap_or(0);
        let use_ossutil = is_dir || file_size > CURL_UPLOAD_MAX_BYTES;
        let ossutil_bin = if use_ossutil { self.resolve_ossutil_bin() } else { String::new() };
        if is_dir && ossutil_bin.is_empty() {
            self.status_msg = Some("上传目录需要先配置传输组件，单文件可直接上传".into());
            cx.notify();
            return;
        }
        let target = if is_dir {
            format!("oss://{}/{}{}/", self.current_bucket, self.current_prefix, name)
        } else {
            format!("oss://{}/{}{}", self.current_bucket, self.current_prefix, name)
        };
        let source = local_path.to_string_lossy().into_owned();
        let detail = format!("上传到 {target}");
        self.spawn_transfer(true, name, detail, source, target, ossutil_bin, is_dir, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_transfer(
        &mut self,
        is_upload: bool,
        label: String,
        detail: String,
        source: String,
        target: String,
        ossutil_bin: String,
        recursive: bool,
        cx: &mut Context<Self>,
    ) {
        let proxy_url = if self.direct {
            self.direct_tunnel.as_ref().map(|t| t.proxy_url())
        } else {
            None
        };

        let Ok(task) = TransferTask::start(
            &self.access_key_id,
            &self.access_key_secret,
            &self.endpoint,
            &ossutil_bin,
            proxy_url.as_deref(),
            &source,
            &target,
            self.jobs,
            self.parallel,
            self.part_size_mb,
            recursive,
        ) else {
            self.status_msg = Some(if is_upload {
                "无法启动上传，请检查文件路径或权限".into()
            } else {
                "无法启动下载，请检查保存路径权限".into()
            });
            cx.notify();
            return;
        };

        let task = Arc::new(Mutex::new(task));
        let id = self.next_transfer_id;
        self.next_transfer_id += 1;

        self.transfers.insert(
            0,
            TransferEntry {
                id,
                is_upload,
                label: label.clone(),
                detail,
                task: Some(task.clone()),
                status: TransferStatus {
                    state: TransferState::Running,
                    percent: 0.0,
                    speed: String::new(),
                },
            },
        );
        self.status_msg = Some(format!(
            "{} {label}",
            if is_upload { "开始上传" } else { "开始下载" }
        ));
        cx.notify();

        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| loop {
            bg.timer(Duration::from_millis(200)).await;
            let st = {
                let Ok(guard) = task.lock() else { break };
                guard.poll()
            };
            let done = st.state != TransferState::Running;
            let keep = this
                .update(cx, |app, cx| {
                    if let Some(entry) = app.transfers.iter_mut().find(|t| t.id == id) {
                        entry.status = st.clone();
                        if done {
                            entry.task = None;
                            let verb = if entry.is_upload { "上传" } else { "下载" };
                            app.status_msg = Some(match st.state {
                                TransferState::Done => format!("{verb}完成：{}", entry.label),
                                TransferState::Cancelled => format!("已取消{verb}：{}", entry.label),
                                _ => format!("{verb}未能完成，请检查网络或路径权限"),
                            });
                            if entry.is_upload && st.state == TransferState::Done {
                                app.refresh(cx);
                            }
                        }
                        cx.notify();
                        return !done;
                    }
                    false
                })
                .unwrap_or(false);
            if !keep {
                break;
            }
        })
        .detach();
    }

    pub(crate) fn render_sync_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let target_label = if self.current_bucket.is_empty() {
            "未选择目标 Bucket".to_string()
        } else {
            format!("目标：oss://{}/{}", self.current_bucket, self.current_prefix)
        };
        let has_finished = self
            .transfers
            .iter()
            .any(|t| t.status.state != TransferState::Running);

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            // Sync header bar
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
                            .h(px(47.))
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
                                    .child(ui_icon(ui_icons::SYNC, 16., theme::accent()))
                                    .child(div().text_sm().text_color(theme::text()).child("传输任务"))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_xs()
                                            .text_color(theme::text_faint())
                                            .child(target_label),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        box_btn("sync-ul-file", 28.)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_upload_picker(false, cx);
                                            }))
                                            .child("上传文件"),
                                    )
                                    .child(
                                        box_btn("sync-ul-dir", 28.)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.start_upload_picker(true, cx);
                                            }))
                                            .child("上传目录"),
                                    )
                                    .when(has_finished, |el| {
                                        el.child(
                                            box_btn("sync-clear", 28.)
                                                .text_color(theme::text_dull())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.transfers.retain(|t| {
                                                        t.status.state == TransferState::Running
                                                    });
                                                    cx.notify();
                                                }))
                                                .child("清空已完成"),
                                        )
                                    })
                                    .child(
                                        box_btn("sync-back", 28.)
                                            .text_color(theme::text_dull())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.sync_view = false;
                                                cx.notify();
                                            }))
                                            .child("返回文件"),
                                    ),
                            ),
                    )
                    .child(div().w_full().h(px(1.)).bg(theme::border())),
            )
            // Task list
            .child(if self.transfers.is_empty() {
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .child(ui_icon(ui_icons::SYNC, 28., theme::text_faint()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme::text_dull())
                            .child("暂无传输任务"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme::text_faint())
                            .child("可在文件列表右键下载，或点击右上角上传文件与目录"),
                    )
                    .into_any_element()
            } else {
                div()
                    .id("sync-list-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(self.transfers.iter().map(|t| {
                        let running = t.status.state == TransferState::Running;
                        let pct = t.status.percent.clamp(0.0, 100.0) as f32 / 100.0;
                        let status_text = match t.status.state {
                            TransferState::Running => {
                                if t.status.speed.is_empty() {
                                    format!("{:.0}%", t.status.percent)
                                } else {
                                    format!("{:.0}% · {}", t.status.percent, t.status.speed)
                                }
                            }
                            TransferState::Done => "已完成".into(),
                            TransferState::Cancelled => "已取消".into(),
                            TransferState::Failed => "失败".into(),
                        };
                        let status_color = match t.status.state {
                            TransferState::Running => theme::accent(),
                            TransferState::Done => theme::dot_max(),
                            TransferState::Cancelled => theme::text_faint(),
                            TransferState::Failed => theme::dot_close(),
                        };
                        let task_opt = t.task.clone();
                        let tid = t.id;

                        div()
                            .w_full()
                            .p(px(12.))
                            .rounded(px(10.))
                            .bg(theme::bg_box())
                            .border_1()
                            .border_color(theme::border())
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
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
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .px(px(6.))
                                                    .py(px(2.))
                                                    .rounded(px(5.))
                                                    .bg(theme::bg_selected())
                                                    .text_xs()
                                                    .text_color(if t.is_upload {
                                                        theme::dot_max()
                                                    } else {
                                                        theme::accent()
                                                    })
                                                    .child(if t.is_upload { "上传" } else { "下载" }),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_sm()
                                                    .text_color(theme::text())
                                                    .child(t.label.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(status_color)
                                                    .child(status_text),
                                            )
                                            .when(running, |el| {
                                                el.child(
                                                    div()
                                                        .id(ElementId::Name(
                                                            format!("sync-cancel-{tid}").into(),
                                                        ))
                                                        .h(px(22.))
                                                        .px(px(8.))
                                                        .rounded(px(6.))
                                                        .bg(theme::bg_shell())
                                                        .border_1()
                                                        .border_color(theme::border())
                                                        .hover(|s| s.bg(theme::bg_hover()))
                                                        .flex()
                                                        .items_center()
                                                        .text_xs()
                                                        .text_color(theme::dot_close())
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(move |_, _, _, _| {
                                                            if let Some(tk) = &task_opt {
                                                                if let Ok(g) = tk.lock() {
                                                                    g.cancel();
                                                                }
                                                            }
                                                        }))
                                                        .child("取消"),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_xs()
                                    .text_color(theme::text_faint())
                                    .child(t.detail.clone()),
                            )
                            // Progress bar track
                            .child(
                                div()
                                    .w_full()
                                    .h(px(5.))
                                    .rounded_full()
                                    .bg(theme::bg_shell())
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(pct))
                                            .rounded_full()
                                            .bg(status_color),
                                    ),
                            )
                    }))
                    .into_any_element()
            })
    }
}
