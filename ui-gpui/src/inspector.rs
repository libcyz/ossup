//! Right-hand inspector panel (Info / Storage).

use gpui::{
    ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::*, px,
};

use crate::assets::{resolve_icon, ui_icons};
use crate::thumbs::render_item_thumb;
use crate::ui::{
    format_iso_time, format_size, meta_row, middle_truncate, render_thumb, sec_head, ui_icon,
};
use crate::{InspectorTab, OssupApp, theme};

impl OssupApp {
    pub(crate) fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sel = self.selected_item().cloned();
        let bucket_info = self.current_bucket_info().cloned();
        let title = sel
            .as_ref()
            .map(|i| i.name.clone())
            .unwrap_or_else(|| self.current_bucket.clone());
        let is_dir = sel.as_ref().map(|i| i.is_dir).unwrap_or(true);
        let icon_meta = resolve_icon(&title, is_dir);
        let oss_uri = if self.current_bucket.is_empty() {
            "oss://".into()
        } else {
            match &sel {
                Some(i) => format!("oss://{}/{}", self.current_bucket, i.key),
                None => format!("oss://{}/{}", self.current_bucket, self.current_prefix),
            }
        };
        let bucket_created = bucket_info
            .as_ref()
            .map(|b| format_iso_time(&b.creation_date))
            .unwrap_or_else(|| "—".into());
        let latest_mod = self
            .latest_modified
            .as_deref()
            .map(format_iso_time)
            .filter(|s| s != "—");

        let tab_btn = |id: &'static str, icon_path: &'static str, tab: InspectorTab| {
            let active = self.inspector_tab == tab;
            div()
                .id(id)
                .flex_1()
                .h(px(28.))
                .rounded(px(6.))
                .when(active, |d| d.bg(theme::bg_selected()))
                .hover(|s| s.bg(theme::bg_hover()))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.inspector_tab = tab;
                    cx.notify();
                }))
                .child(ui_icon(
                    icon_path,
                    15.,
                    if active { theme::text() } else { theme::text_faint() },
                ))
        };

        div()
            .w(px(274.))
            .h_full()
            .ml(px(8.))
            .flex_shrink_0()
            .rounded(px(14.))
            .border_1()
            .border_color(theme::border())
            .bg(theme::bg_inspector())
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .m(px(10.))
                    .p(px(3.))
                    .rounded(px(9.))
                    .bg(theme::bg_box())
                    .border_1()
                    .border_color(theme::border())
                    .flex()
                    .gap(px(2.))
                    .child(tab_btn("tab-info", ui_icons::INFO, InspectorTab::Info))
                    .child(tab_btn("tab-storage", ui_icons::PIN, InspectorTab::Storage)),
            )
            .child(
                div()
                    .id("insp-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(12.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .w_full()
                                    .h(px(172.))
                                    .mb(px(10.))
                                    .rounded(px(12.))
                                    .bg(theme::bg_shell())
                                    .border_1()
                                    .border_color(theme::border())
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(match &sel {
                                        Some(item) => render_item_thumb(
                                            item,
                                            self.thumb_for_item(item),
                                            152.,
                                        ),
                                        None => render_thumb(&title, is_dir, 112.)
                                            .into_any_element(),
                                    }),
                            )
                            .child(
                                div()
                                    .max_w(px(240.))
                                    .truncate()
                                    .text_sm()
                                    .text_color(theme::text())
                                    .child(middle_truncate(&title, 26)),
                            )
                            .child(
                                div()
                                    .mt(px(2.))
                                    .text_xs()
                                    .text_color(theme::text_faint())
                                    .child(icon_meta.category),
                            ),
                    )
                    // Tab 1: Info
                    .when(self.inspector_tab == InspectorTab::Info, |el| {
                        let size_s = sel
                            .as_ref()
                            .map(|i| if i.is_dir { "—".into() } else { format_size(i.size) })
                            .unwrap_or_else(|| format!("{} items", self.items.len()));
                        let ext_s = if is_dir {
                            "—".into()
                        } else {
                            title
                                .rsplit_once('.')
                                .map(|(_, e)| e.to_ascii_lowercase())
                                .unwrap_or_else(|| "—".into())
                        };
                        let modified_s = match &sel {
                            Some(i) if !i.modified.is_empty() => format_iso_time(&i.modified),
                            None => latest_mod.clone().unwrap_or_else(|| bucket_created.clone()),
                            _ => bucket_created.clone(),
                        };
                        let show_created = is_dir && bucket_created != "—";
                        let class_s = sel
                            .as_ref()
                            .map(|i| i.storage_class.clone())
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                bucket_info
                                    .as_ref()
                                    .map(|b| b.storage_class.clone())
                                    .filter(|s| !s.is_empty())
                            })
                            .unwrap_or_else(|| "Standard".into());

                        el.child(
                            div()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .flex_col()
                                .gap(px(7.))
                                .child(sec_head(ui_icons::INFO, "DETAILS"))
                                .child(meta_row("Size", size_s))
                                .child(meta_row("Extension", ext_s))
                                .child(meta_row("Kind", icon_meta.category.into()))
                                .child(meta_row("Storage Class", class_s)),
                        )
                        .child(
                            div()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .flex_col()
                                .gap(px(7.))
                                .child(sec_head(ui_icons::CALENDAR, "DATES"))
                                .when(show_created, |d| {
                                    d.child(meta_row("Created", bucket_created.clone()))
                                })
                                .child(meta_row("Modified", modified_s)),
                        )
                        .child(
                            div()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .flex_col()
                                .gap(px(7.))
                                .child(sec_head(ui_icons::HARD_DRIVE, "STORAGE"))
                                .child(meta_row("Bucket", self.current_bucket.clone()))
                                .child(meta_row("Path", middle_truncate(&oss_uri, 24)))
                                .child(meta_row("Endpoint", self.endpoint.clone())),
                        )
                    })
                    // Tab 2: Storage
                    .when(self.inspector_tab == InspectorTab::Storage, |el| {
                        let uri_copy = oss_uri.clone();
                        let region_s = bucket_info
                            .as_ref()
                            .map(|b| b.location.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| {
                                self.endpoint
                                    .strip_suffix(".aliyuncs.com")
                                    .unwrap_or(&self.endpoint)
                                    .to_string()
                            });

                        el.child(
                            div()
                                .pt(px(12.))
                                .border_t_1()
                                .border_color(theme::border())
                                .flex()
                                .flex_col()
                                .gap(px(9.))
                                .child(sec_head(ui_icons::PIN, "OSS ENDPOINT"))
                                .child(meta_row("Bucket", self.current_bucket.clone()))
                                .child(meta_row("Region", region_s))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.))
                                        .child(div().text_xs().text_color(theme::text_faint()).child("Endpoint"))
                                        .child(
                                            div()
                                                .w_full()
                                                .px(px(8.))
                                                .py(px(6.))
                                                .rounded(px(7.))
                                                .bg(theme::bg_shell())
                                                .border_1()
                                                .border_color(theme::border())
                                                .truncate()
                                                .text_xs()
                                                .text_color(theme::text())
                                                .child(self.endpoint.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .p(px(8.))
                                        .rounded(px(8.))
                                        .bg(theme::bg_shell())
                                        .border_1()
                                        .border_color(theme::border())
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .text_xs()
                                                .text_color(theme::accent())
                                                .child(oss_uri.clone()),
                                        )
                                        .child(
                                            div()
                                                .id("storage-copy-uri")
                                                .size(px(26.))
                                                .flex_shrink_0()
                                                .rounded(px(6.))
                                                .bg(theme::bg_box())
                                                .border_1()
                                                .border_color(theme::border())
                                                .hover(|s| s.bg(theme::bg_hover()))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                                        uri_copy.clone(),
                                                    ));
                                                    this.status_msg = Some("已复制 oss:// 路径".into());
                                                    cx.notify();
                                                }))
                                                .child(ui_icon(ui_icons::COPY, 13., theme::text_dull())),
                                        ),
                                ),
                        )
                    }),
            )
            // Bottom temporary-link button
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .rounded_b(px(13.))
                    .bg(theme::bg_shell())
                    .flex()
                    .flex_col()
                    .child(div().w_full().h(px(1.)).bg(theme::border()))
                    .child(
                        div().h(px(39.)).flex().items_center().justify_center().child(
                            div()
                                .id("insp-link")
                                .size(px(28.))
                                .rounded(px(7.))
                                .hover(|s| s.bg(theme::bg_hover()))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_presign_selected(cx);
                                }))
                                .child(ui_icon(ui_icons::EXTERNAL, 15., theme::text_dull())),
                        ),
                    ),
            )
    }
}
