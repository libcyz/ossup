//! Shared UI primitives and formatting helpers for OSSUP GPUI views.

use gpui::{
    Div, ElementId, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ObjectFit, ParentElement, Rgba, SharedString, Stateful,
    StatefulInteractiveElement, Styled, WindowControlArea, div, img, prelude::*, px, svg,
};

use crate::assets::resolve_icon;
use crate::theme;

/// Traffic-light window controls paired with a separate sibling drag spacer.
/// Keeping `WindowControlArea::Drag` off the buttons ensures Windows `WM_NCHITTEST`
/// never swallows button clicks as `HTCAPTION`, while Linux drags via `start_window_move`.
pub fn window_titlebar_controls(prefix: &'static str) -> Div {
    let dot_btn = |idx: usize, bg: Rgba| {
        div()
            .id((prefix, idx))
            .size(px(16.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().size(px(12.)).rounded_full().bg(bg))
    };

    div()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    dot_btn(0, theme::dot_close()).on_click(|_, window, cx| {
                        window.remove_window();
                        cx.quit();
                    }),
                )
                .child(
                    dot_btn(1, theme::dot_min())
                        .on_click(|_, window, _| window.minimize_window()),
                )
                .child(
                    dot_btn(2, theme::dot_max())
                        .on_click(|_, window, _| window.zoom_window()),
                ),
        )
        .child(
            div()
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(MouseButton::Left, |ev, window, _| {
                    if ev.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                }),
        )
}

pub fn ui_icon(path: &'static str, size_px: f32, color: Rgba) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

/// Cross-platform UI font with Regular (400) CJK fallback.
pub fn ui_font() -> Font {
    #[cfg(target_os = "macos")]
    let (family, fallbacks) = (".SystemUIFont", vec!["PingFang SC", "Hiragino Sans GB"]);
    #[cfg(target_os = "windows")]
    let (family, fallbacks) = ("Segoe UI", vec!["Microsoft YaHei UI", "Microsoft YaHei"]);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let (family, fallbacks) = (
        ".SystemUIFont",
        vec![
            "Noto Sans Mono CJK SC",
            "Droid Sans Fallback",
            "WenQuanYi Micro Hei",
            "Source Han Sans SC",
            "Noto Sans CJK SC",
        ],
    );

    Font {
        family: family.into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(
            fallbacks.into_iter().map(String::from).collect(),
        )),
        weight: FontWeight::NORMAL,
        style: FontStyle::Normal,
    }
}

pub fn render_thumb(name: &str, is_dir: bool, size_px: f32) -> impl IntoElement {
    let icon = resolve_icon(name, is_dir);
    let badge_px = (size_px * 0.42).round();
    let mut box_el = div()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size_px))
        .flex_shrink_0()
        .child(
            img(SharedString::from(icon.base))
                .size(px(size_px))
                .object_fit(ObjectFit::Contain),
        );
    if let Some(badge) = icon.badge {
        box_el = box_el.child(
            div()
                .absolute()
                .inset_0()
                .pt(px(size_px * 0.12))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(SharedString::from(badge))
                        .size(px(badge_px))
                        .object_fit(ObjectFit::Contain),
                ),
        );
    }
    box_el
}

pub fn icon_btn(
    id: impl Into<ElementId>,
    icon_path: &'static str,
    icon_px: f32,
    color: Rgba,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(28.))
        .flex_shrink_0()
        .rounded(px(7.))
        .when(active, |d| d.bg(theme::bg_selected()))
        .hover(|s| s.bg(theme::bg_hover()))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .child(ui_icon(icon_path, icon_px, color))
}

pub fn box_btn(id: impl Into<ElementId>, h_px: f32) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(h_px))
        .px(px(10.))
        .rounded(px(8.))
        .bg(theme::bg_box())
        .border_1()
        .border_color(theme::border())
        .hover(|s| s.bg(theme::bg_hover()))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_xs()
        .text_color(theme::text())
        .cursor_pointer()
}

pub fn menu_row(id: impl Into<ElementId>, active: bool, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(8.))
        .py(px(6.))
        .rounded(px(6.))
        .when(active, |d| d.bg(theme::bg_selected()))
        .hover(|s| s.bg(theme::bg_hover()))
        .text_xs()
        .text_color(if active { theme::accent() } else { theme::text() })
        .cursor_pointer()
        .child(label)
}

pub fn sec_head(icon_path: &'static str, title: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_xs()
        .text_color(theme::accent())
        .child(ui_icon(icon_path, 12., theme::accent()))
        .child(title)
}

pub fn meta_row(k: &'static str, v: String) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .text_xs()
        .child(div().flex_shrink_0().text_color(theme::text_faint()).child(k))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_right()
                .truncate()
                .text_color(theme::text())
                .child(v),
        )
}

pub fn format_iso_time(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return "—".into();
    }
    if let Some((date, time)) = s.split_once('T') {
        let hm: String = time.chars().take(5).collect();
        if !hm.is_empty() {
            return format!("{date} {hm}");
        }
        return date.to_string();
    }
    s.to_string()
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[i])
    } else {
        format!("{v:.0} {}", UNITS[i])
    }
}

pub fn middle_truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let left: String = chars[..head].iter().collect();
    let right: String = chars[chars.len() - tail..].iter().collect();
    format!("{left}…{right}")
}
