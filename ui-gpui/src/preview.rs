//! Multi-format preview state and virtualized GPUI renderers powered by `libossup`.

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use gpui::{
    AnyElement, App, ElementId, Image as GpuiImage, ImageFormat, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, RenderImage, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, Window, div, img, prelude::*, px, uniform_list,
};
use smallvec::smallvec;

use crate::ffi::{ImageInfo, MediaPlayer, MediaState, OssZip, PreviewKind, ZipEntry};
use crate::theme;

pub const TEXT_CHUNK_BYTES: usize = 128 * 1024;
pub const IMAGE_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const ZIP_ENTRY_MAX_BYTES: usize = 512 * 1024;
pub const MAIN_CODE_MAX_COLS: usize = 112;
pub const ZIP_CODE_MAX_COLS: usize = 74;

pub type NearEndCallback = Box<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Debug)]
pub struct DisplayLine {
    pub line_no: Option<usize>,
    pub text: SharedString,
}

#[derive(Clone)]
pub struct PreparedText {
    pub content: String,
    pub formatted_lines: Arc<Vec<DisplayLine>>,
    pub raw_lines: Option<Arc<Vec<DisplayLine>>>,
    pub csv_rows: Option<Arc<Vec<Vec<String>>>>,
    pub pretty_json: bool,
    pub max_cols: usize,
}

impl PreparedText {
    pub fn build(name: &str, kind: PreviewKind, content: String, max_cols: usize) -> Self {
        let pretty_json = is_json_name(name) && should_pretty_json(&content);
        let formatted_lines = prepare_code_lines(&content, pretty_json, max_cols);
        let csv_rows = if kind == PreviewKind::Csv {
            let delim = if name.to_ascii_lowercase().ends_with(".tsv") {
                '\t'
            } else {
                ','
            };
            Some(Arc::new(parse_csv_rows(&content, delim, 20_000)))
        } else {
            None
        };
        Self {
            content,
            formatted_lines,
            raw_lines: None,
            csv_rows,
            pretty_json,
            max_cols,
        }
    }

    pub fn lines_for_mode(&mut self, raw_mode: bool) -> Arc<Vec<DisplayLine>> {
        if raw_mode && self.pretty_json {
            if let Some(raw) = &self.raw_lines {
                return raw.clone();
            }
            let raw = prepare_code_lines(&self.content, false, self.max_cols);
            self.raw_lines = Some(raw.clone());
            return raw;
        }
        self.formatted_lines.clone()
    }

    /// Incrementally append a newly fetched Range chunk in O(chunk) for non-reformatted
    /// files (e.g. JSONL/logs/CSV), avoiding O(N^2) rebuilds while lazy-scrolling.
    pub fn append_chunk(&mut self, name: &str, kind: PreviewKind, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        if self.pretty_json {
            let mut combined = std::mem::take(&mut self.content);
            combined.push_str(chunk);
            *self = Self::build(name, kind, combined, self.max_cols);
            return;
        }

        let prev_ends_nl = self.content.ends_with('\n');
        self.content.push_str(chunk);
        self.raw_lines = None;

        let mut lines = (*self.formatted_lines).clone();
        if prev_ends_nl && lines.last().is_some_and(|l| l.text.as_ref() == " ") {
            lines.pop();
        }
        let mut next_no = lines.iter().rev().find_map(|l| l.line_no).unwrap_or(0);
        let mut segs = chunk.split('\n');

        if !prev_ends_nl && !lines.is_empty() {
            if let Some(first_frag) = segs.next() {
                let tail_no = next_no.max(1);
                let mut merged = String::new();
                while let Some(last) = lines.last() {
                    let belongs = last.line_no.is_none() || last.line_no == Some(tail_no);
                    if !belongs {
                        break;
                    }
                    let popped = lines.pop().unwrap();
                    if popped.text.as_ref() != " " {
                        merged.insert_str(0, popped.text.as_ref());
                    }
                    if popped.line_no == Some(tail_no) {
                        break;
                    }
                }
                merged.push_str(first_frag);
                push_wrapped_line(&mut lines, tail_no, &merged, self.max_cols);
                next_no = tail_no;
            }
        }
        for line in segs {
            next_no += 1;
            push_wrapped_line(&mut lines, next_no, line, self.max_cols);
        }
        self.formatted_lines = Arc::new(lines);

        if kind == PreviewKind::Csv {
            let delim = if name.to_ascii_lowercase().ends_with(".tsv") {
                '\t'
            } else {
                ','
            };
            self.csv_rows = Some(Arc::new(parse_csv_rows(&self.content, delim, 20_000)));
        }
    }
}

pub struct PreviewState {
    pub title: String,
    pub bucket: String,
    pub key: String,
    pub file_size: u64,
    pub kind: PreviewKind,
    pub raw_mode: bool,
    pub lazy_load: bool,
    pub loading_more: bool,
    pub scroll: UniformListScrollHandle,
    pub zip_list_scroll: UniformListScrollHandle,
    pub zip_member_scroll: UniformListScrollHandle,
    pub body: PreviewBody,
}

pub enum PreviewBody {
    Loading,
    Error(String),
    Text {
        prepared: PreparedText,
        next_offset: u64,
        total_size: u64,
        eof: bool,
    },
    Image {
        image: Arc<GpuiImage>,
        info: Option<ImageInfo>,
        byte_len: usize,
    },
    Zip {
        zip: Arc<OssZip>,
        entries: Arc<Vec<ZipEntry>>,
        archive_size: u64,
        selected_idx: Option<usize>,
        member: ZipMemberPreview,
    },
    Media {
        is_video: bool,
        player: Option<Arc<Mutex<MediaPlayer>>>,
        stream_url: String,
        state: MediaState,
        frame: Option<Arc<RenderImage>>,
        error: Option<String>,
    },
    Binary {
        note: String,
    },
}

pub enum ZipMemberPreview {
    Empty,
    Loading(String),
    Error(String),
    Text {
        name: String,
        kind: PreviewKind,
        prepared: PreparedText,
        truncated: bool,
        total_size: u64,
    },
    Image {
        name: String,
        image: Arc<GpuiImage>,
        info: Option<ImageInfo>,
        byte_len: usize,
    },
    Binary {
        name: String,
        total_size: u64,
    },
}

pub fn is_json_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "json" | "geojson" | "har")
}

fn should_pretty_json(text: &str) -> bool {
    let sample_len = text.len().min(4096);
    let sample = &text.as_bytes()[..sample_len];
    let first_non_ws = sample.iter().copied().find(|b| !b.is_ascii_whitespace());
    if !matches!(first_non_ws, Some(b'{') | Some(b'[')) {
        return false;
    }
    let mut nl = 0usize;
    let mut cur_line = 0usize;
    let mut max_line = 0usize;
    for &b in sample {
        if b == b'\n' {
            nl += 1;
            max_line = max_line.max(cur_line);
            cur_line = 0;
        } else {
            cur_line += 1;
        }
    }
    max_line = max_line.max(cur_line);
    nl < 6 || max_line > 160
}

/// Fast single-pass O(N) JSON pretty-printer.
/// Streams bytes without building an AST, so even Range-truncated JSON prefixes format cleanly.
fn format_minified_json(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len + len / 3);
    let mut in_str = false;
    let mut escaped = false;
    let mut indent = 0usize;
    let mut i = 0usize;

    let push_indent = |buf: &mut String, lvl: usize| {
        for _ in 0..(lvl.min(24) * 2) {
            buf.push(' ');
        }
    };

    while i < len {
        let b = bytes[i];
        if in_str {
            if b < 0x80 {
                out.push(b as char);
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
            } else {
                let ch = text[i..].chars().next().unwrap_or('\u{FFFD}');
                out.push(ch);
                escaped = false;
                i += ch.len_utf8();
            }
            continue;
        }

        match b {
            b'"' => {
                in_str = true;
                out.push('"');
                i += 1;
            }
            b'{' | b'[' => {
                let close = if b == b'{' { b'}' } else { b']' };
                let mut j = i + 1;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < len && bytes[j] == close {
                    out.push(b as char);
                    out.push(close as char);
                    i = j + 1;
                } else {
                    out.push(b as char);
                    out.push('\n');
                    indent += 1;
                    push_indent(&mut out, indent);
                    i += 1;
                }
            }
            b'}' | b']' => {
                indent = indent.saturating_sub(1);
                if !out.ends_with('\n') && !out.ends_with("  ") {
                    out.push('\n');
                    push_indent(&mut out, indent);
                } else if out.ends_with("  ") {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    push_indent(&mut out, indent);
                }
                out.push(b as char);
                i += 1;
            }
            b',' => {
                out.push(',');
                out.push('\n');
                push_indent(&mut out, indent);
                i += 1;
            }
            b':' => {
                out.push_str(": ");
                i += 1;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            _ if b < 0x80 => {
                out.push(b as char);
                i += 1;
            }
            _ => {
                let ch = text[i..].chars().next().unwrap_or('\u{FFFD}');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn push_wrapped_line(out: &mut Vec<DisplayLine>, line_no: usize, line: &str, max_cols: usize) {
    let trimmed = line.strip_suffix('\r').unwrap_or(line);
    if trimmed.is_empty() {
        out.push(DisplayLine {
            line_no: Some(line_no),
            text: SharedString::from(" "),
        });
        return;
    }
    if trimmed.len() <= max_cols {
        out.push(DisplayLine {
            line_no: Some(line_no),
            text: SharedString::from(trimmed.to_string()),
        });
        return;
    }

    let mut seg_start = 0usize;
    let mut cols = 0usize;
    let mut first = true;
    for (idx, ch) in trimmed.char_indices() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if cols + w > max_cols && idx > seg_start {
            out.push(DisplayLine {
                line_no: if first { Some(line_no) } else { None },
                text: SharedString::from(trimmed[seg_start..idx].to_string()),
            });
            first = false;
            seg_start = idx;
            cols = w;
        } else {
            cols += w;
        }
    }
    if seg_start < trimmed.len() {
        out.push(DisplayLine {
            line_no: if first { Some(line_no) } else { None },
            text: SharedString::from(trimmed[seg_start..].to_string()),
        });
    }
}

pub fn prepare_code_lines(text: &str, pretty_json: bool, max_cols: usize) -> Arc<Vec<DisplayLine>> {
    let formatted_buf;
    let src: &str = if pretty_json {
        formatted_buf = format_minified_json(text);
        &formatted_buf
    } else {
        text
    };

    let mut out = Vec::with_capacity((src.len() / 40).clamp(16, 4096));
    for (idx, line) in src.split('\n').enumerate() {
        push_wrapped_line(&mut out, idx + 1, line, max_cols);
    }
    Arc::new(out)
}

pub fn gpui_image_format(name: &str, sniffed: Option<&ImageInfo>) -> Option<ImageFormat> {
    if let Some(info) = sniffed {
        match info.format.as_str() {
            "png" => return Some(ImageFormat::Png),
            "jpeg" => return Some(ImageFormat::Jpeg),
            "webp" => return Some(ImageFormat::Webp),
            "gif" => return Some(ImageFormat::Gif),
            "bmp" => return Some(ImageFormat::Bmp),
            _ => {}
        }
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    match ext.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        "bmp" => Some(ImageFormat::Bmp),
        "ico" => Some(ImageFormat::Ico),
        "svg" => Some(ImageFormat::Svg),
        _ => None,
    }
}

pub fn parse_csv_rows(text: &str, delimiter: char, max_rows: usize) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            in_quotes = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
        } else if c == '\r' || c == '\n' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            if !(row.len() == 1 && row[0].is_empty()) {
                rows.push(std::mem::take(&mut row));
                if rows.len() >= max_rows {
                    return rows;
                }
            } else {
                row.clear();
            }
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

pub fn render_csv_table(
    id_prefix: &'static str,
    rows: Arc<Vec<Vec<String>>>,
    scroll: &UniformListScrollHandle,
    on_near_end: Option<NearEndCallback>,
) -> AnyElement {
    if rows.is_empty() {
        return div()
            .p(px(20.))
            .text_xs()
            .text_color(theme::text_faint())
            .child("空表格文件")
            .into_any_element();
    }

    let col_count = rows.iter().take(64).map(|r| r.len()).max().unwrap_or(1).min(24);
    let header = rows[0].clone();
    let body_count = rows.len().saturating_sub(1);
    let rows_for_list = rows.clone();
    let fired = Cell::new(false);

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(theme::bg_input())
        .p(px(12.))
        .flex()
        .flex_col()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .rounded(px(8.))
                .border_1()
                .border_color(theme::border())
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .h(px(28.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .bg(theme::bg_box())
                        .border_b_1()
                        .border_color(theme::border_strong())
                        .child(
                            div()
                                .w(px(44.))
                                .flex_shrink_0()
                                .px(px(8.))
                                .text_xs()
                                .text_color(theme::text_faint())
                                .child("#"),
                        )
                        .children((0..col_count).map(|c| {
                            let cell = header.get(c).cloned().unwrap_or_default();
                            div()
                                .w(px(156.))
                                .flex_shrink_0()
                                .px(px(8.))
                                .border_l_1()
                                .border_color(theme::border())
                                .truncate()
                                .text_xs()
                                .text_color(theme::accent())
                                .child(cell)
                        })),
                )
                .child(
                    uniform_list(
                        ElementId::Name(format!("{id_prefix}-csv-ulist").into()),
                        body_count,
                        move |range, window, cx| {
                            if !fired.get() && range.end + 15 >= body_count {
                                if let Some(cb) = &on_near_end {
                                    fired.set(true);
                                    cb(window, cx);
                                }
                            }
                            range
                                .map(|r_idx| {
                                    let r = &rows_for_list[r_idx + 1];
                                    div()
                                        .w_full()
                                        .h(px(26.))
                                        .flex()
                                        .items_center()
                                        .bg(if r_idx % 2 == 1 {
                                            theme::bg_inspector()
                                        } else {
                                            theme::bg_input()
                                        })
                                        .border_b_1()
                                        .border_color(theme::border())
                                        .child(
                                            div()
                                                .w(px(44.))
                                                .flex_shrink_0()
                                                .px(px(8.))
                                                .text_xs()
                                                .text_color(theme::text_faint())
                                                .child(format!("{}", r_idx + 1)),
                                        )
                                        .children((0..col_count).map(|c| {
                                            let cell = r.get(c).cloned().unwrap_or_default();
                                            div()
                                                .w(px(156.))
                                                .flex_shrink_0()
                                                .px(px(8.))
                                                .border_l_1()
                                                .border_color(theme::border())
                                                .truncate()
                                                .text_xs()
                                                .text_color(theme::text())
                                                .child(cell)
                                        }))
                                })
                                .collect()
                        },
                    )
                    .track_scroll(scroll)
                    .flex_1()
                    .w_full(),
                ),
        )
        .into_any_element()
}

pub fn render_markdown_view(id_prefix: &'static str, text: &str) -> AnyElement {
    let mut blocks: Vec<AnyElement> = Vec::new();
    let mut in_code = false;
    let mut code_buf = String::new();

    for line in text.lines().take(1200) {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                blocks.push(
                    div()
                        .w_full()
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(theme::bg_shell())
                        .border_1()
                        .border_color(theme::border())
                        .text_xs()
                        .text_color(theme::text())
                        .child(std::mem::take(&mut code_buf))
                        .into_any_element(),
                );
                in_code = false;
            } else {
                in_code = true;
            }
            continue;
        }
        if in_code {
            if !code_buf.is_empty() {
                code_buf.push('\n');
            }
            code_buf.push_str(line);
            continue;
        }

        if trimmed.is_empty() {
            blocks.push(div().h(px(6.)).into_any_element());
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            blocks.push(
                div()
                    .pt(px(6.))
                    .pb(px(4.))
                    .border_b_1()
                    .border_color(theme::border())
                    .text_lg()
                    .text_color(theme::text())
                    .child(h.to_string())
                    .into_any_element(),
            );
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            blocks.push(
                div()
                    .pt(px(8.))
                    .text_base()
                    .text_color(theme::accent())
                    .child(h.to_string())
                    .into_any_element(),
            );
        } else if let Some(h) = trimmed.strip_prefix("### ") {
            blocks.push(
                div()
                    .pt(px(6.))
                    .text_sm()
                    .text_color(theme::text())
                    .child(h.to_string())
                    .into_any_element(),
            );
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            blocks.push(
                div()
                    .pl(px(10.))
                    .py(px(3.))
                    .border_l_2()
                    .border_color(theme::accent())
                    .text_xs()
                    .text_color(theme::text_dull())
                    .child(q.to_string())
                    .into_any_element(),
            );
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push(
                div()
                    .flex()
                    .gap(px(8.))
                    .pl(px(6.))
                    .text_xs()
                    .text_color(theme::text())
                    .child(div().text_color(theme::accent()).child("•"))
                    .child(div().min_w_0().flex_1().child(item.to_string()))
                    .into_any_element(),
            );
        } else if trimmed == "---" || trimmed == "***" {
            blocks.push(
                div()
                    .my(px(6.))
                    .w_full()
                    .h(px(1.))
                    .bg(theme::border())
                    .into_any_element(),
            );
        } else {
            blocks.push(
                div()
                    .text_xs()
                    .text_color(theme::text_dull())
                    .child(line.to_string())
                    .into_any_element(),
            );
        }
    }

    if in_code && !code_buf.is_empty() {
        blocks.push(
            div()
                .w_full()
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme::bg_shell())
                .border_1()
                .border_color(theme::border())
                .text_xs()
                .text_color(theme::text())
                .child(code_buf)
                .into_any_element(),
        );
    }

    div()
        .id(ElementId::Name(format!("{id_prefix}-md-scroll").into()))
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .bg(theme::bg_input())
        .p(px(18.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .children(blocks)
        .into_any_element()
}

/// Virtualized O(visible_lines) code/JSON/text viewer powered by GPUI `uniform_list`.
pub fn render_code_view(
    id_prefix: &'static str,
    lines: Arc<Vec<DisplayLine>>,
    scroll: &UniformListScrollHandle,
    on_near_end: Option<NearEndCallback>,
) -> AnyElement {
    if lines.is_empty() {
        return div()
            .p(px(20.))
            .text_xs()
            .text_color(theme::text_faint())
            .child("空文件")
            .into_any_element();
    }

    let count = lines.len();
    let fired = Cell::new(false);
    uniform_list(
        ElementId::Name(format!("{id_prefix}-code-ulist").into()),
        count,
        move |range, window, cx| {
            if !fired.get() && range.end + 20 >= count {
                if let Some(cb) = &on_near_end {
                    fired.set(true);
                    cb(window, cx);
                }
            }
            range
                .map(|idx| {
                    let row = &lines[idx];
                    let gutter = match row.line_no {
                        Some(n) => SharedString::from(n.to_string()),
                        None => SharedString::from("↪"),
                    };
                    div()
                        .w_full()
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .text_xs()
                        .child(
                            div()
                                .w(px(46.))
                                .flex_shrink_0()
                                .text_right()
                                .text_color(theme::text_faint())
                                .child(gutter),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_color(theme::text())
                                .child(row.text.clone()),
                        )
                })
                .collect()
        },
    )
    .track_scroll(scroll)
    .flex_1()
    .size_full()
    .bg(theme::bg_input())
    .p(px(12.))
    .into_any_element()
}

pub fn render_image_stage(image: Arc<GpuiImage>) -> AnyElement {
    div()
        .flex_1()
        .w_full()
        .min_h_0()
        .bg(theme::bg_shell())
        .p(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(
            img(image)
                .max_w_full()
                .max_h_full()
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

pub fn render_kind_badge(kind: PreviewKind) -> &'static str {
    match kind {
        PreviewKind::Csv => "CSV",
        PreviewKind::Markdown => "Markdown",
        PreviewKind::Code => "Code",
        PreviewKind::Text => "Text",
        PreviewKind::Image => "Image",
        PreviewKind::Zip => "ZIP",
        PreviewKind::Video => "Video",
        PreviewKind::Audio => "Audio",
        PreviewKind::Binary => "Binary",
    }
}

pub fn render_entry_icon(name: &str, is_dir: bool) -> SharedString {
    SharedString::from(crate::assets::resolve_icon(name, is_dir).base)
}

pub fn bgra_to_render_image(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let rgba_buf = image::RgbaImage::from_raw(width, height, bgra)?;
    let frame = image::Frame::new(rgba_buf);
    Some(Arc::new(RenderImage::new(smallvec![frame])))
}

pub fn format_timecode(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "00:00".into();
    }
    let total = secs as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minified_large_json_formats_and_wraps() {
        let mut raw = String::from("{\"records\":[");
        for i in 0..1000 {
            if i > 0 {
                raw.push(',');
            }
            raw.push_str(&format!(
                "{{\"id\":{i},\"text\":\"样本_{i}_\\\"测试\\\"\",\"empty\":{{}},\"tags\":[]}}"
            ));
        }
        raw.push_str("]}");

        let prepared = PreparedText::build(
            "samples.json",
            PreviewKind::Code,
            raw,
            MAIN_CODE_MAX_COLS,
        );
        assert!(prepared.pretty_json);
        assert!(prepared.formatted_lines.len() > 4000);
        assert!(prepared
            .formatted_lines
            .iter()
            .any(|l| l.text.contains("\"empty\": {}")));
    }

    #[test]
    fn truncated_json_and_long_cjk_line_never_panic() {
        let long_val = "中文数据".repeat(200);
        let truncated = format!("{{\"payload\":\"{long_val}");
        let prepared = PreparedText::build(
            "cut.json",
            PreviewKind::Code,
            truncated,
            MAIN_CODE_MAX_COLS,
        );
        assert!(prepared.formatted_lines.len() > 5);
        assert!(prepared.formatted_lines.iter().any(|l| l.line_no.is_none()));
    }

    #[test]
    fn incremental_append_chunk_joins_split_lines_cleanly() {
        let mut p = PreparedText::build(
            "a.jsonl",
            PreviewKind::Code,
            "{\"id\":1}\n{\"id\":2,\"val\":\"hel".into(),
            MAIN_CODE_MAX_COLS,
        );
        p.append_chunk("a.jsonl", PreviewKind::Code, "lo\"}\n{\"id\":3}\n");
        let non_empty: Vec<_> = p
            .formatted_lines
            .iter()
            .filter(|l| l.text.as_ref() != " ")
            .collect();
        assert_eq!(non_empty.len(), 3);
        assert_eq!(non_empty[1].line_no, Some(2));
        assert_eq!(non_empty[1].text.as_ref(), "{\"id\":2,\"val\":\"hello\"}");
        assert_eq!(non_empty[2].line_no, Some(3));

        p.append_chunk("a.jsonl", PreviewKind::Code, "{\"id\":4}\n");
        let fourth = p
            .formatted_lines
            .iter()
            .find(|l| l.text.contains("\"id\":4"))
            .unwrap();
        assert_eq!(fourth.line_no, Some(4));
    }
}
