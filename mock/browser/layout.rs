use std::collections::{BTreeMap, HashSet};

use relm4::gtk::glib;
use ttfm::types::SType;
use ttfm::{Item, TagType, TypedTag};

use super::prefs::{
    is_user_display_tag, CardSize, DEFAULT_LIST_COLUMNS, THUMB_BUCKETS,
};
use crate::domain::tags::{
    format_tag_label, item_all_tags, item_title, parentdir,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridLayout {
    pub min_columns: u32,
    pub max_columns: u32,
    pub card_width: i32,
    pub thumb_width: i32,
    pub thumb_height: i32,
}

/// Compute GridView column count and card/thumbnail dimensions for `size`.
pub fn compute_grid_layout(
    size: CardSize,
    pane_width: i32,
    pane_height: i32,
) -> GridLayout {
    let Some(divisor) = size.thumb_divisor() else {
        return match size {
            CardSize::IconSmall => GridLayout {
                min_columns: 1,
                max_columns: 24,
                card_width: 56,
                thumb_width: 0,
                thumb_height: 0,
            },
            CardSize::IconMedium => GridLayout {
                min_columns: 1,
                max_columns: 12,
                card_width: 110,
                thumb_width: 0,
                thumb_height: 0,
            },
            _ => GridLayout {
                min_columns: 1,
                max_columns: 12,
                card_width: 140,
                thumb_width: 0,
                thumb_height: 0,
            },
        };
    };
    let avail_w = (pane_width - 24).max(116);
    let max_fit = (avail_w / (96 + 20)).max(1) as u32;
    let cols = divisor.min(max_fit).max(1);
    let cell_w = (avail_w / cols as i32).max(96);
    let thumb_w = (cell_w - 40).max(48);
    let thumb_h = if cols == 1 {
        let cap = (pane_height - 110).max(140);
        cap.min((thumb_w * 3 / 4).max(160))
    } else {
        let max_h = (pane_height - 120).max(120);
        (thumb_w * 3 / 4).clamp(64, max_h)
    };
    GridLayout {
        min_columns: cols,
        max_columns: cols,
        card_width: (cell_w - 20).max(76),
        thumb_width: thumb_w,
        thumb_height: thumb_h,
    }
}

/// Compute thumbnail dimensions for detail list rows.
pub fn compute_list_thumb_size(
    size: CardSize,
    pane_width: i32,
    pane_height: i32,
) -> (i32, i32) {
    let clamped = size.clamp_for_list();
    let Some(divisor) = clamped.thumb_divisor() else {
        return (0, 0);
    };
    let w = ((pane_width - 48) / divisor as i32).max(64);
    let max_h = (pane_height - 120).max(96);
    let h = (w * 3 / 4).clamp(48, max_h);
    (w, h)
}

/// Return the smallest bucket >= `max(w, h) * scale_factor`.
pub fn target_bucket_px(
    logical_w: i32,
    logical_h: i32,
    scale_factor: i32,
) -> i32 {
    let scale = scale_factor.max(1);
    let need = logical_w.max(logical_h).max(1) * scale;
    THUMB_BUCKETS
        .into_iter()
        .find(|&bucket| bucket >= need)
        .unwrap_or(need)
}

/// Return true when a cached image can serve `target_px` without upscaling.
pub fn cache_satisfies(
    cached_px: i32,
    is_original: bool,
    target_px: i32,
) -> bool {
    is_original || cached_px >= target_px
}

pub fn default_list_columns() -> Vec<String> {
    DEFAULT_LIST_COLUMNS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// Keep `"name"` first, trim blanks, and deduplicate column IDs.
pub fn normalize_list_columns(cols: &[String]) -> Vec<String> {
    let mut out = vec!["name".to_string()];
    let mut seen = HashSet::from(["name".to_string()]);
    for raw in cols {
        let id = raw.trim().to_ascii_lowercase();
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        out.push(id);
    }
    out
}

pub fn column_title(id: &str) -> String {
    match id {
        "name" => "名前".to_string(),
        "size" => "サイズ".to_string(),
        "mtime" => "更新日時".to_string(),
        "parentdir" => "場所".to_string(),
        other => other.to_string(),
    }
}

pub const MEDIA_COLUMN_TITLE: &str = "❖";
pub const LIST_COLUMN_WIDTH_MIN: i32 = 40;
pub const LIST_COLUMN_WIDTH_MAX: i32 = 2000;
pub const NAME_AUTO_TEXT_MAX_PX: i32 = 300;
pub const NAME_CLICK_MARGIN_PX: i32 = 24;
pub const OTHER_AUTO_COL_MAX_PX: i32 = 360;
const LIST_CELL_HPAD_PX: i32 = 20;
const LIST_MEDIA_HPAD_PX: i32 = 12;
const LIST_HEADER_EXTRA_PX: i32 = 36;
const LIST_TRASH_CHECK_PX: i32 = 28;

pub fn list_label_max_lines(
    size: CardSize,
    pane_width: i32,
    pane_height: i32,
) -> i32 {
    let clamped = size.clamp_for_list();
    match clamped {
        CardSize::IconSmall => 1,
        CardSize::IconMedium | CardSize::IconLarge => 2,
        _ => {
            let (_, th) =
                compute_list_thumb_size(clamped, pane_width, pane_height);
            (th / 20).clamp(2, 6)
        }
    }
}

pub fn compute_media_column_width(
    size: CardSize,
    pane_width: i32,
    pane_height: i32,
    trash_mode: bool,
) -> i32 {
    let clamped = size.clamp_for_list();
    let media_w = if clamped.is_thumbnail() {
        compute_list_thumb_size(clamped, pane_width, pane_height).0
    } else {
        clamped.list_icon_pixel_size()
    };
    let check_w = if trash_mode { LIST_TRASH_CHECK_PX } else { 0 };
    (LIST_MEDIA_HPAD_PX + check_w + media_w)
        .clamp(LIST_COLUMN_WIDTH_MIN, LIST_COLUMN_WIDTH_MAX)
}

pub fn compute_auto_column_width(
    id: &str,
    header_px: i32,
    max_text_px: i32,
) -> i32 {
    let key = id.trim().to_ascii_lowercase();
    let fixed = column_default_width(&key);
    if fixed > 0 {
        return fixed;
    }
    let header_min =
        (header_px + LIST_HEADER_EXTRA_PX).max(LIST_COLUMN_WIDTH_MIN);
    let content_w = if key == "name" {
        let text_w = max_text_px.clamp(0, NAME_AUTO_TEXT_MAX_PX);
        LIST_CELL_HPAD_PX + text_w + NAME_CLICK_MARGIN_PX
    } else {
        let text_w = max_text_px.clamp(0, OTHER_AUTO_COL_MAX_PX);
        LIST_CELL_HPAD_PX + text_w + 4
    };
    content_w
        .max(header_min)
        .clamp(LIST_COLUMN_WIDTH_MIN, LIST_COLUMN_WIDTH_MAX)
}

pub fn normalize_list_column_width(width: i32) -> Option<i32> {
    if width <= 0 {
        return None;
    }
    Some(width.clamp(LIST_COLUMN_WIDTH_MIN, LIST_COLUMN_WIDTH_MAX))
}

pub fn normalize_list_column_widths(
    widths: &BTreeMap<String, i32>,
) -> BTreeMap<String, i32> {
    let mut out = BTreeMap::new();
    for (raw_id, &raw_w) in widths {
        let id = raw_id.trim().to_ascii_lowercase();
        let Some(w) = normalize_list_column_width(raw_w) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        out.insert(id, w);
    }
    out
}

pub fn resolve_list_column_width(
    id: &str,
    saved: &BTreeMap<String, i32>,
) -> i32 {
    let key = id.trim().to_ascii_lowercase();
    saved
        .get(&key)
        .copied()
        .and_then(normalize_list_column_width)
        .unwrap_or_else(|| column_default_width(&key))
}

pub fn column_default_width(id: &str) -> i32 {
    match id {
        "size" => 90,
        "mtime" => 150,
        _ => -1,
    }
}

fn size_text(item: &Item) -> String {
    item.intrinsic
        .size
        .map(|size| glib::format_size(size.0 as u64).to_string())
        .unwrap_or_default()
}

// A time GLib cannot represent has nothing to show, so the cell stays blank.
fn mtime_text(item: &Item) -> String {
    item.intrinsic
        .mtime
        .and_then(|mtime| glib::DateTime::from_unix_local(mtime.0).ok())
        .and_then(|time| time.format("%Y-%m-%d %H:%M").ok())
        .unwrap_or_default()
        .to_string()
}

/// Format cell text for built-in or custom `TagType` columns.
pub fn format_column_cell(item: &Item, col_id: &str) -> String {
    match col_id {
        "name" => item_title(item),
        "size" => size_text(item),
        "mtime" => mtime_text(item),
        "parentdir" => parentdir(item),
        custom => {
            let wanted = TagType::from(custom);
            let mut vals = Vec::new();
            for tag in item_all_tags(item) {
                if tag.tag_type() != wanted {
                    continue;
                }
                let text = format_tag_label(&tag);
                if !vals.contains(&text) {
                    vals.push(text);
                }
            }
            vals.join(", ")
        }
    }
}

/// Select up to `max` tags for card icon display, prioritizing user tags
/// and filling remaining slots from system/builtin/intrinsic tags.
pub fn card_display_tags(item: &Item, max: usize) -> Vec<TypedTag> {
    if max == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(max);
    let push_tag = |out: &mut Vec<TypedTag>, tag: TypedTag| -> bool {
        if !out.contains(&tag) {
            out.push(tag);
        }
        out.len() >= max
    };
    for entry in &item.tags.entries {
        if is_user_display_tag(entry.origin, &entry.typed_tag)
            && push_tag(&mut out, entry.typed_tag.clone())
        {
            return out;
        }
    }
    for entry in &item.tags.entries {
        if !crate::domain::rank_adjust::is_selector_system_tag_name(
            entry.typed_tag.tag_type().as_str(),
        ) && push_tag(&mut out, entry.typed_tag.clone())
        {
            return out;
        }
    }
    if item.id.is_stored()
        && push_tag(&mut out, TypedTag::new(SType::ItemId, item.id.as_i64()))
    {
        return out;
    }
    for stype in [
        SType::ItemKind,
        SType::Origin,
        SType::Rank,
        SType::Size,
        SType::Mtime,
        SType::Hash,
    ] {
        for tag in item.get_all_labels(&TagType::Base(stype)) {
            if push_tag(&mut out, tag) {
                return out;
            }
        }
    }
    for entry in &item.tags.entries {
        if push_tag(&mut out, entry.typed_tag.clone()) {
            return out;
        }
    }
    out
}
