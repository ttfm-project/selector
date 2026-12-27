use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind};
use two_face::re_exports::syntect;
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

use super::tags::{is_dir, item_path, tag_value};

pub const TEXT_INITIAL_BYTES: usize = 32 * 1024;
pub const TEXT_STEP_BYTES: usize = 128 * 1024;
pub const INLINE_EDIT_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const HIGHLIGHT_MAX_LINE_BYTES: usize = 4096;
pub const WRAP_AUTO_OFF_TOTAL_BYTES: usize = 16 * 1024;
pub const TEXT_FONT_SIZE_DEFAULT: u16 = 13;
pub const TEXT_FONT_SIZE_MIN: u16 = 9;
pub const TEXT_FONT_SIZE_MAX: u16 = 28;
pub const DIR_ENTRY_LIMIT: usize = 200;
pub const IMAGE_ZOOM_MIN: f64 = 0.10;
pub const IMAGE_ZOOM_MAX: f64 = 64.0;
pub const HUD_HIDE_DELAY_MS: u64 = 1200;
pub const SIDE_NAV_HEIGHT_RATIO: f64 = 0.33;
pub const SIDE_NAV_MIN_HEIGHT: i32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewKind {
    Image,
    Text,
    Directory,
}

impl PreviewKind {
    pub const ALL: [Self; 3] = [Self::Image, Self::Text, Self::Directory];

    pub fn key(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Text => "text",
            Self::Directory => "directory",
        }
    }

    pub fn setting_label(self) -> &'static str {
        match self {
            Self::Image => "画像プレビューを有効にする",
            Self::Text => "テキストプレビューを有効にする",
            Self::Directory => "ディレクトリプレビューを有効にする",
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FocusPreviewMode {
    #[default]
    #[serde(alias = "icon")]
    Medium,
    Large,
}

impl FocusPreviewMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Medium => Self::Large,
            Self::Large => Self::Medium,
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Medium => "通常プレビューへ戻す",
            Self::Large => "大プレビューで表示",
        }
    }

    pub fn widget_name(self) -> &'static str {
        match self {
            Self::Medium => "focus-mode-medium",
            Self::Large => "focus-mode-large",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryPreview {
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewContent {
    Image {
        path: PathBuf,
    },
    Text {
        text: String,
        source_path: Option<PathBuf>,
        loaded_bytes: usize,
        total_bytes: usize,
        truncated: bool,
    },
    Directory {
        entries: Vec<DirEntryPreview>,
        truncated: bool,
    },
    None,
}

impl PreviewContent {
    pub fn kind(&self) -> Option<PreviewKind> {
        match self {
            Self::Image { .. } => Some(PreviewKind::Image),
            Self::Text { .. } => Some(PreviewKind::Text),
            Self::Directory { .. } => Some(PreviewKind::Directory),
            Self::None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusNav {
    pub index: usize,
    pub total: usize,
    pub has_more: bool,
}

impl FocusNav {
    pub fn format_pos(self) -> String {
        let suffix = if self.has_more { "+" } else { "" };
        format!("{} / {}{suffix}", self.index + 1, self.total)
    }

    pub fn has_prev(self) -> bool {
        self.index > 0 || (!self.has_more && self.total > 1)
    }

    pub fn has_next(self) -> bool {
        self.index + 1 < self.total
            || self.has_more
            || (!self.has_more && self.total > 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageZoom {
    AutoFit,
    FitFill,
    Scale(f64),
}

pub fn is_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "svg"
            | "ico"
            | "tif"
            | "tiff"
            | "avif"
    )
}

pub fn decode_utf8_prefix(bytes: &[u8], truncated: bool) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(valid) => Some(valid.to_string()),
        Err(error) if truncated && error.error_len().is_none() => {
            let prefix = &bytes[..error.valid_up_to()];
            // `valid_up_to` guarantees valid UTF-8 for the leading slice.
            std::str::from_utf8(prefix).ok().map(str::to_string)
        }
        Err(_) => None,
    }
}

pub fn read_text_preview(
    path: &Path,
    max_bytes: usize,
) -> Option<PreviewContent> {
    // Unreadable files fall back to the default icon-only focus card.
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let total_bytes = meta.len() as usize;
    // Unreadable files fall back to the default icon-only focus card.
    let file = File::open(path).ok()?;
    let mut buf = Vec::with_capacity(max_bytes.min(total_bytes));
    // Read failure on preview input falls back to icon-only focus card.
    file.take(max_bytes as u64).read_to_end(&mut buf).ok()?;
    let truncated = total_bytes > buf.len();
    let text = decode_utf8_prefix(&buf, truncated)?;
    Some(PreviewContent::Text {
        text,
        source_path: Some(path.to_path_buf()),
        loaded_bytes: buf.len(),
        total_bytes,
        truncated,
    })
}

pub fn read_directory_preview(
    path: &Path,
    limit: usize,
) -> Option<PreviewContent> {
    // Unreadable directories fall back to icon-only focus card.
    let rd = fs::read_dir(path).ok()?;
    let mut entries = Vec::new();
    for entry in rd {
        // Skip unreadable individual directory entries during preview.
        let Ok(entry) = entry else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = entry
            .file_type()
            // Treat entries with unknown type as regular files.
            .map(|kind| kind.is_dir())
            .unwrap_or(false);
        entries.push(DirEntryPreview { name, is_dir });
    }
    entries.sort_by(|a, b| {
        (!a.is_dir, a.name.to_ascii_lowercase(), &a.name).cmp(&(
            !b.is_dir,
            b.name.to_ascii_lowercase(),
            &b.name,
        ))
    });
    let truncated = entries.len() > limit;
    entries.truncate(limit);
    Some(PreviewContent::Directory { entries, truncated })
}

fn truncate_utf8_prefix(mut text: String, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut cut = max_bytes;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    (text, true)
}

pub(super) fn is_gztext(item: &Item) -> bool {
    tag_value(item, SType::ItemfileType).is_some_and(|v| v == "gztext")
}

fn read_gztext_preview(
    path: &Path,
    max_bytes: usize,
) -> Option<PreviewContent> {
    // Unreadable or invalid gztext falls back to the icon-only focus card.
    let raw = ttfm::itemdata::read_itemdata(
        path,
        true,
        ttfm::itemdata::MAX_ITEMDATA_BYTES,
    )
    .ok()?;
    let total_bytes = raw.len();
    let (text, truncated) = truncate_utf8_prefix(raw, max_bytes);
    let loaded_bytes = text.len();
    Some(PreviewContent::Text {
        text,
        source_path: None,
        loaded_bytes,
        total_bytes,
        truncated,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Editability {
    Editable,
    ReadOnly(String),
    NotApplicable,
}

fn is_binary_itemfile(item: &Item) -> bool {
    tag_value(item, SType::ItemfileType).is_some_and(|v| v == "binary")
}

/// Classify whether `item` can be edited in the inline focus text editor.
pub fn item_editability(item: &Item) -> Editability {
    if item.item_kind == ItemKind::Item {
        return if item.id.is_stored() {
            Editability::Editable
        } else {
            Editability::NotApplicable
        };
    }
    if item.item_kind != ItemKind::File {
        return Editability::NotApplicable;
    }
    if is_binary_itemfile(item) {
        return Editability::ReadOnly(
            "バイナリ形式のため外部アプリで開いてください".to_string(),
        );
    }
    let Some(path) = item_path(item) else {
        return Editability::NotApplicable;
    };
    if is_dir(item) || path.is_dir() || is_image_path(&path) {
        return Editability::NotApplicable;
    }
    if is_gztext(item) {
        return match ttfm::itemdata::read_itemdata(
            &path,
            true,
            INLINE_EDIT_MAX_BYTES,
        ) {
            Ok(_) => Editability::Editable,
            Err(_) => Editability::ReadOnly(
                "テキストデータを読み込めないか上限 (2 MiB) を超えています"
                    .to_string(),
            ),
        };
    }
    let Ok(meta) = fs::metadata(&path) else {
        return Editability::NotApplicable;
    };
    if !meta.is_file() {
        return Editability::NotApplicable;
    }
    if meta.len() > INLINE_EDIT_MAX_BYTES as u64 {
        return Editability::ReadOnly(
            "ファイルサイズが上限 (2 MiB) を超えています".to_string(),
        );
    }
    if meta.permissions().readonly() {
        return Editability::ReadOnly("読み取り専用ファイルです".to_string());
    }
    let Ok(file) = File::open(&path) else {
        return Editability::ReadOnly("ファイルを読み込めません".to_string());
    };
    let mut probe =
        Vec::with_capacity(TEXT_INITIAL_BYTES.min(meta.len() as usize));
    if file
        .take(TEXT_INITIAL_BYTES as u64)
        .read_to_end(&mut probe)
        .is_err()
    {
        return Editability::ReadOnly("ファイルを読み込めません".to_string());
    }
    let truncated = meta.len() as usize > probe.len();
    if decode_utf8_prefix(&probe, truncated).is_none() {
        return Editability::NotApplicable;
    }
    Editability::Editable
}

/// Load the full UTF-8 content for inline editing of `item`.
pub fn load_full_editable_text(item: &Item) -> Result<String, String> {
    if item.item_kind == ItemKind::Item {
        return Ok(String::new());
    }
    let path = item_path(item)
        .ok_or_else(|| "編集対象のパスが見つかりません".to_string())?;
    if is_gztext(item) {
        return ttfm::itemdata::read_itemdata(
            &path,
            true,
            INLINE_EDIT_MAX_BYTES,
        )
        .map_err(|e| format!("テキストデータを読み込めません: {e}"));
    }
    let meta = fs::metadata(&path)
        .map_err(|e| format!("ファイル情報を取得できません: {e}"))?;
    if meta.len() > INLINE_EDIT_MAX_BYTES as u64 {
        return Err("ファイルサイズが上限 (2 MiB) を超えています".into());
    }
    let bytes = fs::read(&path)
        .map_err(|e| format!("ファイルを読み込めません: {e}"))?;
    if bytes.contains(&0) {
        return Err("バイナリファイルは内蔵エディタで編集できません".into());
    }
    String::from_utf8(bytes).map_err(|_| {
        "UTF-8 以外のテキストは内蔵エディタで編集できません".into()
    })
}

pub fn load_preview(item: &Item) -> PreviewContent {
    if item.item_kind != ItemKind::File {
        return PreviewContent::None;
    }
    let Some(path) = item_path(item) else {
        return PreviewContent::None;
    };
    if is_dir(item) || path.is_dir() {
        return read_directory_preview(&path, DIR_ENTRY_LIMIT)
            .unwrap_or(PreviewContent::None);
    }
    if is_gztext(item) {
        return read_gztext_preview(&path, TEXT_INITIAL_BYTES)
            .unwrap_or(PreviewContent::None);
    }
    if is_image_path(&path) {
        if path.is_file() {
            return PreviewContent::Image { path };
        }
        return PreviewContent::None;
    }
    read_text_preview(&path, TEXT_INITIAL_BYTES).unwrap_or(PreviewContent::None)
}

pub fn focus_nav_for(
    items: &[Item],
    focused: &[Item],
    has_more: bool,
) -> Option<FocusNav> {
    let [only] = focused else {
        return None;
    };
    if items.len() <= 1 && !has_more {
        return None;
    }
    let index = items.iter().position(|item| item.id == only.id)?;
    Some(FocusNav {
        index,
        total: items.len(),
        has_more,
    })
}

pub fn step_focus_id(
    items: &[Item],
    focused: &[Item],
    delta: isize,
    has_more: bool,
) -> Option<ItemId> {
    let nav = focus_nav_for(items, focused, has_more)?;
    let next = nav.index as isize + delta;
    if next < 0 {
        return (!has_more && nav.total > 1).then(|| items[nav.total - 1].id);
    }
    if next as usize >= nav.total {
        return (!has_more && nav.total > 1).then(|| items[0].id);
    }
    Some(items[next as usize].id)
}

pub fn step_image_zoom_from(
    current: ImageZoom,
    base_scale: f64,
    factor: f64,
) -> ImageZoom {
    let base = match current {
        ImageZoom::AutoFit | ImageZoom::FitFill => base_scale,
        ImageZoom::Scale(scale) => scale,
    };
    let next = (base * factor).clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX);
    ImageZoom::Scale(next)
}

pub fn step_image_zoom(current: ImageZoom, factor: f64) -> ImageZoom {
    step_image_zoom_from(current, 1.0, factor)
}

pub fn fit_image_scale(
    img_w: f64,
    img_h: f64,
    view_w: f64,
    view_h: f64,
    allow_upscale: bool,
) -> f64 {
    if img_w <= 0.0 || img_h <= 0.0 || view_w <= 0.0 || view_h <= 0.0 {
        return 1.0;
    }
    let raw = (view_w / img_w).min(view_h / img_h);
    if allow_upscale {
        raw.clamp(IMAGE_ZOOM_MIN, IMAGE_ZOOM_MAX)
    } else {
        raw.min(1.0)
    }
}

pub fn zoom_around_point(
    old_scale: f64,
    new_scale: f64,
    pan: (f64, f64),
    pointer: (f64, f64),
    center: (f64, f64),
) -> (f64, f64) {
    if old_scale <= 0.0 {
        return pan;
    }
    let ratio = new_scale / old_scale;
    let dx = pointer.0 - center.0;
    let dy = pointer.1 - center.1;
    ((pan.0 - dx) * ratio + dx, (pan.1 - dy) * ratio + dy)
}

pub fn is_near_viewer_edge(x: f64, y: f64, w: f64, h: f64) -> bool {
    const EDGE_X: f64 = 68.0;
    const EDGE_Y: f64 = 72.0;
    if w <= 0.0 || h <= 0.0 {
        return true;
    }
    x <= EDGE_X || x >= w - EDGE_X || y <= EDGE_Y || y >= h - EDGE_Y
}

/// Return the vertical height of the side navigation button for `view_h`.
pub fn side_nav_height(view_h: i32) -> i32 {
    if view_h <= 0 {
        return 0;
    }
    let scaled = (f64::from(view_h) * SIDE_NAV_HEIGHT_RATIO).round() as i32;
    scaled.max(SIDE_NAV_MIN_HEIGHT).min(view_h)
}

/// Return centered `(top, bottom)` Y bounds for the side navigation zone.
pub fn side_nav_vertical_bounds(h: f64) -> (f64, f64) {
    if h <= 0.0 {
        return (0.0, 0.0);
    }
    let nav_h = (h * SIDE_NAV_HEIGHT_RATIO)
        .max(f64::from(SIDE_NAV_MIN_HEIGHT))
        .min(h);
    let top = (h - nav_h) * 0.5;
    (top, top + nav_h)
}

pub fn is_in_side_nav_zone(x: f64, y: f64, w: f64, h: f64) -> bool {
    const ZONE_X: f64 = 68.0;
    if w <= 0.0 || h <= 0.0 {
        return false;
    }
    let in_x = x <= ZONE_X || x >= w - ZONE_X;
    let (top, bottom) = side_nav_vertical_bounds(h);
    in_x && y >= top && y <= bottom
}

pub fn focus_wheel_step(dy: f64) -> Option<isize> {
    if dy > 0.0 {
        Some(1)
    } else if dy < 0.0 {
        Some(-1)
    } else {
        None
    }
}

pub fn clamp_text_font_size(size: u16) -> u16 {
    size.clamp(TEXT_FONT_SIZE_MIN, TEXT_FONT_SIZE_MAX)
}

pub fn step_text_font_size(current: u16, delta: i16) -> u16 {
    (current as i16 + delta)
        .clamp(TEXT_FONT_SIZE_MIN as i16, TEXT_FONT_SIZE_MAX as i16) as u16
}

pub fn has_long_line(text: &str, max_line_bytes: usize) -> bool {
    text.lines().any(|line| line.len() > max_line_bytes)
}

pub fn default_large_text_wrap(text: &str) -> bool {
    !(text.len() >= WRAP_AUTO_OFF_TOTAL_BYTES
        && has_long_line(text, HIGHLIGHT_MAX_LINE_BYTES))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start_char: usize,
    pub end_char: usize,
    pub fg: (u8, u8, u8, u8),
    pub bold: bool,
    pub italic: bool,
}

fn syntax_set() -> &'static syntect::parsing::SyntaxSet {
    static SYNTAXES: OnceLock<syntect::parsing::SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(two_face::syntax::extra_newlines)
}

fn highlight_theme() -> &'static syntect::highlighting::Theme {
    static THEMES: OnceLock<EmbeddedLazyThemeSet> = OnceLock::new();
    let set = THEMES.get_or_init(two_face::theme::extra);
    &set[EmbeddedThemeName::Nord]
}

fn resolve_syntax<'a>(
    ss: &'a syntect::parsing::SyntaxSet,
    path: &Path,
) -> Option<&'a syntect::parsing::SyntaxReference> {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if let Some(syn) = ss.find_syntax_by_extension(ext) {
            return Some(syn);
        }
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|name| ss.find_syntax_by_extension(name))
}

pub fn highlight_source_text(
    text: &str,
    path: Option<&Path>,
) -> Vec<HighlightSpan> {
    let Some(path) = path.filter(|_| !text.is_empty()) else {
        return Vec::new();
    };
    let ss = syntax_set();
    let Some(syntax) = resolve_syntax(ss, path) else {
        return Vec::new();
    };
    if syntax.name == "Plain Text" {
        return Vec::new();
    }
    let mut highlighter =
        syntect::easy::HighlightLines::new(syntax, highlight_theme());
    let mut spans = Vec::new();
    let mut char_offset = 0_usize;
    for line in syntect::util::LinesWithEndings::from(text) {
        if line.len() > HIGHLIGHT_MAX_LINE_BYTES {
            char_offset += line.chars().count();
            continue;
        }
        let Ok(ranges) = highlighter.highlight_line(line, ss) else {
            char_offset += line.chars().count();
            continue;
        };
        for (style, segment) in ranges {
            let len = segment.chars().count();
            if len == 0 {
                continue;
            }
            let fg = style.foreground;
            spans.push(HighlightSpan {
                start_char: char_offset,
                end_char: char_offset + len,
                fg: (fg.r, fg.g, fg.b, fg.a),
                bold: style
                    .font_style
                    .contains(syntect::highlighting::FontStyle::BOLD),
                italic: style
                    .font_style
                    .contains(syntect::highlighting::FontStyle::ITALIC),
            });
            char_offset += len;
        }
    }
    spans
}

pub fn format_zoom_label(zoom: ImageZoom) -> String {
    match zoom {
        ImageZoom::AutoFit => "自動".to_string(),
        ImageZoom::FitFill => "フィット".to_string(),
        ImageZoom::Scale(scale) => {
            format!("{}%", (scale * 100.0).round() as i32)
        }
    }
}

pub fn line_number_digits(line_count: usize) -> usize {
    line_count.max(1).to_string().len().max(2)
}

#[cfg(test)]
mod tests;
