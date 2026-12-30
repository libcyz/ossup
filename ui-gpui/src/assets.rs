use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

/// Loads Spacedrive (Apache-2.0) `.webp` file-type icons and Bearded `.svg`
/// extension badges from `public/spacedrive/` across Linux, macOS, and Windows.
pub struct SpacedriveAssets {
    base: PathBuf,
}

impl SpacedriveAssets {
    pub fn discover() -> Self {
        let candidates = [
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("spacedrive"))),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("../Resources/spacedrive"))),
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../public/spacedrive")),
            Some(PathBuf::from("public/spacedrive")),
        ];
        for cand in candidates.into_iter().flatten() {
            if cand.is_dir() {
                return Self { base: cand };
            }
        }
        Self {
            base: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../public/spacedrive"),
        }
    }
}

impl AssetSource for SpacedriveAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(svg) = load_ui_icon(path) {
            return Ok(Some(Cow::Owned(svg)));
        }
        let full = self.base.join(path);
        match fs::read(&full) {
            Ok(data) => Ok(Some(Cow::Owned(data))),
            Err(_) => Ok(None),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let dir = self.base.join(path);
        let Ok(entries) = fs::read_dir(dir) else {
            return Ok(Vec::new());
        };
        Ok(entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .map(SharedString::from)
            .collect())
    }
}

pub const ICON_BUCKET: &str = "kinds/Drive-AmazonS3.webp";
pub const ICON_FOLDER: &str = "kinds/Folder.webp";

/// Spacedrive / Lucide stroke SVG UI icons,
/// generated on demand from memory for zero extra asset files and crisp HiDPI tinting.
pub mod ui_icons {
    pub const BACK: &str = "ui/back.svg";
    pub const FORWARD: &str = "ui/forward.svg";
    pub const REFRESH: &str = "ui/refresh.svg";
    pub const CHEVRON: &str = "ui/chevron.svg";
    pub const CHEVRON_RIGHT: &str = "ui/chevron_right.svg";
    pub const CLOSE: &str = "ui/close.svg";
    pub const SIDEBAR: &str = "ui/sidebar.svg";
    pub const SEARCH: &str = "ui/search.svg";
    pub const COPY: &str = "ui/copy.svg";
    pub const DOWNLOAD: &str = "ui/download.svg";
    pub const SHARE: &str = "ui/share.svg";
    pub const SORT: &str = "ui/sort.svg";
    pub const SLIDERS: &str = "ui/sliders.svg";
    pub const GRID: &str = "ui/grid.svg";
    pub const VIEW: &str = "ui/view.svg";
    pub const INFO: &str = "ui/info.svg";
    pub const STAR: &str = "ui/star.svg";
    pub const SYNC: &str = "ui/sync.svg";
    pub const CALENDAR: &str = "ui/calendar.svg";
    pub const HARD_DRIVE: &str = "ui/hard_drive.svg";
    pub const PIN: &str = "ui/pin.svg";
    pub const EXTERNAL: &str = "ui/external.svg";
    pub const PLUS: &str = "ui/plus.svg";
    pub const FOLDER_PLUS: &str = "ui/folder_plus.svg";
    pub const TRASH: &str = "ui/trash.svg";
    pub const EYE: &str = "ui/eye.svg";
    pub const EYE_OFF: &str = "ui/eye_off.svg";
    pub const WORLD_DOTS: &str = "ui/world_dots.svg";
}

fn load_ui_icon(path: &str) -> Option<Vec<u8>> {
    if path == ui_icons::WORLD_DOTS {
        return Some(build_world_dots_svg());
    }
    let d = match path {
        ui_icons::BACK => "M19 12H5M12 19l-7-7 7-7",
        ui_icons::FORWARD => "M5 12h14M12 5l7 7-7 7",
        ui_icons::REFRESH => "M21 12a9 9 0 1 1-2.6-6.4M21 3v6h-6",
        ui_icons::CHEVRON => "m6 9 6 6 6-6",
        ui_icons::CHEVRON_RIGHT => "m9 6 6 6-6 6",
        ui_icons::CLOSE => "m18 6-12 12M6 6l12 12",
        ui_icons::SIDEBAR => {
            "M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM9 5v14"
        }
        ui_icons::SEARCH => "m21 21-4.3-4.3M11 19a8 8 0 1 1 0-16 8 8 0 0 1 0 16z",
        ui_icons::COPY => "M9 9h10v10H9zM5 15V5h10",
        ui_icons::DOWNLOAD => "M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2M12 3v12M7 10l5 5 5-5",
        ui_icons::SHARE => {
            "M4 12v7a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-7M12 15V3M8 7l4-4 4 4"
        }
        ui_icons::SORT => "M4 7h11M4 12h8M4 17h5M17 5v14M14 16l3 3 3-3",
        ui_icons::SLIDERS => {
            "M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M2 14h4M10 8h4M18 16h4"
        }
        ui_icons::GRID => {
            "M4 4h6.5v6.5H4zM13.5 4H20v6.5h-6.5zM4 13.5h6.5V20H4zM13.5 13.5H20V20h-6.5z"
        }
        ui_icons::VIEW => "M4 6h16M4 12h16M4 18h16",
        ui_icons::INFO => "M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM12 16v-4M12 8h0.01",
        ui_icons::STAR => {
            "M12 3.5l2.7 5.5 6 0.9-4.3 4.2 1 6-5.4-2.8L6.6 20l1-6-4.3-4.2 6-0.9L12 3.5z"
        }
        ui_icons::SYNC => {
            "M21 12a9 9 0 0 0-15.5-6.3L3 8M3 3v5h5M3 12a9 9 0 0 0 15.5 6.3L21 16M16 16h5v5"
        }
        ui_icons::CALENDAR => {
            "M4 6h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1zM16 3v4M8 3v4M3 11h18"
        }
        ui_icons::HARD_DRIVE => {
            "M3 13h18M5.4 5h13.2L21 13v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-5L5.4 5zM7 16.5h0.01M10 16.5h0.01"
        }
        ui_icons::PIN => {
            "M12 21s-6-5.2-6-10a6 6 0 1 1 12 0c0 4.8-6 10-6 10zM12 11a2 2 0 1 0 0-4 2 2 0 0 0 0 4z"
        }
        ui_icons::EXTERNAL => {
            "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6M15 3h6v6M10 14 21 3"
        }
        ui_icons::PLUS => "M12 5v14M5 12h14",
        ui_icons::FOLDER_PLUS => {
            "M12 10v6M9 13h6M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2z"
        }
        ui_icons::TRASH => {
            "M3 6h18M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2M10 11v6M14 11v6"
        }
        ui_icons::EYE => {
            "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z"
        }
        ui_icons::EYE_OFF => {
            "M17.94 17.94A10.9 10.9 0 0 1 12 19c-6.5 0-10-7-10-7a18.5 18.5 0 0 1 5.06-5.94M9.9 4.24A10.7 10.7 0 0 1 12 4c6.5 0 10 7 10 7a18.5 18.5 0 0 1-2.16 3.19M1 1l22 22"
        }
        _ => return None,
    };
    Some(
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="{d}"/></svg>"#
        )
        .into_bytes(),
    )
}

fn point_in_poly(x: f32, y: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (x1, y1) = poly[i];
        let (x2, y2) = poly[(i + 1) % n];
        if ((y1 > y) != (y2 > y)) && (x < (x2 - x1) * (y - y1) / (y2 - y1) + x1) {
            inside = !inside;
        }
    }
    inside
}

/// High-density 186x84 dot-matrix world map rasterized once into a GPU-cached SVG.
fn build_world_dots_svg() -> Vec<u8> {
    const POLYS: &[&[(f32, f32)]] = &[
        // North & Central America
        &[
            (-168., 66.), (-160., 71.), (-140., 70.), (-125., 70.), (-110., 72.), (-95., 70.),
            (-82., 66.), (-80., 60.), (-92., 58.), (-82., 52.), (-78., 56.), (-65., 60.),
            (-54., 52.), (-60., 46.), (-67., 45.), (-70., 41.), (-76., 35.), (-81., 31.),
            (-80., 25.), (-83., 29.), (-89., 30.), (-97., 26.), (-96., 19.), (-90., 21.),
            (-87., 21.), (-88., 16.), (-83., 15.), (-84., 10.), (-78., 8.), (-80., 7.),
            (-85., 10.), (-92., 15.), (-104., 19.), (-110., 24.), (-114., 31.), (-117., 32.),
            (-122., 37.), (-124., 42.), (-125., 49.), (-136., 58.), (-149., 61.), (-160., 56.),
            (-165., 61.),
        ],
        // Greenland & Caribbean
        &[(-52., 60.), (-44., 60.), (-35., 66.), (-22., 70.), (-18., 77.), (-26., 82.), (-44., 83.), (-56., 78.), (-55., 70.)],
        &[(-84., 22.), (-74., 20.), (-74., 22.), (-83., 23.)],
        // South America
        &[
            (-78., 9.), (-72., 12.), (-62., 10.), (-50., 1.), (-35., -6.), (-38., -14.),
            (-41., -22.), (-48., -26.), (-53., -34.), (-58., -38.), (-65., -42.), (-67., -50.),
            (-69., -55.), (-74., -52.), (-73., -40.), (-71., -30.), (-70., -18.), (-77., -12.),
            (-81., -5.), (-80., 1.), (-77., 5.),
        ],
        // UK, Iceland & Continental Europe
        &[(-10., 52.), (-6., 55.), (-6., 58.), (-2., 58.), (1., 52.), (-5., 50.)],
        &[(-24., 64.), (-14., 64.), (-14., 66.), (-24., 66.)],
        &[
            (-9., 37.), (-9., 43.), (-2., 44.), (-4., 48.), (2., 51.), (8., 54.), (10., 57.),
            (5., 60.), (10., 64.), (16., 69.), (28., 71.), (33., 69.), (42., 67.), (60., 69.),
            (60., 55.), (48., 47.), (40., 45.), (36., 46.), (29., 41.), (26., 40.), (23., 37.),
            (19., 40.), (16., 41.), (12., 44.), (8., 44.), (4., 43.), (0., 39.), (-5., 36.),
        ],
        &[(12., 44.), (16., 41.), (18., 40.), (16., 38.), (14., 40.), (10., 43.)],
        // Africa & Madagascar
        &[
            (-17., 15.), (-13., 27.), (-6., 36.), (10., 37.), (15., 32.), (25., 31.), (33., 31.),
            (35., 24.), (43., 12.), (51., 12.), (49., 5.), (41., -2.), (40., -11.), (35., -24.),
            (28., -33.), (18., -34.), (15., -26.), (12., -16.), (12., -6.), (9., 4.), (2., 6.),
            (-8., 5.), (-15., 11.),
        ],
        &[(44., -25.), (47., -25.), (50., -13.), (48., -12.), (44., -18.)],
        // Middle East & Eurasia
        &[(33., 31.), (36., 36.), (44., 37.), (50., 30.), (56., 26.), (59., 22.), (53., 16.), (44., 13.), (39., 21.), (35., 28.)],
        &[
            (36., 46.), (42., 67.), (60., 69.), (75., 72.), (95., 74.), (115., 73.), (140., 72.),
            (170., 68.), (178., 65.), (164., 60.), (158., 52.), (142., 54.), (135., 44.),
            (129., 41.), (128., 35.), (126., 37.), (122., 40.), (119., 38.), (122., 31.),
            (120., 24.), (113., 22.), (108., 21.), (109., 12.), (104., 10.), (101., 13.),
            (100., 7.), (103., 1.), (101., 3.), (98., 10.), (97., 16.), (92., 22.), (88., 22.),
            (80., 10.), (77., 8.), (73., 19.), (68., 24.), (61., 25.), (56., 26.), (50., 30.),
            (44., 37.), (36., 36.), (28., 38.), (29., 41.),
        ],
        // Japan, Taiwan, Philippines, Indonesia, Australia, New Zealand
        &[(130., 31.), (135., 34.), (140., 36.), (141., 41.), (145., 44.), (143., 45.), (139., 40.), (136., 37.), (131., 34.)],
        &[(120., 22.), (122., 22.), (122., 25.), (120., 25.)],
        &[(120., 14.), (123., 18.), (126., 9.), (123., 7.), (121., 12.)],
        &[(95., 5.), (104., -5.), (106., -6.), (102., 0.), (97., 4.)],
        &[(105., -6.), (115., -8.), (115., -9.), (105., -7.)],
        &[(109., -3.), (117., -3.), (119., 5.), (115., 7.), (109., 1.)],
        &[(132., -2.), (141., -3.), (150., -10.), (147., -10.), (138., -6.), (132., -4.)],
        &[
            (114., -22.), (122., -18.), (131., -12.), (136., -12.), (141., -16.), (142., -11.),
            (146., -17.), (153., -26.), (151., -34.), (146., -38.), (140., -38.), (136., -35.),
            (130., -32.), (122., -34.), (115., -34.), (113., -26.),
        ],
        &[(167., -46.), (172., -41.), (178., -37.), (176., -36.), (171., -42.), (166., -45.)],
    ];

    const COLS: usize = 186;
    const ROWS: usize = 84;
    let mut svg = String::with_capacity(280 * 1024);
    svg.push_str(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1400" height="660" viewBox="0 0 1400 660"><rect width="1400" height="660" fill="#08080a"/>"##,
    );
    let highlights: [(usize, usize); 6] = [(150, 30), (144, 44), (160, 26), (92, 18), (44, 24), (162, 62)];

    for r in 0..ROWS {
        let lat = 78.0 - (r as f32 / (ROWS - 1) as f32) * 134.0;
        let cy = 22.0 + r as f32 * 7.4;
        let dy = (r as f32 - 39.0) / 45.0;
        for c in 0..COLS {
            let lon = -172.0 + (c as f32 / (COLS - 1) as f32) * 352.0;
            if !POLYS.iter().any(|p| point_in_poly(lon, lat, p)) {
                continue;
            }
            let cx = 10.0 + c as f32 * 7.45;
            let dx = (c as f32 - 93.0) / 96.0;
            let dist = (dx * dx + dy * dy).sqrt();
            if highlights.contains(&(c, r)) {
                svg.push_str(&format!(
                    r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="1.7" fill="#d97736" fill-opacity="0.78"/>"##
                ));
            } else {
                let op = (0.32 - dist * 0.17).clamp(0.08, 0.30);
                svg.push_str(&format!(
                    r##"<circle cx="{cx:.1}" cy="{cy:.1}" r="1.3" fill="#ffffff" fill-opacity="{op:.2}"/>"##
                ));
            }
        }
    }
    svg.push_str("</svg>");
    svg.into_bytes()
}

#[derive(Clone, Debug)]
pub struct ResolvedIcon {
    pub base: &'static str,
    pub badge: Option<&'static str>,
    pub category: &'static str,
}

/// Resolve Spacedrive `.webp` base icon + optional Bearded `.svg` extension badge.
pub fn resolve_icon(name: &str, is_dir: bool) -> ResolvedIcon {
    if is_dir {
        return ResolvedIcon {
            base: ICON_FOLDER,
            badge: None,
            category: "folder",
        };
    }

    if name.eq_ignore_ascii_case("cmakelists.txt") {
        return ResolvedIcon {
            base: "kinds/Document.webp",
            badge: Some("ext/cmake.svg"),
            category: "code",
        };
    } else if name.eq_ignore_ascii_case("cargo.toml") {
        return ResolvedIcon {
            base: "kinds/Document.webp",
            badge: Some("ext/cargo.svg"),
            category: "code",
        };
    } else if name.eq_ignore_ascii_case("readme.md") {
        return ResolvedIcon {
            base: "kinds/Document.webp",
            badge: Some("ext/readme.svg"),
            category: "code",
        };
    } else if name.eq_ignore_ascii_case("dockerfile") {
        return ResolvedIcon {
            base: "kinds/Document.webp",
            badge: Some("ext/docker.svg"),
            category: "code",
        };
    } else if name.eq_ignore_ascii_case("makefile") {
        return ResolvedIcon {
            base: "kinds/Document.webp",
            badge: Some("ext/makefile.svg"),
            category: "code",
        };
    }

    let mut ext_buf = [0u8; 16];
    let ext = match name.rsplit_once('.') {
        Some((_, raw)) if !raw.is_empty() && raw.len() <= ext_buf.len() => {
            for (dst, &b) in ext_buf.iter_mut().zip(raw.as_bytes()) {
                *dst = b.to_ascii_lowercase();
            }
            std::str::from_utf8(&ext_buf[..raw.len()]).unwrap_or("")
        }
        _ => "",
    };

    match ext {
        "pdf" => ResolvedIcon { base: "kinds/Document_pdf.webp", badge: None, category: "document" },
        "doc" | "docx" | "odt" | "rtf" | "pages" => ResolvedIcon { base: "kinds/Document_doc.webp", badge: None, category: "document" },
        "xls" | "xlsx" | "xlsm" | "ods" | "numbers" => ResolvedIcon { base: "kinds/Document_xls.webp", badge: None, category: "document" },
        "srt" | "vtt" | "ass" | "sub" => ResolvedIcon { base: "kinds/Document_srt.webp", badge: None, category: "document" },
        "xmp" => ResolvedIcon { base: "kinds/Document_xmp.webp", badge: None, category: "document" },
        "txt" => ResolvedIcon { base: "kinds/Text_txt.webp", badge: None, category: "document" },
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" | "heic" => {
            ResolvedIcon { base: "kinds/Image.webp", badge: None, category: "image" }
        }
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "flv" | "wmv" | "m4v" | "ts" => {
            ResolvedIcon { base: "kinds/Video.webp", badge: None, category: "video" }
        }
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "wma" => {
            ResolvedIcon { base: "kinds/Audio.webp", badge: None, category: "audio" }
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" => {
            ResolvedIcon { base: "kinds/Archive.webp", badge: None, category: "archive" }
        }
        "db" | "sqlite" | "sqlite3" | "parquet" | "duckdb" => {
            ResolvedIcon { base: "kinds/Database.webp", badge: None, category: "database" }
        }
        "dmg" | "pkg" | "rpm" | "deb" | "appimage" | "msi" | "exe" | "apk" => {
            ResolvedIcon { base: "kinds/Package.webp", badge: None, category: "package" }
        }
        "pem" | "key" | "pub" | "crt" | "cer" | "p12" => {
            ResolvedIcon { base: "kinds/Key.webp", badge: None, category: "key" }
        }
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "blend" => {
            ResolvedIcon { base: "kinds/Mesh.webp", badge: None, category: "3d mesh" }
        }
        "epub" | "mobi" | "azw3" => {
            ResolvedIcon { base: "kinds/Book.webp", badge: None, category: "book" }
        }
        "c" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/c.svg"), category: "code" },
        "h" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/cheader.svg"), category: "code" },
        "cpp" | "cc" | "cxx" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/cpp.svg"), category: "code" },
        "hpp" | "hh" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/hpp.svg"), category: "code" },
        "rs" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/rust.svg"), category: "code" },
        "py" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/python.svg"), category: "code" },
        "go" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/go.svg"), category: "code" },
        "js" | "mjs" | "cjs" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/js.svg"), category: "code" },
        "tsx" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/reactts.svg"), category: "code" },
        "jsx" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/reactjs.svg"), category: "code" },
        "json" | "jsonl" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/json.svg"), category: "code" },
        "yaml" | "yml" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/yaml.svg"), category: "code" },
        "toml" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/toml.svg"), category: "code" },
        "xml" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/xml.svg"), category: "code" },
        "md" | "mdx" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/markdown.svg"), category: "code" },
        "csv" | "tsv" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/csv.svg"), category: "code" },
        "sql" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/sql.svg"), category: "code" },
        "sh" | "bash" | "zsh" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/shell.svg"), category: "code" },
        "html" | "htm" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/html.svg"), category: "code" },
        "css" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/css.svg"), category: "code" },
        "java" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/java.svg"), category: "code" },
        "log" => ResolvedIcon { base: "kinds/Document.webp", badge: Some("ext/log.svg"), category: "code" },
        _ => ResolvedIcon { base: "kinds/Document.webp", badge: None, category: "file" },
    }
}
