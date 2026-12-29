//! Top navigation/search toolbar, floating view/filter/sort menus, and bottom pager bar.

use gpui::{
    Context, ElementId, InteractiveElement, IntoElement, ObjectFit, ParentElement, ScrollStrategy,
    SharedString, StatefulInteractiveElement, Styled, div, img, prelude::*, px,
};

use crate::assets::{ICON_BUCKET, ICON_FOLDER, ui_icons};
use crate::ffi::TransferState;
use crate::ui::{icon_btn, menu_row, ui_icon};
use crate::{ActiveInput, CategoryFilter, OssupApp, SortBy, TopMenu, ViewMode, theme};

impl OssupApp {
    pub(crate) fn render_topbar(&self, workspace_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let loc_text = if self.current_bucket.is_empty() {
            "oss://".to_string()
        } else if self.current_prefix.is_empty() {
            self.current_bucket.clone()
        } else {
            format!(
                "{}/{}",
                self.current_bucket,
                self.current_prefix.trim_end_matches('/')
            )
        };
        let loc_icon = if self.current_prefix.is_empty() {
            ICON_BUCKET
        } else {
            ICON_FOLDER
        };
        let filter_active = self.category_filter != CategoryFilter::All;
        let current_starred = !self.current_bucket.is_empty()
            && self
                .stars
                .iter()
                .any(|s| s.bucket == self.current_bucket && s.prefix == self.current_prefix);

        // Exact pixel budget prevents right-side controls from clipping at any window width.
        let inner_w = (workspace_w - 24.0).max(240.0);
        let compact_views = inner_w < 530.0;
        let show_nav_arrows = inner_w >= 390.0;
        let show_center = inner_w >= 620.0;

        let views_w = if compact_views { 48.0 } else { 98.0 };
        let right_w = 28.0 * 4.0 + views_w + 5.0 * 4.0;
        let center_w = if show_center {
            (inner_w - 495.0).clamp(120.0, 220.0)
        } else {
            0.0
        };
        let left_fixed_w = if show_nav_arrows {
            28.0 * 4.0 + 6.0 * 4.0
        } else {
            28.0 * 2.0 + 6.0 * 2.0
        };
        let inter_gaps = if show_center { 20.0 } else { 10.0 };
        let loc_max_w = (inner_w - right_w - center_w - left_fixed_w - inter_gaps).clamp(0.0, 360.0);
        let show_loc_pill = loc_max_w >= 44.0;
        let editing_path = self.active_input == ActiveInput::Path;
        let editing_search = self.active_input == ActiveInput::Search;

        div()
            .w_full()
            .flex_shrink_0()
            .rounded_t(px(13.))
            .bg(theme::bg_topbar())
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .h(px(47.))
                    .px(px(12.))
                    .overflow_hidden()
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
                            .gap(px(6.))
                            .child(
                                icon_btn(
                                    "btn-sidebar",
                                    ui_icons::SIDEBAR,
                                    15.,
                                    if self.sidebar_open {
                                        theme::text()
                                    } else {
                                        theme::text_dull()
                                    },
                                    false,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sidebar_open = !this.sidebar_open;
                                    cx.notify();
                                })),
                            )
                            .when(show_nav_arrows, |el| {
                                el.child(
                                    icon_btn(
                                        "btn-back",
                                        ui_icons::BACK,
                                        15.,
                                        if self.history_idx > 0 {
                                            theme::text_dull()
                                        } else {
                                            theme::text_faint()
                                        },
                                        false,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
                                )
                                .child(
                                    icon_btn(
                                        "btn-fwd",
                                        ui_icons::FORWARD,
                                        15.,
                                        if self.history_idx + 1 < self.history.len() {
                                            theme::text_dull()
                                        } else {
                                            theme::text_faint()
                                        },
                                        false,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx))),
                                )
                            })
                            .when(show_loc_pill, |el| {
                                el.child(
                                    div()
                                        .id("loc-pill")
                                        .min_w_0()
                                        .when(editing_path, |d| d.w(px(loc_max_w)))
                                        .max_w(px(loc_max_w))
                                        .flex_shrink(1.)
                                        .h(px(30.))
                                        .px(px(10.))
                                        .rounded(px(8.))
                                        .bg(if editing_path {
                                            theme::bg_input()
                                        } else {
                                            theme::bg_box()
                                        })
                                        .border_1()
                                        .border_color(if editing_path {
                                            theme::accent()
                                        } else {
                                            theme::border()
                                        })
                                        .hover(|s| {
                                            if editing_path { s } else { s.bg(theme::bg_hover()) }
                                        })
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .gap(px(7.))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if this.active_input != ActiveInput::Path {
                                                this.begin_path_edit(window, cx);
                                            } else {
                                                this.path_selected_all = false;
                                                window.focus(&this.focus_handle, cx);
                                                cx.notify();
                                            }
                                        }))
                                        .child(
                                            img(SharedString::from(loc_icon))
                                                .size(px(16.))
                                                .flex_shrink_0()
                                                .object_fit(ObjectFit::Contain),
                                        )
                                        .child(if editing_path {
                                            let draft = self.path_draft.clone();
                                            let sel_all = self.path_selected_all;
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .overflow_hidden()
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .when(sel_all && !draft.is_empty(), |d| {
                                                            d.bg(gpui::rgba(0x249cff44))
                                                                .rounded(px(3.))
                                                                .px(px(2.))
                                                        })
                                                        .whitespace_nowrap()
                                                        .text_sm()
                                                        .text_color(theme::text())
                                                        .child(draft),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(1.5))
                                                        .h(px(14.))
                                                        .ml(px(1.))
                                                        .flex_shrink_0()
                                                        .bg(theme::accent()),
                                                )
                                                .into_any_element()
                                        } else {
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis_middle()
                                                .text_sm()
                                                .text_color(theme::text())
                                                .child(loc_text)
                                                .into_any_element()
                                        }),
                                )
                            })
                            .child(
                                icon_btn(
                                    "btn-refresh",
                                    ui_icons::REFRESH,
                                    15.,
                                    if self.loading {
                                        theme::text_faint()
                                    } else {
                                        theme::accent()
                                    },
                                    false,
                                )
                                .rounded_full()
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    )
                    // Clean blank live search box
                    .when(show_center, |el| {
                        let q = self.search_query.clone();
                        let has_q = !q.is_empty();
                        el.child(
                            div()
                                .id("search-pill")
                                .w(px(center_w))
                                .flex_shrink_0()
                                .h(px(30.))
                                .px(px(10.))
                                .rounded(px(8.))
                                .bg(theme::bg_input())
                                .border_1()
                                .border_color(if editing_search {
                                    theme::accent()
                                } else {
                                    theme::border()
                                })
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.begin_search_edit(window, cx);
                                }))
                                .child(ui_icon(
                                    ui_icons::SEARCH,
                                    13.,
                                    if editing_search || has_q {
                                        theme::text_dull()
                                    } else {
                                        theme::text_faint()
                                    },
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .when(has_q, |d| {
                                            d.child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(theme::text())
                                                    .child(q),
                                            )
                                        })
                                        .when(editing_search, |d| {
                                            d.child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(13.))
                                                    .ml(px(1.))
                                                    .flex_shrink_0()
                                                    .bg(theme::accent()),
                                            )
                                        }),
                                )
                                .when(has_q, |d| {
                                    d.child(
                                        div()
                                            .id("search-clear")
                                            .size(px(18.))
                                            .flex_shrink_0()
                                            .rounded(px(4.))
                                            .hover(|s| s.bg(theme::bg_hover()))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.search_query.clear();
                                                cx.notify();
                                            }))
                                            .child(ui_icon(
                                                ui_icons::CLOSE,
                                                11.,
                                                theme::text_faint(),
                                            )),
                                    )
                                }),
                        )
                    })
                    // Right group: Star, Views, Filter, Sort, Inspector
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(
                                icon_btn(
                                    "btn-star",
                                    ui_icons::STAR,
                                    15.,
                                    if current_starred || self.open_menu == Some(TopMenu::Star) {
                                        theme::accent()
                                    } else {
                                        theme::text_dull()
                                    },
                                    self.open_menu == Some(TopMenu::Star),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_top_menu(TopMenu::Star, cx);
                                })),
                            )
                            .child(
                                div()
                                    .id("btn-views")
                                    .w(px(views_w))
                                    .h(px(28.))
                                    .rounded(px(7.))
                                    .bg(if self.open_menu == Some(TopMenu::Views) {
                                        theme::bg_selected()
                                    } else {
                                        theme::bg_box()
                                    })
                                    .border_1()
                                    .border_color(if self.open_menu == Some(TopMenu::Views) {
                                        theme::border_strong()
                                    } else {
                                        theme::border()
                                    })
                                    .hover(|s| s.bg(theme::bg_hover()))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.))
                                    .whitespace_nowrap()
                                    .text_xs()
                                    .text_color(if self.open_menu == Some(TopMenu::Views) {
                                        theme::text()
                                    } else {
                                        theme::text_dull()
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_top_menu(TopMenu::Views, cx);
                                    }))
                                    .child(ui_icon(
                                        self.view_mode.icon(),
                                        14.,
                                        if self.open_menu == Some(TopMenu::Views) {
                                            theme::text()
                                        } else {
                                            theme::text_dull()
                                        },
                                    ))
                                    .when(!compact_views, |el| {
                                        el.child(self.view_mode.button_text())
                                    })
                                    .child(ui_icon(ui_icons::CHEVRON, 12., theme::text_faint())),
                            )
                            .child(
                                icon_btn(
                                    "btn-filter",
                                    ui_icons::SLIDERS,
                                    15.,
                                    if filter_active || self.open_menu == Some(TopMenu::Filter) {
                                        theme::accent()
                                    } else {
                                        theme::text_dull()
                                    },
                                    filter_active || self.open_menu == Some(TopMenu::Filter),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_top_menu(TopMenu::Filter, cx);
                                })),
                            )
                            .child(
                                icon_btn(
                                    "btn-sort",
                                    ui_icons::SORT,
                                    15.,
                                    if self.open_menu == Some(TopMenu::Sort) {
                                        theme::accent()
                                    } else {
                                        theme::text_dull()
                                    },
                                    self.open_menu == Some(TopMenu::Sort),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_top_menu(TopMenu::Sort, cx);
                                })),
                            )
                            .child(
                                icon_btn(
                                    "btn-inspector",
                                    ui_icons::INFO,
                                    15.,
                                    if self.inspector_open {
                                        theme::accent()
                                    } else {
                                        theme::text_dull()
                                    },
                                    self.inspector_open,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.inspector_open = !this.inspector_open;
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .child(div().w_full().h(px(1.)).bg(theme::border()))
    }

    fn toggle_top_menu(&mut self, target: TopMenu, cx: &mut Context<Self>) {
        let next = if self.open_menu == Some(target) {
            None
        } else {
            Some(target)
        };
        self.close_popovers();
        self.open_menu = next;
        cx.notify();
    }

    pub(crate) fn render_top_menu_overlay(
        &self,
        menu: TopMenu,
        workspace_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let inner_w = (workspace_w - 24.0).max(240.0);
        let views_w = if inner_w < 530.0 { 48.0 } else { 98.0 };
        let (panel_w, raw_right): (f32, f32) = match menu {
            TopMenu::Star => (220.0, 111.0 + views_w + 5.0),
            TopMenu::Views => (164.0, 111.0),
            TopMenu::Filter => (164.0, 78.0),
            TopMenu::Sort => (164.0, 45.0),
        };
        let right_off = raw_right.min((workspace_w - panel_w - 12.0).max(12.0));

        let mut panel = div()
            .id("top-menu-overlay")
            .occlude()
            .absolute()
            .top(px(52.))
            .right(px(right_off))
            .w(px(panel_w))
            .p(px(4.))
            .rounded(px(10.))
            .bg(theme::bg_menu())
            .border_1()
            .border_color(theme::border_strong())
            .flex()
            .flex_col()
            .gap(px(2.));

        match menu {
            TopMenu::Star => {
                let has_loc = !self.current_bucket.is_empty();
                let current_starred = has_loc
                    && self
                        .stars
                        .iter()
                        .any(|s| s.bucket == self.current_bucket && s.prefix == self.current_prefix);
                let cur_bucket = self.current_bucket.clone();
                let cur_prefix = self.current_prefix.clone();
                let stars = self.stars.clone();

                if has_loc {
                    panel = panel
                        .child(
                            div()
                                .id("star-menu-toggle-cur")
                                .h(px(30.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .hover(|s| s.bg(theme::bg_hover()))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_xs()
                                .text_color(if current_starred {
                                    theme::accent()
                                } else {
                                    theme::text()
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_star_current(cx);
                                }))
                                .child(ui_icon(
                                    ui_icons::STAR,
                                    13.,
                                    if current_starred {
                                        theme::accent()
                                    } else {
                                        theme::text_dull()
                                    },
                                ))
                                .child(if current_starred {
                                    "取消收藏当前目录"
                                } else {
                                    "收藏当前目录"
                                }),
                        )
                        .child(div().my(px(2.)).w_full().h(px(1.)).bg(theme::border()));
                }

                if stars.is_empty() {
                    panel = panel.child(
                        div()
                            .px(px(8.))
                            .py(px(8.))
                            .text_xs()
                            .text_color(theme::text_faint())
                            .child("暂无收藏目录"),
                    );
                } else {
                    panel = panel.child(
                        div()
                            .id("star-menu-scroll")
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(stars.into_iter().enumerate().map(|(i, s)| {
                                let active = cur_bucket == s.bucket && cur_prefix == s.prefix;
                                let sb_open = s.bucket.clone();
                                let sp_open = s.prefix.clone();
                                let sb_del = s.bucket.clone();
                                let sp_del = s.prefix.clone();
                                let sn_del = s.name.clone();
                                div()
                                    .w_full()
                                    .h(px(30.))
                                    .px(px(6.))
                                    .rounded(px(6.))
                                    .when(active, |d| d.bg(theme::bg_selected()))
                                    .hover(|st| st.bg(theme::bg_hover()))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .id(("tstar", i))
                                            .min_w_0()
                                            .flex_1()
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(7.))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_menu = None;
                                                this.navigate_to(
                                                    sb_open.clone(),
                                                    sp_open.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                img(SharedString::from(ICON_FOLDER))
                                                    .size(px(15.))
                                                    .flex_shrink_0()
                                                    .object_fit(ObjectFit::Contain),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(if active {
                                                        theme::accent()
                                                    } else {
                                                        theme::text()
                                                    })
                                                    .child(s.name),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(("tstar-rm", i))
                                            .size(px(20.))
                                            .flex_shrink_0()
                                            .rounded(px(5.))
                                            .hover(|st| st.bg(theme::bg_box()))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_star_location(
                                                    sb_del.clone(),
                                                    sp_del.clone(),
                                                    sn_del.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(ui_icon(
                                                ui_icons::CLOSE,
                                                11.,
                                                theme::text_faint(),
                                            )),
                                    )
                            })),
                    );
                }
            }
            TopMenu::Views => {
                let modes = [ViewMode::Grid, ViewMode::Details, ViewMode::List, ViewMode::Tiles];
                panel = panel.children(modes.into_iter().enumerate().map(|(i, m)| {
                    let active = self.view_mode == m;
                    let label = if active {
                        format!("✓  {}", m.label())
                    } else {
                        format!("    {}", m.label())
                    };
                    menu_row(ElementId::Name(format!("vm-{i}").into()), active, label).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if this.view_mode != m {
                                this.clear_pending_thumbs();
                                this.view_mode = m;
                                this.files_scroll.scroll_to_item(0, ScrollStrategy::Top);
                            }
                            this.open_menu = None;
                            cx.notify();
                        }),
                    )
                }));
            }
            TopMenu::Filter => {
                panel = panel.children(CategoryFilter::ALL.into_iter().enumerate().map(|(i, f)| {
                    let active = self.category_filter == f;
                    let label = if active {
                        format!("✓  {}", f.label())
                    } else {
                        format!("    {}", f.label())
                    };
                    menu_row(ElementId::Name(format!("flt-{i}").into()), active, label).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.category_filter = f;
                            this.open_menu = None;
                            cx.notify();
                        }),
                    )
                }));
            }
            TopMenu::Sort => {
                let cur = self.sort_by;
                panel = panel.children(SortBy::ALL.into_iter().enumerate().map(|(i, s)| {
                    let active = cur == s;
                    let label = if active {
                        format!("✓  {}", s.label())
                    } else {
                        format!("    {}", s.label())
                    };
                    menu_row(ElementId::Name(format!("srt-{i}").into()), active, label).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.set_sort(s, cx);
                        }),
                    )
                }));
            }
        }
        panel
    }

    pub(crate) fn render_pager(&self, workspace_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = workspace_w < 460.0;
        let from = if self.items.is_empty() {
            0
        } else {
            self.page_index * (self.page_size as usize) + 1
        };
        let to = self.page_index * (self.page_size as usize) + self.items.len();

        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .rounded_b(px(13.))
            .bg(theme::bg_inspector())
            .flex()
            .flex_col()
            .child(div().w_full().h(px(1.)).bg(theme::border()))
            .child(
                div()
                    .w_full()
                    .h(px(37.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("pager-prev")
                            .flex_shrink_0()
                            .h(px(26.))
                            .px(px(9.))
                            .rounded(px(7.))
                            .bg(theme::bg_box())
                            .border_1()
                            .border_color(theme::border())
                            .hover(|s| s.bg(theme::bg_hover()))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .whitespace_nowrap()
                            .text_xs()
                            .text_color(if self.page_index > 0 {
                                theme::text_dull()
                            } else {
                                theme::text_faint()
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.page_index > 0 {
                                    this.page_index -= 1;
                                    this.refresh(cx);
                                }
                            }))
                            .child(ui_icon(
                                ui_icons::BACK,
                                12.,
                                if self.page_index > 0 {
                                    theme::text_dull()
                                } else {
                                    theme::text_faint()
                                },
                            ))
                            .when(!compact, |el| el.child("上一页")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_xs()
                            .text_color(theme::text_dull())
                            .child(if compact {
                                format!("P{} · {from}–{to}", self.page_index + 1)
                            } else {
                                format!("第 {} 页 · {}–{} 项", self.page_index + 1, from, to)
                            }),
                    )
                    .child(
                        div()
                            .id("pager-next")
                            .flex_shrink_0()
                            .h(px(26.))
                            .px(px(9.))
                            .rounded(px(7.))
                            .bg(theme::bg_box())
                            .border_1()
                            .border_color(theme::border())
                            .hover(|s| s.bg(theme::bg_hover()))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .whitespace_nowrap()
                            .text_xs()
                            .text_color(if self.has_next {
                                theme::text_dull()
                            } else {
                                theme::text_faint()
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.has_next {
                                    this.page_index += 1;
                                    this.refresh(cx);
                                }
                            }))
                            .when(!compact, |el| el.child("下一页"))
                            .child(ui_icon(
                                ui_icons::FORWARD,
                                12.,
                                if self.has_next {
                                    theme::text_dull()
                                } else {
                                    theme::text_faint()
                                },
                            )),
                    )
                    // Transfer progress or inline status
                    .child({
                        let running = self
                            .transfers
                            .iter()
                            .find(|t| t.status.state == TransferState::Running);
                        div()
                            .min_w_0()
                            .flex_1()
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .when_some(running, |el, tr| {
                                let verb = if tr.is_upload { "上传" } else { "下载" };
                                let info = if tr.status.speed.is_empty() {
                                    format!("{verb} {} · {:.0}%", tr.label, tr.status.percent)
                                } else {
                                    format!(
                                        "{verb} {} · {:.0}% · {}",
                                        tr.label, tr.status.percent, tr.status.speed
                                    )
                                };
                                let task = tr.task.clone();
                                el.child(
                                    div()
                                        .id("pager-xfer-jump")
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme::accent())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sync_view = true;
                                            cx.notify();
                                        }))
                                        .child(info),
                                )
                                .child(
                                    div()
                                        .id("xfer-cancel")
                                        .h(px(22.))
                                        .px(px(7.))
                                        .flex_shrink_0()
                                        .rounded(px(5.))
                                        .bg(theme::bg_box())
                                        .border_1()
                                        .border_color(theme::border())
                                        .hover(|s| s.bg(theme::bg_hover()))
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .text_color(theme::dot_close())
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |_, _, _, _| {
                                            if let Some(tk) = &task {
                                                if let Ok(g) = tk.lock() {
                                                    g.cancel();
                                                }
                                            }
                                        }))
                                        .child("取消"),
                                )
                            })
                            .when(running.is_none() && !compact, |el| {
                                el.child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme::text_faint())
                                        .child(self.status_msg.clone().unwrap_or_default()),
                                )
                            })
                    })
                    // Page size dropdown
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .when(!compact, |el| {
                                el.child(
                                    div()
                                        .whitespace_nowrap()
                                        .text_xs()
                                        .text_color(theme::text_faint())
                                        .child("每页"),
                                )
                            })
                            .child(
                                div()
                                    .id("pager-size-btn")
                                    .h(px(26.))
                                    .px(px(10.))
                                    .rounded(px(7.))
                                    .bg(theme::bg_box())
                                    .border_1()
                                    .border_color(theme::border())
                                    .hover(|s| s.bg(theme::bg_hover()))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .whitespace_nowrap()
                                    .text_xs()
                                    .text_color(theme::text())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let next = !this.pager_menu_open;
                                        this.close_popovers();
                                        this.pager_menu_open = next;
                                        cx.notify();
                                    }))
                                    .child(if compact {
                                        format!("{}", self.page_size)
                                    } else {
                                        format!("{} 条", self.page_size)
                                    })
                                    .child(ui_icon(ui_icons::CHEVRON, 12., theme::text_faint())),
                            )
                            .when(self.pager_menu_open, |el| {
                                let cur = self.page_size;
                                el.child(
                                    div()
                                        .absolute()
                                        .right_0()
                                        .bottom(px(32.))
                                        .w(px(108.))
                                        .p(px(4.))
                                        .rounded(px(10.))
                                        .bg(theme::bg_menu())
                                        .border_1()
                                        .border_color(theme::border_strong())
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .children([100u32, 500, 1000].into_iter().map(|sz| {
                                            let sel = sz == cur;
                                            let label = if sel {
                                                format!("✓  {sz} 条")
                                            } else {
                                                format!("    {sz} 条")
                                            };
                                            menu_row(
                                                ElementId::Name(format!("psize-{sz}").into()),
                                                sel,
                                                label,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.page_size = sz;
                                                this.page_index = 0;
                                                this.page_tokens = vec![String::new()];
                                                this.pager_menu_open = false;
                                                this.refresh(cx);
                                            }))
                                        })),
                                )
                            }),
                    ),
            )
    }
}
