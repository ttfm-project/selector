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
mod tests {
    use std::fs;
    use std::path::Path;

    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    use super::{
        clamp_text_font_size, decode_utf8_prefix, default_large_text_wrap,
        fit_image_scale, focus_nav_for, focus_wheel_step, format_zoom_label,
        has_long_line, highlight_source_text, is_image_path,
        is_in_side_nav_zone, is_near_viewer_edge, item_editability,
        line_number_digits, load_full_editable_text, load_preview,
        read_directory_preview, read_text_preview, side_nav_height,
        side_nav_vertical_bounds, step_focus_id, step_image_zoom,
        step_image_zoom_from, step_text_font_size, zoom_around_point,
        DirEntryPreview, Editability, FocusNav, FocusPreviewMode, ImageZoom,
        PreviewContent, PreviewKind, HIGHLIGHT_MAX_LINE_BYTES,
        SIDE_NAV_HEIGHT_RATIO, SIDE_NAV_MIN_HEIGHT, TEXT_FONT_SIZE_DEFAULT,
        TEXT_FONT_SIZE_MAX, TEXT_FONT_SIZE_MIN, TEXT_INITIAL_BYTES,
        WRAP_AUTO_OFF_TOTAL_BYTES,
    };
    use crate::test_support::{write_gz, TempHome};

    fn file_item(id: i64, dir: &str, name: &str, is_dir: bool) -> Item {
        let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Parentdir, dir), Origin::Builtin);
        item.tags
            .push(TypedTag::new(SType::Filename, name), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, name), Origin::Builtin);
        if is_dir {
            item.tags
                .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        }
        item
    }

    #[test]
    fn preview_kind_keys_and_mode_metadata() {
        assert_eq!(PreviewKind::Image.key(), "image");
        assert_eq!(PreviewKind::Text.key(), "text");
        assert_eq!(PreviewKind::Directory.key(), "directory");
        assert_eq!(PreviewKind::ALL.len(), 3);
        assert_eq!(FocusPreviewMode::default(), FocusPreviewMode::Medium);
        assert_eq!(FocusPreviewMode::Medium.toggled(), FocusPreviewMode::Large);
        assert_eq!(FocusPreviewMode::Large.toggled(), FocusPreviewMode::Medium);
        assert_eq!(FocusPreviewMode::Medium.tooltip(), "通常プレビューへ戻す");
        assert_eq!(FocusPreviewMode::Large.tooltip(), "大プレビューで表示");
    }

    #[test]
    fn is_image_path_detects_supported_extensions_case_insensitively() {
        assert!(is_image_path("a/cat.PNG".as_ref()));
        assert!(is_image_path("a/sea.jpeg".as_ref()));
        assert!(is_image_path("a/icon.webp".as_ref()));
        assert!(!is_image_path("a/notes.txt".as_ref()));
        assert!(!is_image_path("a/noext".as_ref()));
    }

    #[test]
    fn decode_utf8_prefix_rejects_binary_and_trims_truncated_char() {
        assert_eq!(decode_utf8_prefix(b"abc\0def", false), None);
        let raw = "あいう".as_bytes();
        let cut = &raw[..4];
        assert_eq!(decode_utf8_prefix(cut, true), Some("あ".to_string()));
        assert_eq!(decode_utf8_prefix(cut, false), None);
    }

    #[test]
    fn read_text_preview_respects_limit_and_reports_truncation() {
        let dir = TempHome::new("preview-text");
        let path = dir.join("sample.txt");
        fs::write(&path, "hello world!").unwrap();

        let part = read_text_preview(&path, 5).unwrap();
        assert_eq!(
            part,
            PreviewContent::Text {
                text: "hello".to_string(),
                source_path: Some(path.clone()),
                loaded_bytes: 5,
                total_bytes: 12,
                truncated: true,
            }
        );

        let full = read_text_preview(&path, 32).unwrap();
        assert_eq!(
            full,
            PreviewContent::Text {
                text: "hello world!".to_string(),
                source_path: Some(path),
                loaded_bytes: 12,
                total_bytes: 12,
                truncated: false,
            }
        );
    }

    #[test]
    fn read_directory_preview_sorts_dirs_first_and_truncates() {
        let dir = TempHome::new("preview-dir");
        fs::create_dir_all(dir.join("zeta_dir")).unwrap();
        fs::create_dir_all(dir.join("alpha_dir")).unwrap();
        fs::write(dir.join("beta.txt"), "b").unwrap();
        fs::write(dir.join("alpha.txt"), "a").unwrap();

        let all = read_directory_preview(&dir, 10).unwrap();
        assert_eq!(
            all,
            PreviewContent::Directory {
                entries: vec![
                    DirEntryPreview {
                        name: "alpha_dir".into(),
                        is_dir: true,
                    },
                    DirEntryPreview {
                        name: "zeta_dir".into(),
                        is_dir: true,
                    },
                    DirEntryPreview {
                        name: "alpha.txt".into(),
                        is_dir: false,
                    },
                    DirEntryPreview {
                        name: "beta.txt".into(),
                        is_dir: false,
                    },
                ],
                truncated: false,
            }
        );

        let capped = read_directory_preview(&dir, 2).unwrap();
        assert_eq!(
            capped,
            PreviewContent::Directory {
                entries: vec![
                    DirEntryPreview {
                        name: "alpha_dir".into(),
                        is_dir: true,
                    },
                    DirEntryPreview {
                        name: "zeta_dir".into(),
                        is_dir: true,
                    },
                ],
                truncated: true,
            }
        );
    }

    #[test]
    fn load_preview_dispatches_file_note_dir_and_missing() {
        let dir = TempHome::new("preview-load");
        let dir_str = dir.to_string_lossy().to_string();
        fs::write(dir.join("pic.png"), b"png").unwrap();
        fs::write(dir.join("doc.md"), "line1\nline2").unwrap();
        fs::write(dir.join("bin.dat"), [0u8, 1, 2]).unwrap();

        let img = file_item(1, &dir_str, "pic.png", false);
        assert_eq!(
            load_preview(&img),
            PreviewContent::Image {
                path: dir.join("pic.png")
            }
        );

        let txt = file_item(2, &dir_str, "doc.md", false);
        assert_eq!(load_preview(&txt).kind(), Some(PreviewKind::Text));

        let bin = file_item(3, &dir_str, "bin.dat", false);
        assert_eq!(load_preview(&bin), PreviewContent::None);

        let missing = file_item(4, &dir_str, "gone.txt", false);
        assert_eq!(load_preview(&missing), PreviewContent::None);

        let plain_item = Item::new_empty(ItemId::Stored(5), ItemKind::Item);
        assert_eq!(load_preview(&plain_item), PreviewContent::None);

        let gz_path = dir.join("memo.txt.gz");
        write_gz(&gz_path, "メモ本文");
        let mut gz_item = Item::new_empty(ItemId::Stored(7), ItemKind::File);
        gz_item.tags.push(
            TypedTag::new(SType::Itemfile, gz_path.to_string_lossy().as_ref()),
            Origin::File,
        );
        gz_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
        assert_eq!(
            load_preview(&gz_item),
            PreviewContent::Text {
                text: "メモ本文".to_string(),
                source_path: None,
                loaded_bytes: "メモ本文".len(),
                total_bytes: "メモ本文".len(),
                truncated: false,
            }
        );

        let tag_item = Item::new_empty(ItemId::Stored(6), ItemKind::Tag);
        assert_eq!(load_preview(&tag_item), PreviewContent::None);
    }

    #[test]
    fn focus_nav_and_step_handle_boundaries_and_stacks() {
        let a = file_item(1, "/tmp", "a", false);
        let b = file_item(2, "/tmp", "b", false);
        let c = file_item(3, "/tmp", "c", false);
        let items = vec![a.clone(), b.clone(), c.clone()];

        let nav_more =
            focus_nav_for(&items, std::slice::from_ref(&c), true).unwrap();
        assert_eq!(
            nav_more,
            FocusNav {
                index: 2,
                total: 3,
                has_more: true
            }
        );
        assert_eq!(nav_more.format_pos(), "3 / 3+");
        assert!(nav_more.has_next());

        let nav_first_more =
            focus_nav_for(&items, std::slice::from_ref(&a), true).unwrap();
        assert!(!nav_first_more.has_prev());
        assert!(nav_first_more.has_next());

        let nav_done =
            focus_nav_for(&items, std::slice::from_ref(&a), false).unwrap();
        assert_eq!(nav_done.format_pos(), "1 / 3");
        assert!(nav_done.has_prev());
        assert!(nav_done.has_next());

        assert_eq!(focus_nav_for(&items, &[a.clone(), b.clone()], false), None);
        assert_eq!(
            focus_nav_for(std::slice::from_ref(&a), &[a.clone()], false),
            None
        );

        assert_eq!(
            step_focus_id(&items, std::slice::from_ref(&a), -1, true),
            None
        );
        assert_eq!(
            step_focus_id(&items, std::slice::from_ref(&a), -1, false),
            Some(ItemId::Stored(3))
        );
        assert_eq!(
            step_focus_id(&items, std::slice::from_ref(&c), 1, false),
            Some(ItemId::Stored(1))
        );
        assert_eq!(
            step_focus_id(&items, std::slice::from_ref(&c), 1, true),
            None
        );
        assert_eq!(
            step_focus_id(&items, &[b], 1, true),
            Some(ItemId::Stored(3))
        );
    }

    #[test]
    fn zoom_and_line_digit_helpers_clamp_and_format() {
        assert_eq!(format_zoom_label(ImageZoom::AutoFit), "自動");
        assert_eq!(format_zoom_label(ImageZoom::FitFill), "フィット");
        let z1 = step_image_zoom(ImageZoom::AutoFit, 1.25);
        assert_eq!(format_zoom_label(z1), "125%");
        let z_fit = step_image_zoom_from(ImageZoom::AutoFit, 0.4, 1.25);
        assert_eq!(format_zoom_label(z_fit), "50%");
        let z_fill = step_image_zoom_from(ImageZoom::FitFill, 2.0, 1.25);
        assert_eq!(format_zoom_label(z_fill), "250%");
        let zmax = step_image_zoom(ImageZoom::Scale(60.0), 2.0);
        assert_eq!(format_zoom_label(zmax), "6400%");
        let zmin = step_image_zoom(ImageZoom::Scale(0.12), 0.5);
        assert_eq!(format_zoom_label(zmin), "10%");

        assert_eq!(fit_image_scale(128.0, 96.0, 520.0, 320.0, false), 1.0);
        assert!(
            (fit_image_scale(128.0, 96.0, 640.0, 480.0, true) - 5.0).abs()
                < 1e-9
        );
        assert!(
            (fit_image_scale(1000.0, 500.0, 500.0, 400.0, true) - 0.5).abs()
                < 1e-9
        );
        assert_eq!(fit_image_scale(0.0, 100.0, 500.0, 400.0, true), 1.0);

        let pan = zoom_around_point(
            1.0,
            2.0,
            (0.0, 0.0),
            (150.0, 100.0),
            (100.0, 100.0),
        );
        assert_eq!(pan, (-50.0, 0.0));

        assert!(is_near_viewer_edge(10.0, 300.0, 800.0, 600.0));
        assert!(is_near_viewer_edge(750.0, 300.0, 800.0, 600.0));
        assert!(is_near_viewer_edge(400.0, 20.0, 800.0, 600.0));
        assert!(is_near_viewer_edge(400.0, 560.0, 800.0, 600.0));
        assert!(!is_near_viewer_edge(400.0, 300.0, 800.0, 600.0));

        assert_eq!(line_number_digits(1), 2);
        assert_eq!(line_number_digits(99), 2);
        assert_eq!(line_number_digits(100), 3);
        assert_eq!(line_number_digits(10000), 5);
    }

    #[test]
    fn text_font_size_and_wheel_nav_helpers_behave_as_expected() {
        assert_eq!(clamp_text_font_size(2), TEXT_FONT_SIZE_MIN);
        assert_eq!(clamp_text_font_size(99), TEXT_FONT_SIZE_MAX);
        assert_eq!(clamp_text_font_size(16), 16);
        assert_eq!(step_text_font_size(TEXT_FONT_SIZE_DEFAULT, 2), 15);
        assert_eq!(
            step_text_font_size(TEXT_FONT_SIZE_MIN, -3),
            TEXT_FONT_SIZE_MIN
        );
        assert_eq!(
            step_text_font_size(TEXT_FONT_SIZE_MAX, 3),
            TEXT_FONT_SIZE_MAX
        );

        assert_eq!(focus_wheel_step(0.0), None);
        assert_eq!(focus_wheel_step(1.0), Some(1));
        assert_eq!(focus_wheel_step(-0.5), Some(-1));

        assert_eq!(SIDE_NAV_HEIGHT_RATIO, 0.33);
        assert_eq!(SIDE_NAV_MIN_HEIGHT, 64);
        assert_eq!(side_nav_height(0), 0);
        assert_eq!(side_nav_height(-10), 0);
        assert_eq!(side_nav_height(40), 40);
        assert_eq!(side_nav_height(100), 64);
        assert_eq!(side_nav_height(400), 132);
        assert_eq!(side_nav_height(600), 198);
        assert_eq!(side_nav_height(800), 264);

        assert_eq!(side_nav_vertical_bounds(0.0), (0.0, 0.0));
        assert_eq!(side_nav_vertical_bounds(600.0), (201.0, 399.0));
        assert_eq!(side_nav_vertical_bounds(100.0), (18.0, 82.0));

        assert!(is_in_side_nav_zone(20.0, 300.0, 800.0, 600.0));
        assert!(is_in_side_nav_zone(760.0, 300.0, 800.0, 600.0));
        assert!(is_in_side_nav_zone(20.0, 201.0, 800.0, 600.0));
        assert!(is_in_side_nav_zone(760.0, 399.0, 800.0, 600.0));
        assert!(!is_in_side_nav_zone(20.0, 150.0, 800.0, 600.0));
        assert!(!is_in_side_nav_zone(760.0, 450.0, 800.0, 600.0));
        assert!(!is_in_side_nav_zone(400.0, 300.0, 800.0, 600.0));
        assert!(!is_in_side_nav_zone(20.0, 20.0, 800.0, 600.0));
        assert!(!is_in_side_nav_zone(760.0, 580.0, 800.0, 600.0));
        assert!(!is_in_side_nav_zone(10.0, 10.0, 0.0, 0.0));
    }

    #[test]
    fn highlight_source_text_spans_use_char_offsets_for_code_only() {
        let rust =
            "fn main() {\n    // 日本語コメント\n    let x = \"abc\";\n}";
        let total = rust.chars().count();
        let spans = highlight_source_text(rust, Some(Path::new("main.rs")));
        assert!(!spans.is_empty());
        for span in &spans {
            assert!(span.start_char < span.end_char);
            assert!(span.end_char <= total);
        }
        let distinct: std::collections::BTreeSet<_> =
            spans.iter().map(|s| s.fg).collect();
        assert!(distinct.len() >= 3, "{distinct:?}");

        let toml = "[package]\nname = \"selector\"\n";
        assert!(!highlight_source_text(toml, Some(Path::new("Cargo.toml")))
            .is_empty());

        let md = "# 見出し\n- 項目 `code`\n";
        assert!(
            !highlight_source_text(md, Some(Path::new("README.md"))).is_empty()
        );

        assert!(highlight_source_text("plain", None).is_empty());
        assert!(highlight_source_text("plain", Some(Path::new("note.txt")))
            .is_empty());
    }

    #[test]
    fn long_line_safety_guards_wrap_highlight_and_large_notes() {
        let one_long = "x".repeat(HIGHLIGHT_MAX_LINE_BYTES + 200);
        assert!(has_long_line(&one_long, HIGHLIGHT_MAX_LINE_BYTES));
        assert!(default_large_text_wrap(&one_long));

        let many_short = "fn f() {}\n".repeat(2000);
        assert!(many_short.len() >= WRAP_AUTO_OFF_TOTAL_BYTES);
        assert!(default_large_text_wrap(&many_short));

        let big_with_long = format!("{many_short}{one_long}");
        assert!(!default_large_text_wrap(&big_with_long));

        let prefix = "fn a() {}\n";
        let suffix = "let y = 1;\n";
        let mixed = format!("{prefix}{one_long}\n{suffix}");
        let spans = highlight_source_text(&mixed, Some(Path::new("a.rs")));
        let long_start = prefix.chars().count();
        let long_end = long_start + one_long.chars().count() + 1;
        assert!(spans.iter().any(|s| s.end_char <= long_start));
        assert!(spans.iter().any(|s| s.start_char >= long_end));
        assert!(spans
            .iter()
            .all(|s| s.end_char <= long_start || s.start_char >= long_end));

        let dir = TempHome::new("preview-large-gztext");
        let gz_path = dir.join("large.txt.gz");
        let body = "あ".repeat(12_000);
        let total = body.len();
        assert!(total > TEXT_INITIAL_BYTES);
        write_gz(&gz_path, &body);
        let mut gz_item = Item::new_empty(ItemId::Stored(77), ItemKind::File);
        gz_item.tags.push(
            TypedTag::new(SType::Itemfile, gz_path.to_string_lossy().as_ref()),
            Origin::File,
        );
        gz_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
        let PreviewContent::Text {
            text,
            source_path,
            loaded_bytes,
            total_bytes,
            truncated,
        } = load_preview(&gz_item)
        else {
            panic!("gztext itemfile must load as text");
        };
        assert!(source_path.is_none());
        assert!(loaded_bytes <= TEXT_INITIAL_BYTES);
        assert_eq!(text.len(), loaded_bytes);
        assert_eq!(total_bytes, total);
        assert!(truncated);
    }

    #[test]
    fn item_editability_and_load_full_text_handle_item_gztext_and_binary() {
        let item = Item::new_empty(ItemId::Stored(1), ItemKind::Item);
        assert_eq!(item_editability(&item), Editability::Editable);
        assert_eq!(load_full_editable_text(&item).unwrap(), "");

        let volatile = Item::new_empty(ItemId::Volatile(1), ItemKind::Item);
        assert_eq!(item_editability(&volatile), Editability::NotApplicable);

        let mut bin = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        bin.tags.push(
            TypedTag::new(SType::Itemfile, "/tmp/slot.bin"),
            Origin::Builtin,
        );
        bin.tags.push(
            TypedTag::new(SType::ItemfileType, "binary"),
            Origin::Builtin,
        );
        assert!(matches!(item_editability(&bin), Editability::ReadOnly(_)));
    }
}
