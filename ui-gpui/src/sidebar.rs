//! Left navigation sidebar (accounts, buckets, starred directories, sync/network).

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, WindowControlArea, div, img, prelude::*, px,
    uniform_list,
};

use crate::assets::{ICON_BUCKET, ICON_FOLDER, ui_icons};
use crate::ui::ui_icon;
use crate::{OssupApp, SIDEBAR_MAX_W, SIDEBAR_MIN_W, theme};

impl OssupApp {
    pub(crate) fn render_sidebar(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let acct_label = self.account_label();
        let bucket_count = self.buckets.len();
        let stars = self.stars.clone();
        let cur_bucket = self.current_bucket.clone();
        let cur_prefix = self.current_prefix.clone();

        let nav_row = |id: ElementId, icon: &'static str, label: String, active: bool| {
            div()
                .id(id)
                .w_full()
                .min_w_0()
                .h(px(30.))
                .px(px(8.))
                .rounded(px(8.))
                .overflow_hidden()
                .when(active, |d| d.bg(theme::bg_selected()))
                .hover(|s| s.bg(theme::bg_hover()))
                .flex()
                .items_center()
                .gap(px(8.))
                .cursor_pointer()
                .child(
                    img(SharedString::from(icon))
                        .size(px(17.))
                        .flex_shrink_0()
                        .object_fit(ObjectFit::Contain),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_sm()
                        .text_color(if active {
                            theme::text()
                        } else {
                            theme::text_dull()
                        })
                        .child(label),
                )
        };

        div()
            .relative()
            .w(px(width))
            .min_w(px(SIDEBAR_MIN_W))
            .max_w(px(SIDEBAR_MAX_W))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .px(px(10.))
            .pb(px(4.))
            .bg(theme::bg_shell())
            // Window traffic lights
            .child(
                div()
                    .h(px(34.))
                    .window_control_area(WindowControlArea::Drag)
                    .flex()
                    .items_center()
                    .px(px(4.))
                    .gap(px(8.))
                    .child(
                        div()
                            .id("win-close")
                            .size(px(12.))
                            .rounded_full()
                            .bg(theme::dot_close())
                            .cursor_pointer()
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        div()
                            .id("win-min")
                            .size(px(12.))
                            .rounded_full()
                            .bg(theme::dot_min())
                            .cursor_pointer()
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                    .child(
                        div()
                            .id("win-max")
                            .size(px(12.))
                            .rounded_full()
                            .bg(theme::dot_max())
                            .cursor_pointer()
                            .on_click(|_, window, _| window.zoom_window()),
                    ),
            )
            // Account switcher pill
            .child(
                div().pt(px(2.)).pb(px(10.)).child(
                    div()
                        .id("acct-pill")
                        .h(px(34.))
                        .px(px(10.))
                        .rounded(px(9.))
                        .bg(theme::bg_box())
                        .border_1()
                        .border_color(theme::border())
                        .hover(|s| s.bg(theme::bg_hover()))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.account_menu_open;
                            this.close_popovers();
                            this.account_menu_open = next;
                            cx.notify();
                        }))
                        .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(theme::accent()))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_sm()
                                .text_color(theme::text())
                                .child(acct_label),
                        )
                        .child(ui_icon(ui_icons::CHEVRON, 13., theme::text_faint())),
                ),
            )
            .when(self.account_menu_open, |el| {
                let accounts = self.accounts.clone();
                let active_ak = self.active_account.clone();
                el.child(
                    div()
                        .mb(px(8.))
                        .p(px(4.))
                        .rounded(px(10.))
                        .bg(theme::bg_menu())
                        .border_1()
                        .border_color(theme::border_strong())
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(accounts.into_iter().enumerate().map(|(i, acct)| {
                            let is_cur = active_ak.as_deref() == Some(acct.access_key_id.as_str());
                            let label = if acct.name.is_empty() {
                                acct.access_key_id.clone()
                            } else {
                                acct.name.clone()
                            };
                            div()
                                .id(ElementId::Name(format!("acct-item-{i}").into()))
                                .px(px(8.))
                                .py(px(5.))
                                .rounded(px(6.))
                                .when(is_cur, |d| d.bg(theme::bg_selected()))
                                .hover(|s| s.bg(theme::bg_hover()))
                                .text_xs()
                                .text_color(if is_cur {
                                    theme::accent()
                                } else {
                                    theme::text_dull()
                                })
                                .truncate()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.switch_account(acct.clone(), cx);
                                }))
                                .child(label)
                        }))
                        .child(div().my(px(2.)).w_full().h(px(1.)).bg(theme::border()))
                        .child(
                            div()
                                .id("acct-open-login")
                                .px(px(8.))
                                .py(px(5.))
                                .rounded(px(6.))
                                .hover(|s| s.bg(theme::bg_hover()))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_xs()
                                .text_color(theme::text())
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_login_page(window, cx);
                                }))
                                .child(ui_icon(ui_icons::PLUS, 12., theme::text_dull()))
                                .child("添加 / 切换账号"),
                        ),
                )
            })
            // Buckets & Star lists
            .child(
                div()
                    .id("sidebar-scroll")
                    .w_full()
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .id("sec-buckets-toggle")
                                    .h(px(24.))
                                    .px(px(8.))
                                    .rounded(px(6.))
                                    .hover(|s| s.bg(theme::bg_hover()))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.buckets_open = !this.buckets_open;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .text_xs()
                                            .text_color(theme::text_faint())
                                            .child(ui_icon(
                                                if self.buckets_open {
                                                    ui_icons::CHEVRON
                                                } else {
                                                    ui_icons::CHEVRON_RIGHT
                                                },
                                                12.,
                                                theme::text_faint(),
                                            ))
                                            .child("Buckets"),
                                    ),
                            )
                            .when(self.buckets_open, |el| {
                                if bucket_count == 0 {
                                    return el.when(self.bucket_probing, |d| {
                                        d.child(
                                            div()
                                                .h(px(28.))
                                                .px(px(10.))
                                                .flex()
                                                .items_center()
                                                .text_xs()
                                                .text_color(theme::text_faint())
                                                .child("加载中…"),
                                        )
                                    });
                                }
                                let list_h = ((bucket_count as f32) * 32.0).min(256.0);
                                el.child(
                                    div().w_full().h(px(list_h)).child(
                                        uniform_list(
                                            "sidebar-buckets-list",
                                            bucket_count,
                                            cx.processor(
                                                move |this,
                                                      range: std::ops::Range<usize>,
                                                      window,
                                                      cx| {
                                                    if range.end + 3 >= this.buckets.len()
                                                        && !this.bucket_probing
                                                        && this.has_more_bucket_candidates()
                                                    {
                                                        let next_target = this.buckets.len() + 12;
                                                        cx.defer_in(window, move |app, _, cx| {
                                                            app.request_more_buckets(
                                                                next_target,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                    range
                                                        .filter_map(|i| {
                                                            let b = this.buckets.get(i)?;
                                                            let active =
                                                                this.current_bucket == b.name
                                                                    && this.current_prefix.is_empty();
                                                            let bname = b.name.clone();
                                                            Some(
                                                                div()
                                                                    .w_full()
                                                                    .h(px(32.))
                                                                    .py(px(1.))
                                                                    .child(
                                                                        div()
                                                                            .id(ElementId::Name(
                                                                                format!("bkt-{i}")
                                                                                    .into(),
                                                                            ))
                                                                            .w_full()
                                                                            .min_w_0()
                                                                            .h(px(30.))
                                                                            .px(px(8.))
                                                                            .rounded(px(8.))
                                                                            .overflow_hidden()
                                                                            .when(active, |d| {
                                                                                d.bg(
                                                                                    theme::bg_selected(),
                                                                                )
                                                                            })
                                                                            .hover(|s| {
                                                                                s.bg(
                                                                                    theme::bg_hover(),
                                                                                )
                                                                            })
                                                                            .flex()
                                                                            .items_center()
                                                                            .gap(px(8.))
                                                                            .cursor_pointer()
                                                                            .on_click(
                                                                                cx.listener(
                                                                                    move |app,
                                                                                          _,
                                                                                          _,
                                                                                          cx| {
                                                                                        app.navigate_to(
                                                                                            bname.clone(),
                                                                                            String::new(),
                                                                                            cx,
                                                                                        );
                                                                                    },
                                                                                ),
                                                                            )
                                                                            .child(
                                                                                img(
                                                                                    SharedString::from(
                                                                                        ICON_BUCKET,
                                                                                    ),
                                                                                )
                                                                                .size(px(17.))
                                                                                .flex_shrink_0()
                                                                                .object_fit(
                                                                                    ObjectFit::Contain,
                                                                                ),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .min_w_0()
                                                                                    .flex_1()
                                                                                    .truncate()
                                                                                    .text_sm()
                                                                                    .text_color(
                                                                                        if active {
                                                                                            theme::text()
                                                                                        } else {
                                                                                            theme::text_dull()
                                                                                        },
                                                                                    )
                                                                                    .child(
                                                                                        b.name
                                                                                            .clone(),
                                                                                    ),
                                                                            ),
                                                                    ),
                                                            )
                                                        })
                                                        .collect::<Vec<_>>()
                                                },
                                            ),
                                        )
                                        .size_full()
                                        .track_scroll(&self.buckets_scroll),
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .h(px(24.))
                                    .px(px(8.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .id("sec-star-toggle")
                                            .flex_1()
                                            .h_full()
                                            .rounded(px(6.))
                                            .hover(|s| s.bg(theme::bg_hover()))
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .text_xs()
                                            .text_color(theme::text_faint())
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.star_open = !this.star_open;
                                                cx.notify();
                                            }))
                                            .child(ui_icon(
                                                if self.star_open {
                                                    ui_icons::CHEVRON
                                                } else {
                                                    ui_icons::CHEVRON_RIGHT
                                                },
                                                12.,
                                                theme::text_faint(),
                                            ))
                                            .child("Star"),
                                    )
                                    .child(
                                        div()
                                            .id("star-add")
                                            .size(px(20.))
                                            .flex_shrink_0()
                                            .rounded(px(5.))
                                            .hover(|s| s.bg(theme::bg_hover()))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_star_current(cx);
                                            }))
                                            .child(ui_icon(ui_icons::PLUS, 13., theme::text_dull())),
                                    ),
                            )
                            .when(self.star_open, |el| {
                                el.children(stars.into_iter().enumerate().map(|(i, s)| {
                                    let active = cur_bucket == s.bucket && cur_prefix == s.prefix;
                                    let sb = s.bucket.clone();
                                    let sp = s.prefix.clone();
                                    nav_row(
                                        ElementId::Name(format!("star-{i}").into()),
                                        ICON_FOLDER,
                                        s.name,
                                        active,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.navigate_to(sb.clone(), sp.clone(), cx);
                                    }))
                                }))
                            }),
                    ),
            )
            // Bottom footer
            .child(
                div()
                    .pt(px(8.))
                    .mt(px(6.))
                    .border_t_1()
                    .border_color(theme::border())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child({
                        let active_count = self.running_transfer_count();
                        div()
                            .id("foot-sync")
                            .h(px(30.))
                            .px(px(8.))
                            .rounded(px(8.))
                            .when(self.sync_view, |d| d.bg(theme::bg_selected()))
                            .hover(|s| s.bg(theme::bg_hover()))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_sm()
                            .text_color(if self.sync_view {
                                theme::text()
                            } else {
                                theme::text_dull()
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_popovers();
                                this.sync_view = !this.sync_view;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(ui_icon(
                                        ui_icons::SYNC,
                                        15.,
                                        if self.sync_view || active_count > 0 {
                                            theme::accent()
                                        } else {
                                            theme::text_dull()
                                        },
                                    ))
                                    .child("Sync"),
                            )
                            .when(active_count > 0, |el| {
                                el.child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(theme::accent())
                                        .text_xs()
                                        .text_color(gpui::rgb(0xffffff))
                                        .child(format!("{active_count}")),
                                )
                            })
                    }),
            )
    }

    pub(crate) fn render_sidebar_resizer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar-resizer")
            .w(px(8.))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .flex()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(theme::bg_box()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.resizing_sidebar = true;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(2.))
                    .h(px(40.))
                    .rounded_full()
                    .bg(if self.resizing_sidebar {
                        theme::accent()
                    } else {
                        theme::border()
                    }),
            )
    }
}
