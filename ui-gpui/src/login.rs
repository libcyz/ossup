//! Pure-black dotted world map login page (Cal.com-inspired Noir aesthetic).

use std::time::Duration;

use gpui::{
    ClipboardItem, Context, ElementId, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, img,
    prelude::*, px, rgb,
};

use crate::assets::ui_icons;
use crate::ffi::{self, Account, DirectTunnel, OssClient};
use crate::ui::{ui_icon, window_titlebar_controls};
use crate::{OssupApp, theme};

pub(crate) fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoginField {
    AccessKeyId,
    AccessKeySecret,
    Endpoint,
    Name,
}

pub(crate) struct LoginForm {
    pub(crate) active_field: Option<LoginField>,
    pub(crate) name: String,
    pub(crate) access_key_id: String,
    pub(crate) access_key_secret: String,
    pub(crate) endpoint: String,
    pub(crate) show_secret: bool,
    pub(crate) remember: bool,
    pub(crate) submitting: bool,
    pub(crate) selected_all: bool,
    pub(crate) cursor: usize,
    pub(crate) cursor_visible: bool,
    pub(crate) blink_gen: u64,
    pub(crate) blink_running: bool,
    pub(crate) error: Option<String>,
}

impl Default for LoginForm {
    fn default() -> Self {
        Self {
            active_field: Some(LoginField::AccessKeyId),
            name: String::new(),
            access_key_id: String::new(),
            access_key_secret: String::new(),
            endpoint: "oss-cn-hangzhou.aliyuncs.com".into(),
            show_secret: false,
            remember: true,
            submitting: false,
            selected_all: false,
            cursor: 0,
            cursor_visible: true,
            blink_gen: 0,
            blink_running: false,
            error: None,
        }
    }
}

impl LoginForm {
    fn field_str(&self, f: LoginField) -> &str {
        match f {
            LoginField::AccessKeyId => &self.access_key_id,
            LoginField::AccessKeySecret => &self.access_key_secret,
            LoginField::Endpoint => &self.endpoint,
            LoginField::Name => &self.name,
        }
    }

    fn field_mut(&mut self, f: LoginField) -> &mut String {
        match f {
            LoginField::AccessKeyId => &mut self.access_key_id,
            LoginField::AccessKeySecret => &mut self.access_key_secret,
            LoginField::Endpoint => &mut self.endpoint,
            LoginField::Name => &mut self.name,
        }
    }

    fn touch_caret(&mut self) {
        self.cursor_visible = true;
        self.blink_gen = self.blink_gen.wrapping_add(1);
    }

    pub(crate) fn focus_field(&mut self, field: LoginField) {
        self.active_field = Some(field);
        self.selected_all = false;
        self.cursor = self.field_str(field).chars().count();
        self.touch_caret();
    }

    fn active_len(&self) -> usize {
        self.active_field
            .map_or(0, |f| self.field_str(f).chars().count())
    }

    pub(crate) fn move_left(&mut self) {
        let len = self.active_len();
        if self.selected_all {
            self.selected_all = false;
            self.cursor = 0;
        } else {
            self.cursor = self.cursor.min(len).saturating_sub(1);
        }
        self.touch_caret();
    }

    pub(crate) fn move_right(&mut self) {
        let len = self.active_len();
        if self.selected_all {
            self.selected_all = false;
            self.cursor = len;
        } else {
            self.cursor = (self.cursor.min(len) + 1).min(len);
        }
        self.touch_caret();
    }

    pub(crate) fn move_home(&mut self) {
        self.selected_all = false;
        self.cursor = 0;
        self.touch_caret();
    }

    pub(crate) fn move_end(&mut self) {
        self.selected_all = false;
        self.cursor = self.active_len();
        self.touch_caret();
    }

    pub(crate) fn insert_text(&mut self, text: &str) {
        let Some(field) = self.active_field else {
            return;
        };
        let sel_all = self.selected_all;
        self.selected_all = false;
        let cur = if sel_all {
            0
        } else {
            self.cursor.min(self.field_str(field).chars().count())
        };
        let buf = self.field_mut(field);
        if sel_all {
            buf.clear();
        }
        let b = char_to_byte(buf, cur);
        buf.insert_str(b, text);
        self.cursor = cur + text.chars().count();
        self.error = None;
        self.touch_caret();
    }

    pub(crate) fn backspace(&mut self) {
        let Some(field) = self.active_field else {
            return;
        };
        if self.selected_all {
            self.selected_all = false;
            self.field_mut(field).clear();
            self.cursor = 0;
        } else {
            let cur = self.cursor.min(self.field_str(field).chars().count());
            if cur > 0 {
                let buf = self.field_mut(field);
                let s = char_to_byte(buf, cur - 1);
                let e = char_to_byte(buf, cur);
                buf.drain(s..e);
                self.cursor = cur - 1;
            }
        }
        self.error = None;
        self.touch_caret();
    }

    pub(crate) fn delete_forward(&mut self) {
        let Some(field) = self.active_field else {
            return;
        };
        if self.selected_all {
            self.selected_all = false;
            self.field_mut(field).clear();
            self.cursor = 0;
        } else {
            let len = self.field_str(field).chars().count();
            let cur = self.cursor.min(len);
            if cur < len {
                let buf = self.field_mut(field);
                let s = char_to_byte(buf, cur);
                let e = char_to_byte(buf, cur + 1);
                buf.drain(s..e);
            }
            self.cursor = cur;
        }
        self.error = None;
        self.touch_caret();
    }

    fn slice_visible(display: &str, cursor: usize, max_vis: usize) -> (&str, &str) {
        let total = display.chars().count();
        let cur = cursor.min(total);
        let start_char = cur.saturating_sub(max_vis);
        let start_b = char_to_byte(display, start_char);
        let cur_b = char_to_byte(display, cur);
        (&display[start_b..cur_b], &display[cur_b..])
    }

    fn max_visible_chars(f: LoginField) -> usize {
        match f {
            LoginField::AccessKeyId => 38,
            LoginField::AccessKeySecret => 34,
            LoginField::Endpoint => 28,
            LoginField::Name => 12,
        }
    }

    fn next_field(f: LoginField, rev: bool) -> LoginField {
        const ORDER: [LoginField; 4] = [
            LoginField::AccessKeyId,
            LoginField::AccessKeySecret,
            LoginField::Endpoint,
            LoginField::Name,
        ];
        let idx = ORDER.iter().position(|x| *x == f).unwrap_or(0);
        if rev {
            ORDER[(idx + ORDER.len() - 1) % ORDER.len()]
        } else {
            ORDER[(idx + 1) % ORDER.len()]
        }
    }
}

impl OssupApp {
    pub(crate) fn start_login_blink(&mut self, cx: &mut Context<Self>) {
        if self.login.blink_running || !self.login_open {
            return;
        }
        self.login.blink_running = true;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let mut last_gen = u64::MAX;
            loop {
                bg.timer(Duration::from_millis(530)).await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if !app.login_open {
                            app.login.blink_running = false;
                            return false;
                        }
                        if app.login.blink_gen != last_gen {
                            last_gen = app.login.blink_gen;
                            app.login.cursor_visible = true;
                        } else {
                            app.login.cursor_visible = !app.login.cursor_visible;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn open_login_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popovers();
        self.login.error = None;
        self.login.submitting = false;
        if self.login.endpoint.trim().is_empty() {
            self.login.endpoint = "oss-cn-hangzhou.aliyuncs.com".into();
        }
        self.login.focus_field(LoginField::AccessKeyId);
        self.login_open = true;
        self.start_login_blink(cx);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub(crate) fn handle_login_key_down(
        &mut self,
        ev: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let ks = &ev.keystroke;
        let cmd = ks.modifiers.control || ks.modifiers.platform;

        if ks.key == "escape" && self.client.is_some() && !self.login.submitting {
            self.login_open = false;
            cx.notify();
            return;
        }
        if self.login.submitting {
            return;
        }
        if ks.key == "enter" {
            self.submit_login_form(cx);
            return;
        }
        if ks.key == "tab" {
            let cur = self.login.active_field.unwrap_or(LoginField::AccessKeyId);
            self.login
                .focus_field(LoginForm::next_field(cur, ks.modifiers.shift));
            cx.notify();
            return;
        }

        let Some(field) = self.login.active_field else {
            return;
        };

        if cmd && ks.key.eq_ignore_ascii_case("a") {
            self.login.selected_all = true;
            self.login.touch_caret();
            cx.notify();
        } else if cmd && ks.key.eq_ignore_ascii_case("c") && field != LoginField::AccessKeySecret {
            let txt = self.login.field_str(field).to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(txt));
        } else if cmd && ks.key.eq_ignore_ascii_case("v") {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                let clean = text.trim().replace(['\r', '\n'], "");
                self.login.insert_text(&clean);
                cx.notify();
            }
        } else if ks.key == "left" {
            self.login.move_left();
            cx.notify();
        } else if ks.key == "right" {
            self.login.move_right();
            cx.notify();
        } else if ks.key == "home" {
            self.login.move_home();
            cx.notify();
        } else if ks.key == "end" {
            self.login.move_end();
            cx.notify();
        } else if ks.key == "backspace" {
            self.login.backspace();
            cx.notify();
        } else if ks.key == "delete" {
            self.login.delete_forward();
            cx.notify();
        } else if !cmd && !ks.modifiers.alt {
            if let Some(ch) = &ks.key_char {
                if !ch.chars().any(|c| c.is_control()) {
                    self.login.insert_text(ch);
                    cx.notify();
                }
            }
        }
    }

    fn submit_login_form(&mut self, cx: &mut Context<Self>) {
        if self.login.submitting {
            return;
        }
        let ak = self.login.access_key_id.trim().to_string();
        let sk = self.login.access_key_secret.trim().to_string();
        let ep_raw = self.login.endpoint.trim();
        let endpoint = if ep_raw.is_empty() {
            "oss-cn-hangzhou.aliyuncs.com".to_string()
        } else {
            ep_raw.to_string()
        };
        let name = self.login.name.trim().to_string();
        let remember = self.login.remember;

        if ak.is_empty() || sk.is_empty() {
            self.login.error = Some("请填写 AccessKey ID 和 AccessKey Secret".into());
            cx.notify();
            return;
        }

        if self.direct && self.direct_tunnel.is_none() {
            self.direct_tunnel = DirectTunnel::start().ok();
        }
        let proxy_url = if self.direct {
            self.direct_tunnel.as_ref().map(|t| t.proxy_url())
        } else {
            None
        };

        self.login.submitting = true;
        self.login.error = None;
        cx.notify();

        let bg = cx.background_executor().clone();
        let ak_bg = ak.clone();
        let sk_bg = sk.clone();
        let ep_bg = endpoint.clone();
        let proxy_bg = proxy_url.clone();

        cx.spawn(async move |this, cx| {
            let verified = bg
                .spawn(async move {
                    let client = OssClient::new(&ak_bg, &sk_bg, &ep_bg)?;
                    if let Some(ref p) = proxy_bg {
                        let _ = client.set_proxy(p);
                    }
                    client.list_buckets()
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.login.submitting = false;
                match verified {
                    Ok(all_buckets) => {
                        let display_name = if name.is_empty() { ak.clone() } else { name.clone() };
                        if remember {
                            if let Ok(updated) = ffi::save_login_account(
                                &display_name,
                                &ak,
                                &sk,
                                &endpoint,
                                app.direct,
                            ) {
                                app.accounts = updated;
                            }
                        } else if !app.accounts.iter().any(|a| a.access_key_id == ak) {
                            app.accounts.push(Account {
                                name: display_name,
                                access_key_id: ak.clone(),
                                access_key_secret: sk.clone(),
                                endpoint: endpoint.clone(),
                            });
                        }

                        app.reset_workspace_state();
                        app.access_key_id = ak.clone();
                        app.access_key_secret = sk.clone();
                        app.endpoint = endpoint.clone();
                        app.active_account = Some(ak.clone());
                        let _ = app.init_session_services(&ak, &sk, &endpoint);
                        app.login_open = false;
                        app.login.access_key_secret.clear();
                        app.login.error = None;
                        app.start_bucket_probe(all_buckets, cx);
                    }
                    Err(err) => {
                        app.login.error = Some(format!("登录失败：{err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_login_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let saved: Vec<Account> = self
            .accounts
            .iter()
            .filter(|a| !a.access_key_id.is_empty() && !a.access_key_secret.is_empty())
            .take(3)
            .cloned()
            .collect();
        let has_saved = !saved.is_empty();
        let submitting = self.login.submitting;
        let active_field = self.login.active_field;
        let sel_all = self.login.selected_all;
        let cursor = self.login.cursor;
        let caret_on = self.login.cursor_visible;

        let render_field = |id: &'static str,
                            label: &'static str,
                            field: LoginField,
                            value: String,
                            placeholder: &'static str,
                            masked: bool,
                            show_eye: bool,
                            cx: &mut Context<Self>| {
            let focused = active_field == Some(field);
            let shown = if masked && !value.is_empty() {
                "•".repeat(value.chars().count())
            } else {
                value
            };
            let empty = shown.is_empty();
            let caret_bg = if caret_on {
                gpui::rgba(0xf4f4f6ff)
            } else {
                gpui::rgba(0x00000000)
            };

            let inner_el = if empty {
                div()
                    .flex()
                    .items_center()
                    .when(focused, |d| {
                        d.child(
                            div()
                                .w(px(1.5))
                                .h(px(14.))
                                .mr(px(1.))
                                .flex_shrink_0()
                                .bg(caret_bg),
                        )
                    })
                    .when(!placeholder.is_empty(), |d| {
                        d.child(
                            div()
                                .whitespace_nowrap()
                                .text_xs()
                                .text_color(rgb(0x52525b))
                                .child(placeholder),
                        )
                    })
                    .into_any_element()
            } else if focused && sel_all {
                div()
                    .bg(gpui::rgba(0x249cff44))
                    .rounded(px(3.))
                    .px(px(2.))
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(rgb(0xf4f4f6))
                    .child(shown)
                    .into_any_element()
            } else if focused {
                let (before, after) =
                    LoginForm::slice_visible(&shown, cursor, LoginForm::max_visible_chars(field));
                let before = before.to_string();
                let after = after.to_string();
                div()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(rgb(0xf4f4f6))
                    .when(!before.is_empty(), |d| d.child(before))
                    .child(div().w(px(1.5)).h(px(14.)).flex_shrink_0().bg(caret_bg))
                    .when(!after.is_empty(), |d| d.child(after))
                    .into_any_element()
            } else {
                div()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(rgb(0xf4f4f6))
                    .child(shown)
                    .into_any_element()
            };

            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(div().text_xs().text_color(rgb(0xd4d4d8)).child(label))
                .child(
                    div()
                        .id(id)
                        .h(px(36.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .bg(rgb(0x16161a))
                        .border_1()
                        .border_color(if focused { rgb(0xe4e4e7) } else { rgb(0x2a2a32) })
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.login.active_field != Some(field) {
                                this.login.focus_field(field);
                            } else {
                                this.login.selected_all = false;
                                this.login.touch_caret();
                            }
                            window.focus(&this.focus_handle, cx);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .child(inner_el),
                        )
                        .when(show_eye, |el| {
                            let is_shown = !masked;
                            el.child(
                                div()
                                    .id("login-eye-toggle")
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .hover(|s| s.bg(theme::bg_hover()))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.login.show_secret = !this.login.show_secret;
                                        this.login.touch_caret();
                                        cx.notify();
                                    }))
                                    .child(ui_icon(
                                        if is_shown { ui_icons::EYE_OFF } else { ui_icons::EYE },
                                        13.,
                                        theme::text_faint(),
                                    )),
                            )
                        }),
                )
        };

        div()
            .relative()
            .size_full()
            .bg(rgb(0x08080a))
            .overflow_hidden()
            // Full-bleed dotted world map background (single GPU-cached SVG texture)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(
                        img(SharedString::from(ui_icons::WORLD_DOTS))
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    ),
            )
            // Centered Cal.com-style matte Noir login card
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(24.))
                    .child(
                        div()
                            .w(px(396.))
                            .max_w_full()
                            .rounded(px(16.))
                            .bg(rgb(0x111114))
                            .border_1()
                            .border_color(rgb(0x25252c))
                            .flex()
                            .flex_col()
                            // Main card body
                            .child(
                                div()
                                    .p(px(26.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(14.))
                                    // Quick saved-account buttons
                                    .when(has_saved, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.))
                                                .children(saved.into_iter().enumerate().map(
                                                    |(i, acct)| {
                                                        let primary = i == 0;
                                                        let title = if acct.name.is_empty() {
                                                            acct.access_key_id.clone()
                                                        } else {
                                                            acct.name.clone()
                                                        };
                                                        let label = format!("使用 {title} 快速登录");
                                                        div()
                                                            .id(ElementId::Name(
                                                                format!("login-quick-{i}").into(),
                                                            ))
                                                            .h(px(38.))
                                                            .px(px(12.))
                                                            .rounded(px(9.))
                                                            .bg(if primary {
                                                                rgb(0xf4f4f6)
                                                            } else {
                                                                rgb(0x1c1c21)
                                                            })
                                                            .border_1()
                                                            .border_color(if primary {
                                                                rgb(0xf4f4f6)
                                                            } else {
                                                                rgb(0x2c2c34)
                                                            })
                                                            .hover(|s| {
                                                                if primary {
                                                                    s.bg(rgb(0xe4e4e7))
                                                                } else {
                                                                    s.bg(rgb(0x25252c))
                                                                }
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_xs()
                                                            .text_color(if primary {
                                                                rgb(0x0b0b0d)
                                                            } else {
                                                                rgb(0xf4f4f6)
                                                            })
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    if !this.login.submitting {
                                                                        this.switch_account(
                                                                            acct.clone(),
                                                                            cx,
                                                                        );
                                                                    }
                                                                },
                                                            ))
                                                            .child(label)
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .py(px(2.))
                                                .flex()
                                                .items_center()
                                                .gap(px(10.))
                                                .child(div().flex_1().h(px(1.)).bg(rgb(0x222228)))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(rgb(0x71717a))
                                                        .child("或"),
                                                )
                                                .child(div().flex_1().h(px(1.)).bg(rgb(0x222228))),
                                        )
                                    })
                                    // Credential inputs
                                    .child(render_field(
                                        "login-ak",
                                        "AccessKey ID",
                                        LoginField::AccessKeyId,
                                        self.login.access_key_id.clone(),
                                        "",
                                        false,
                                        false,
                                        cx,
                                    ))
                                    .child(render_field(
                                        "login-sk",
                                        "AccessKey Secret",
                                        LoginField::AccessKeySecret,
                                        self.login.access_key_secret.clone(),
                                        "",
                                        !self.login.show_secret,
                                        true,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.))
                                            .child(div().min_w_0().flex_1().child(render_field(
                                                "login-ep",
                                                "Endpoint",
                                                LoginField::Endpoint,
                                                self.login.endpoint.clone(),
                                                "oss-cn-hangzhou.aliyuncs.com",
                                                false,
                                                false,
                                                cx,
                                            )))
                                            .child(div().w(px(116.)).flex_shrink_0().child(
                                                render_field(
                                                    "login-name",
                                                    "账号备注",
                                                    LoginField::Name,
                                                    self.login.name.clone(),
                                                    "",
                                                    false,
                                                    false,
                                                    cx,
                                                ),
                                            )),
                                    )
                                    .when_some(self.login.error.clone(), |el, err| {
                                        el.child(
                                            div()
                                                .px(px(10.))
                                                .py(px(7.))
                                                .rounded(px(8.))
                                                .bg(gpui::rgba(0xff5f571c))
                                                .border_1()
                                                .border_color(gpui::rgba(0xff5f5744))
                                                .text_xs()
                                                .text_color(theme::dot_close())
                                                .child(err),
                                        )
                                    })
                                    // Crisp white Continue CTA button
                                    .child(
                                        div()
                                            .id("login-submit")
                                            .mt(px(4.))
                                            .h(px(38.))
                                            .rounded(px(9.))
                                            .bg(if submitting {
                                                rgb(0xa1a1aa)
                                            } else {
                                                rgb(0xf4f4f6)
                                            })
                                            .hover(|s| {
                                                if submitting { s } else { s.bg(rgb(0xe4e4e7)) }
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_sm()
                                            .text_color(rgb(0x0b0b0d))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.submit_login_form(cx);
                                            }))
                                            .child(if submitting {
                                                "正在登录…"
                                            } else {
                                                "继续登录"
                                            }),
                                    ),
                            )
                            // Darker bottom strip matching Cal.com card footer
                            .child(
                                div()
                                    .w_full()
                                    .rounded_b(px(15.))
                                    .bg(rgb(0x0c0c0f))
                                    .flex()
                                    .flex_col()
                                    .child(div().w_full().h(px(1.)).bg(rgb(0x222228)))
                                    .child(
                                        div()
                                            .h(px(46.))
                                            .px(px(20.))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .id("login-remember")
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(7.))
                                                    .text_xs()
                                                    .text_color(rgb(0xa1a1aa))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.login.remember = !this.login.remember;
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        div()
                                                            .size(px(14.))
                                                            .rounded(px(4.))
                                                            .bg(if self.login.remember {
                                                                rgb(0xf4f4f6)
                                                            } else {
                                                                rgb(0x18181b)
                                                            })
                                                            .border_1()
                                                            .border_color(rgb(0x3f3f46))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .text_xs()
                                                            .text_color(rgb(0x0b0b0d))
                                                            .child(if self.login.remember {
                                                                "✓"
                                                            } else {
                                                                ""
                                                            }),
                                                    )
                                                    .child("记住凭证"),
                                            ),
                                    ),
                            ),
                    ),
            )
            // Subtle bottom region footer strip (mirrors Cal.com's understated bottom accents)
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(34.))
                    .px(px(44.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(gpui::rgba(0xd9773655))
                    .children([
                        "us-west-1",
                        "us-east-1",
                        "eu-central-1",
                        "cn-zhangjiakou",
                        "cn-hangzhou",
                        "ap-southeast-1",
                    ]),
            )
            // Topmost traffic lights + separate drag spacer (always above login container)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(40.))
                    .px(px(12.))
                    .child(window_titlebar_controls("login-win")),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_moves_and_edits_ak_sk_mid_string() {
        let mut form = LoginForm::default();
        form.focus_field(LoginField::AccessKeyId);
        form.insert_text("LTAI1234");
        assert_eq!(form.cursor, 8);

        form.move_left();
        form.move_left();
        form.insert_text("XY");
        assert_eq!(form.access_key_id, "LTAI12XY34");
        assert_eq!(form.cursor, 8);

        form.backspace();
        assert_eq!(form.access_key_id, "LTAI12X34");
        form.delete_forward();
        assert_eq!(form.access_key_id, "LTAI12X4");

        form.move_home();
        form.insert_text("A");
        form.move_end();
        form.insert_text("Z");
        assert_eq!(form.access_key_id, "ALTAI12X4Z");

        form.focus_field(LoginField::AccessKeySecret);
        form.insert_text("sec999");
        form.move_left();
        form.move_left();
        form.backspace();
        form.insert_text("0");
        assert_eq!(form.access_key_secret, "sec099");
    }

    #[test]
    fn utf8_multibyte_editing_and_visible_slice() {
        let mut form = LoginForm::default();
        form.focus_field(LoginField::Name);
        form.insert_text("生产账号");
        form.move_left();
        form.move_left();
        form.insert_text("主");
        assert_eq!(form.name, "生产主账号");
        form.delete_forward();
        assert_eq!(form.name, "生产主号");

        let masked = "•".repeat(40);
        let (before, after) = LoginForm::slice_visible(&masked, 40, 34);
        assert_eq!(before.chars().count(), 34);
        assert!(after.is_empty());

        let (before2, after2) = LoginForm::slice_visible(&masked, 10, 34);
        assert_eq!(before2.chars().count(), 10);
        assert_eq!(after2.chars().count(), 30);
    }

    #[test]
    fn select_all_and_arrow_collapse() {
        let mut form = LoginForm::default();
        form.focus_field(LoginField::AccessKeyId);
        form.insert_text("OLDKEY");
        form.selected_all = true;
        form.move_left();
        assert!(!form.selected_all);
        assert_eq!(form.cursor, 0);

        form.selected_all = true;
        form.move_right();
        assert!(!form.selected_all);
        assert_eq!(form.cursor, 6);

        form.selected_all = true;
        form.insert_text("NEW");
        assert_eq!(form.access_key_id, "NEW");
        assert_eq!(form.cursor, 3);
    }
}
