//! Virtualized file explorer views (Grid, Details, List, Tiles) + cached filtering/sorting.

use std::cmp::Ordering;
use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Styled, div, prelude::*, px, uniform_list,
};

use crate::assets::{resolve_icon, ui_icons};
use crate::ffi::OssItem;
use crate::thumbs::render_item_thumb;
use crate::ui::{format_iso_time, format_size, middle_truncate, ui_icon};
use crate::{ActiveInput, ContextMenuState, OssupApp, SortBy, ViewMode, theme};

impl OssupApp {
    pub(crate) fn sync_visible_cache(&mut self) {
        if self.visible_sig.0 == self.items_gen
            && self.visible_sig.1 == self.search_query
            && self.visible_sig.2 == self.category_filter
            && self.visible_sig.3 == self.sort_by
            && self.visible_sig.4 == self.sort_asc
        {
            return;
        }

        let q = self.search_query.trim().to_ascii_lowercase();
        let mut out: Vec<OssItem> = self
            .items
            .iter()
            .filter(|i| self.category_filter.matches(i))
            .filter(|i| q.is_empty() || i.name.to_ascii_lowercase().contains(&q))
            .cloned()
            .collect();

        let sort_by = self.sort_by;
        let asc = self.sort_asc;
        out.sort_by(|a, b| {
            match (a.is_dir, b.is_dir) {
                (true, false) => return Ordering::Less,
                (false, true) => return Ordering::Greater,
                _ => {}
            }
            let ord = match sort_by {
                SortBy::Name => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
                SortBy::Modified => a.modified.cmp(&b.modified),
                SortBy::Kind => resolve_icon(&a.name, a.is_dir)
                    .category
                    .cmp(resolve_icon(&b.name, b.is_dir).category)
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
                SortBy::Size => a
                    .size
                    .cmp(&b.size)
                    .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            };
            if asc { ord } else { ord.reverse() }
        });

        self.visible_sig = (
            self.items_gen,
            self.search_query.clone(),
            self.category_filter,
            self.sort_by,
            self.sort_asc,
        );
        self.visible_cache = Arc::new(out);
    }

    pub(crate) fn handle_item_click(
        &mut self,
        key: String,
        is_dir: bool,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        self.close_popovers();
        self.active_input = ActiveInput::None;
        self.selected_key = Some(key.clone());
        if click_count >= 2 {
            if is_dir {
                let b = self.current_bucket.clone();
                self.navigate_to(b, key, cx);
            } else if let Some(item) = self.items.iter().find(|i| i.key == key).cloned() {
                self.open_preview(item, cx);
            }
        } else {
            cx.notify();
        }
    }

    pub(crate) fn open_context_menu(
        &mut self,
        key: String,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.close_popovers();
        self.active_input = ActiveInput::None;
        self.selected_key = Some(key.clone());
        if let Some(item) = self.items.iter().find(|i| i.key == key).cloned() {
            self.context_menu = Some(ContextMenuState { pos, item });
        }
        cx.notify();
    }

    pub(crate) fn render_context_menu(
        &self,
        win_w: f32,
        win_h: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let cm = self.context_menu.as_ref()?;
        let item = cm.item.clone();
        let x: f32 = cm.pos.x.into();
        let y: f32 = cm.pos.y.into();
        let left = x.clamp(8.0, (win_w - 196.0).max(8.0));
        let top = y.clamp(8.0, (win_h - 176.0).max(8.0));
        let oss_uri = format!("oss://{}/{}", self.current_bucket, item.key);
        let is_starred = item.is_dir
            && self
                .stars
                .iter()
                .any(|s| s.bucket == self.current_bucket && s.prefix == item.key);

        let cm_row = |id: &'static str, icon_path: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(9.))
                .rounded(px(6.))
                .hover(|s| s.bg(theme::bg_hover()))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_xs()
                .text_color(theme::text())
                .cursor_pointer()
                .child(ui_icon(icon_path, 13., theme::text_dull()))
                .child(label)
        };

        let mut menu = div()
            .id("file-ctx-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(184.))
            .p(px(4.))
            .rounded(px(10.))
            .bg(theme::bg_menu())
            .border_1()
            .border_color(theme::border_strong())
            .flex()
            .flex_col()
            .gap(px(2.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        if item.is_dir {
            let open_key = item.key.clone();
            let dl_item = item.clone();
            let star_key = item.key.clone();
            let star_name = item.name.clone();
            menu = menu
                .child(cm_row("cm-open-dir", ui_icons::EXTERNAL, "打开目录").on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        let b = this.current_bucket.clone();
                        this.navigate_to(b, open_key.clone(), cx);
                    }),
                ))
                .child(
                    cm_row("cm-dl-dir", ui_icons::DOWNLOAD, "下载目录到本地").on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.context_menu = None;
                            this.start_download_item(dl_item.clone(), cx);
                        }),
                    ),
                )
                .child(
                    cm_row(
                        "cm-star-dir",
                        ui_icons::STAR,
                        if is_starred { "取消收藏目录" } else { "收藏该目录" },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        let b = this.current_bucket.clone();
                        this.toggle_star_location(b, star_key.clone(), star_name.clone(), cx);
                    })),
                );
        } else {
            let prev_item = item.clone();
            let dl_item = item.clone();
            let ps_item = item.clone();
            menu = menu
                .child(cm_row("cm-preview", ui_icons::EXTERNAL, "预览").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.context_menu = None;
                        this.open_preview(prev_item.clone(), cx);
                    },
                )))
                .child(
                    cm_row("cm-download", ui_icons::DOWNLOAD, "下载到本地").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.context_menu = None;
                            this.start_download_item(dl_item.clone(), cx);
                        },
                    )),
                )
                .child(
                    cm_row("cm-presign", ui_icons::SHARE, "生成临时链接").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.open_presign_modal(ps_item.clone(), cx);
                        },
                    )),
                );
        }

        menu = menu.child(
            cm_row("cm-copy-uri", ui_icons::COPY, "复制 oss:// 路径").on_click(cx.listener(
                move |this, _, _, cx| {
                    this.context_menu = None;
                    cx.write_to_clipboard(ClipboardItem::new_string(oss_uri.clone()));
                    this.status_msg = Some("已复制 oss:// 路径".into());
                    cx.notify();
                },
            )),
        );

        Some(
            div()
                .id("ctx-menu-backdrop")
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        cx.notify();
                    }),
                )
                .child(menu)
                .into_any_element(),
        )
    }

    pub(crate) fn render_files(&self, workspace_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.visible_cache.clone();
        let item_count = items.len();

        match self.view_mode {
            ViewMode::Details => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(10.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(26.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .mb(px(4.))
                        .border_b_1()
                        .border_color(theme::border())
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .text_xs()
                        .text_color(theme::text_faint())
                        .child(div().min_w_0().flex_1().child("名称"))
                        .child(div().w(px(136.)).flex_shrink_0().child("修改日期"))
                        .child(div().w(px(76.)).flex_shrink_0().child("类型"))
                        .child(div().w(px(76.)).flex_shrink_0().text_right().child("大小")),
                )
                .child(
                    uniform_list(
                        "file-details-ulist",
                        item_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                            for i in range.clone() {
                                this.request_visible_thumb(&items[i], window, cx);
                            }
                            let selected_key = this.selected_key.as_deref();
                            range
                                .map(|i| {
                                    let item = &items[i];
                                    let is_sel = selected_key == Some(item.key.as_str());
                                    let key_click = item.key.clone();
                                    let key_rc = item.key.clone();
                                    let is_dir = item.is_dir;
                                    let kind = resolve_icon(&item.name, is_dir).category;
                                    let thumb = this.thumb_for_item(item);
                                    div().w_full().h(px(36.)).pb(px(2.)).child(
                                        div()
                                            .id(ElementId::Name(format!("row-{i}").into()))
                                            .w_full()
                                            .h(px(34.))
                                            .px(px(10.))
                                            .rounded(px(8.))
                                            .when(is_sel, |d| d.bg(theme::bg_selected()))
                                            .hover(|s| s.bg(theme::bg_hover()))
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.handle_item_click(
                                                        key_click.clone(),
                                                        is_dir,
                                                        ev.click_count,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.open_context_menu(
                                                        key_rc.clone(),
                                                        ev.position,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(render_item_thumb(item, thumb, 20.))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_sm()
                                                    .text_color(theme::text())
                                                    .child(item.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(136.))
                                                    .flex_shrink_0()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(theme::text_faint())
                                                    .child(format_iso_time(&item.modified)),
                                            )
                                            .child(
                                                div()
                                                    .w(px(76.))
                                                    .flex_shrink_0()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(theme::text_faint())
                                                    .child(kind),
                                            )
                                            .child(
                                                div()
                                                    .w(px(76.))
                                                    .flex_shrink_0()
                                                    .text_right()
                                                    .text_xs()
                                                    .text_color(theme::text_dull())
                                                    .child(if is_dir {
                                                        "—".into()
                                                    } else {
                                                        format_size(item.size)
                                                    }),
                                            ),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(&self.files_scroll)
                    .flex_1()
                    .w_full(),
                )
                .into_any_element(),

            ViewMode::List => {
                let cols = ((workspace_w - 28.0) / 242.0).floor().max(1.0) as usize;
                let row_count = item_count.div_ceil(cols);
                uniform_list(
                    "file-list-ulist",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                        for row_idx in range.clone() {
                            let start = row_idx * cols;
                            let end = (start + cols).min(items.len());
                            for i in start..end {
                                this.request_visible_thumb(&items[i], window, cx);
                            }
                        }
                        let selected_key = this.selected_key.as_deref();
                        range
                            .map(|row_idx| {
                                let start = row_idx * cols;
                                let end = (start + cols).min(items.len());
                                div()
                                    .w_full()
                                    .h(px(36.))
                                    .pb(px(6.))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .children((start..end).map(|i| {
                                        let item = &items[i];
                                        let is_sel = selected_key == Some(item.key.as_str());
                                        let key_click = item.key.clone();
                                        let key_rc = item.key.clone();
                                        let is_dir = item.is_dir;
                                        let thumb = this.thumb_for_item(item);
                                        div()
                                            .id(ElementId::Name(format!("lst-{i}").into()))
                                            .w(px(236.))
                                            .h(px(30.))
                                            .px(px(8.))
                                            .rounded(px(7.))
                                            .when(is_sel, |d| d.bg(theme::bg_selected()))
                                            .hover(|s| s.bg(theme::bg_hover()))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.handle_item_click(
                                                        key_click.clone(),
                                                        is_dir,
                                                        ev.click_count,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.open_context_menu(
                                                        key_rc.clone(),
                                                        ev.position,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(render_item_thumb(item, thumb, 18.))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(theme::text())
                                                    .child(item.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .text_color(theme::text_faint())
                                                    .child(if is_dir {
                                                        "".into()
                                                    } else {
                                                        format_size(item.size)
                                                    }),
                                            )
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.files_scroll)
                .flex_1()
                .size_full()
                .p(px(14.))
                .into_any_element()
            }

            ViewMode::Tiles => {
                let cols = ((workspace_w - 32.0) / 242.0).floor().max(1.0) as usize;
                let row_count = item_count.div_ceil(cols);
                uniform_list(
                    "file-tiles-ulist",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                        for row_idx in range.clone() {
                            let start = row_idx * cols;
                            let end = (start + cols).min(items.len());
                            for i in start..end {
                                this.request_visible_thumb(&items[i], window, cx);
                            }
                        }
                        let selected_key = this.selected_key.as_deref();
                        range
                            .map(|row_idx| {
                                let start = row_idx * cols;
                                let end = (start + cols).min(items.len());
                                div()
                                    .w_full()
                                    .h(px(72.))
                                    .pb(px(10.))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .children((start..end).map(|i| {
                                        let item = &items[i];
                                        let is_sel = selected_key == Some(item.key.as_str());
                                        let key_click = item.key.clone();
                                        let key_rc = item.key.clone();
                                        let is_dir = item.is_dir;
                                        let kind = resolve_icon(&item.name, is_dir).category;
                                        let thumb = this.thumb_for_item(item);
                                        let meta = if is_dir {
                                            "folder".to_string()
                                        } else {
                                            format!("{kind} · {}", format_size(item.size))
                                        };
                                        div()
                                            .id(ElementId::Name(format!("tile-{i}").into()))
                                            .w(px(232.))
                                            .h(px(62.))
                                            .px(px(10.))
                                            .rounded(px(10.))
                                            .bg(if is_sel {
                                                theme::bg_selected()
                                            } else {
                                                theme::bg_box()
                                            })
                                            .border_1()
                                            .border_color(if is_sel {
                                                theme::accent()
                                            } else {
                                                theme::border()
                                            })
                                            .hover(|s| s.bg(theme::bg_hover()))
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.handle_item_click(
                                                        key_click.clone(),
                                                        is_dir,
                                                        ev.click_count,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.open_context_menu(
                                                        key_rc.clone(),
                                                        ev.position,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(render_item_thumb(item, thumb, 40.))
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.))
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(theme::text())
                                                            .child(item.name.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_xs()
                                                            .text_color(theme::text_faint())
                                                            .child(meta),
                                                    ),
                                            )
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.files_scroll)
                .flex_1()
                .size_full()
                .p(px(16.))
                .into_any_element()
            }

            ViewMode::Grid => {
                let cols = ((workspace_w - 36.0) / 140.0).floor().max(1.0) as usize;
                let row_count = item_count.div_ceil(cols);
                uniform_list(
                    "file-grid-ulist",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                        for row_idx in range.clone() {
                            let start = row_idx * cols;
                            let end = (start + cols).min(items.len());
                            for i in start..end {
                                this.request_visible_thumb(&items[i], window, cx);
                            }
                        }
                        let selected_key = this.selected_key.as_deref();
                        range
                            .map(|row_idx| {
                                let start = row_idx * cols;
                                let end = (start + cols).min(items.len());
                                div()
                                    .w_full()
                                    .h(px(164.))
                                    .pb(px(16.))
                                    .flex()
                                    .items_start()
                                    .gap(px(16.))
                                    .children((start..end).map(|i| {
                                        let item = &items[i];
                                        let is_sel = selected_key == Some(item.key.as_str());
                                        let key_click = item.key.clone();
                                        let key_rc = item.key.clone();
                                        let is_dir = item.is_dir;
                                        let thumb = this.thumb_for_item(item);
                                        let short_name = middle_truncate(&item.name, 20);
                                        let sub = if is_dir {
                                            "Folder".to_string()
                                        } else {
                                            format_size(item.size)
                                        };
                                        div()
                                            .id(ElementId::Name(format!("card-{i}").into()))
                                            .w(px(124.))
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .py(px(6.))
                                            .px(px(4.))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.handle_item_click(
                                                        key_click.clone(),
                                                        is_dir,
                                                        ev.click_count,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                                    this.open_context_menu(
                                                        key_rc.clone(),
                                                        ev.position,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .size(px(86.))
                                                    .mb(px(8.))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(render_item_thumb(item, thumb, 84.)),
                                            )
                                            .child(
                                                div()
                                                    .max_w(px(118.))
                                                    .px(px(7.))
                                                    .py(px(2.))
                                                    .rounded(px(6.))
                                                    .when(is_sel, |d| d.bg(theme::accent()))
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(if is_sel {
                                                        gpui::rgb(0xffffff)
                                                    } else {
                                                        theme::text()
                                                    })
                                                    .child(short_name),
                                            )
                                            .child(
                                                div()
                                                    .mt(px(2.))
                                                    .text_xs()
                                                    .text_color(theme::text_faint())
                                                    .child(sub),
                                            )
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.files_scroll)
                .flex_1()
                .size_full()
                .p(px(18.))
                .into_any_element()
            }
        }
    }
}
