use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use ttfm::types::SType;
use ttfm::{TagType, TypedTag};

use crate::domain::rank_adjust::is_selector_system_tag_name;
use crate::domain::tags::{
    can_replace_tag, can_untag, definable_tag, format_tag_label,
    is_meta_wildcard_tag,
};

pub const STOWED_BAR_HEIGHT: i32 = 28;
pub const STOWED_DRAWER_MIN_H: i32 = 68;
pub const STOWED_DRAWER_MAX_H: i32 = 420;
pub const STOWED_HANDLE_H: i32 = 6;
pub const TAG_PANEL_MIN_WIDTH: i32 = 124;
pub const TAG_PANEL_MAX_WIDTH: i32 = 320;
pub const TAG_PANEL_DEFAULT_WIDTH: i32 = 180;
pub const TOGGLE_STRIP_WIDTH: i32 = 18;
pub const END_CAP_W: i32 = 13;
pub const CLICK_RELEASE_SLOP_PX: f64 = 6.0;
pub const RESIZE_DRAG_THRESHOLD_PX: f64 = 4.0;
pub const CLOUD_MIN_PX: f64 = 10.5;
pub const CLOUD_MAX_PX: f64 = 18.5;
pub const CLOUD_MID_PX: f64 = 14.0;
pub const COLOR_TAG_NORMAL: &str = "#c9c8cd";
pub const COLOR_TAG_MATCH: &str = "#f2f1f0";
pub const COLOR_TAG_UNMATCH: &str = "#767580";
pub const COLOR_TYPE_NORMAL: &str = "#8e8d98";
pub const COLOR_TYPE_MATCH: &str = "#f2f1f0";
pub const COLOR_TYPE_UNMATCH: &str = "#767580";
pub const FOCUS_NAV_SIDE_GUTTER: i32 = 34;

pub fn focus_nav_gutter(ov_w: i32, nav_visible: bool) -> i32 {
    if nav_visible && ov_w >= 560 {
        FOCUS_NAV_SIDE_GUTTER
    } else {
        0
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FocusTagViewMode {
    LabelList,
    #[default]
    TagList,
    TagCloud,
}

impl FocusTagViewMode {
    pub const ALL: [Self; 3] = [Self::LabelList, Self::TagList, Self::TagCloud];

    pub fn next(self) -> Self {
        match self {
            Self::LabelList => Self::TagList,
            Self::TagList => Self::TagCloud,
            Self::TagCloud => Self::LabelList,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LabelList => "ラベル (リスト)",
            Self::TagList => "タグ (リスト)",
            Self::TagCloud => "Typed Tag Cloud",
        }
    }

    pub fn stack_name(self) -> &'static str {
        match self {
            Self::LabelList => "label_list",
            Self::TagList => "tag_list",
            Self::TagCloud => "tag_cloud",
        }
    }

    pub fn is_list(self) -> bool {
        !matches!(self, Self::TagCloud)
    }

    pub fn is_label_only(self) -> bool {
        matches!(self, Self::LabelList)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FocusTagItem {
    pub tag: TypedTag,
    pub tag_type: String,
    pub label: String,
    pub display_label: String,
    pub editable: bool,
    pub removable: bool,
    pub suffix: Option<String>,
    pub all_targets_have: bool,
}

impl FocusTagItem {
    pub fn from_typed_tag(tag: TypedTag, count: usize, total: usize) -> Self {
        let ty = tag.tag_type();
        let tag_type = ty.to_string();
        let label = tag.label.as_str().to_string();
        let display_label = format_tag_label(&tag);
        let editable = !is_meta_wildcard_tag(&tag) && can_replace_tag(&ty);
        let removable = can_untag(&ty);
        let all_targets_have = total <= 1 || count >= total;
        let suffix =
            (total > 1 && count < total).then(|| format!(" ({count}/{total})"));
        Self {
            tag,
            tag_type,
            label,
            display_label,
            editable,
            removable,
            suffix,
            all_targets_have,
        }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.tag_type, self.label)
    }

    pub fn display_text(&self) -> String {
        format!("{}:{}", self.tag_type, self.display_label)
    }
}

pub fn is_system_tag_type(tag_type: &TagType) -> bool {
    matches!(tag_type, TagType::Base(_))
        || is_selector_system_tag_name(tag_type.as_str())
}

pub fn is_default_stowed_type(tag_type: &str) -> bool {
    let low = tag_type.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    let ty = TagType::from(low.as_str());
    is_system_tag_type(&ty)
        && !matches!(
            ty,
            TagType::Base(
                SType::Mtime
                    | SType::Parentdir
                    | SType::Extension
                    | SType::Size
            )
        )
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StowedOverrides {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

impl StowedOverrides {
    pub fn normalized(added: &[String], removed: &[String]) -> Self {
        let add = normalize_stowed_types(added);
        let mut rem = normalize_stowed_types(removed);
        rem.retain(|x| !add.contains(x));
        Self {
            added: add,
            removed: rem,
        }
    }

    pub fn is_stowed(&self, tag_type: &str) -> bool {
        let low = tag_type.trim().to_ascii_lowercase();
        if self.added.iter().any(|s| s == &low) {
            return true;
        }
        if self.removed.iter().any(|s| s == &low) {
            return false;
        }
        is_default_stowed_type(&low)
    }

    pub fn set_stowed(&mut self, tag_type: &str, stow: bool) {
        let low = tag_type.trim().to_ascii_lowercase();
        if low.is_empty() {
            return;
        }
        self.added.retain(|s| s != &low);
        self.removed.retain(|s| s != &low);
        if stow != is_default_stowed_type(&low) {
            if stow {
                self.added.push(low);
            } else {
                self.removed.push(low);
            }
        }
    }
}

pub fn normalize_stowed_types(types: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in types {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !out.iter().any(|x| x == &trimmed) {
            out.push(trimmed);
        }
    }
    out
}

pub fn clamp_tag_panel_width(width: i32) -> i32 {
    width.clamp(TAG_PANEL_MIN_WIDTH, TAG_PANEL_MAX_WIDTH)
}

pub fn clamp_stowed_drawer_height(height: i32) -> i32 {
    height.clamp(STOWED_DRAWER_MIN_H, STOWED_DRAWER_MAX_H)
}

pub fn cloud_font_size_px(rank: i64, min_rank: i64, max_rank: i64) -> f64 {
    if max_rank <= min_rank {
        return CLOUD_MID_PX;
    }
    let t = ((rank - min_rank) as f64 / (max_rank - min_rank) as f64)
        .clamp(0.0, 1.0);
    CLOUD_MIN_PX + t * (CLOUD_MAX_PX - CLOUD_MIN_PX)
}

pub fn estimate_text_px(text: &str, px_per_ascii: f64) -> i32 {
    let total: f64 = text
        .chars()
        .map(|c| {
            if c.is_ascii() {
                px_per_ascii
            } else {
                px_per_ascii * 1.85
            }
        })
        .sum();
    total.ceil() as i32
}

pub fn compute_adaptive_label_content_width(label_widths: &[i32]) -> i32 {
    if label_widths.is_empty() {
        return TAG_PANEL_DEFAULT_WIDTH - 18;
    }
    let mut widths = label_widths.to_vec();
    widths.sort_unstable();
    if widths.len() == 1 {
        return widths[0];
    }
    if widths.len() == 2 {
        let limit = (widths[0] as f64 * 1.65) as i32;
        return if widths[1] > limit {
            widths[0]
        } else {
            widths[1]
        };
    }
    let median = widths[widths.len() / 2];
    let q75 = widths[(widths.len() - 1) * 3 / 4];
    let cutoff = ((median as f64) * 1.65).max((q75 as f64) * 1.30) as i32;
    widths
        .iter()
        .copied()
        .rev()
        .find(|&w| w <= cutoff)
        .unwrap_or(q75)
}

pub fn compute_adaptive_type_col_width(tags: &[FocusTagItem]) -> i32 {
    let mut seen: Vec<&str> = Vec::new();
    for tag in tags {
        if !seen.contains(&tag.tag_type.as_str()) {
            seen.push(tag.tag_type.as_str());
        }
    }
    if seen.is_empty() {
        return 40;
    }
    let widths: Vec<i32> = seen
        .iter()
        .map(|ty| estimate_text_px(ty, 7.8) + 2)
        .collect();
    let base = compute_adaptive_label_content_width(&widths);
    let normal_max = widths
        .iter()
        .copied()
        .filter(|&w| w <= 72)
        .max()
        .unwrap_or(0);
    base.max(normal_max).clamp(36, 96)
}

pub fn compute_adaptive_panel_width(
    row_natural_widths: &[i32],
    min_w: i32,
    max_w: i32,
) -> i32 {
    if row_natural_widths.is_empty() {
        return TAG_PANEL_DEFAULT_WIDTH.clamp(min_w, max_w);
    }
    (compute_adaptive_label_content_width(row_natural_widths) + 28)
        .clamp(min_w, max_w)
}

fn label_widths_for(tags: &[FocusTagItem]) -> Vec<i32> {
    tags.iter()
        .map(|tag| {
            let base = if tag.tag_type == "file_id" {
                28
            } else {
                estimate_text_px(&tag.display_label, 8.2)
            };
            let suf = tag
                .suffix
                .as_deref()
                .map_or(0, |s| estimate_text_px(s, 6.8) + 6);
            base + suf
        })
        .collect()
}

pub fn compute_tag_panel_width_for_tags(
    main_tags: &[FocusTagItem],
    mode: FocusTagViewMode,
) -> i32 {
    match mode {
        FocusTagViewMode::LabelList => compute_adaptive_panel_width(
            &label_widths_for(main_tags),
            TAG_PANEL_MIN_WIDTH,
            TAG_PANEL_MAX_WIDTH,
        ),
        FocusTagViewMode::TagList => {
            let widths = label_widths_for(main_tags);
            let chosen_label_w = compute_adaptive_label_content_width(&widths);
            let type_col_w = compute_adaptive_type_col_width(main_tags);
            let prefix_w = type_col_w + 22;
            (prefix_w + chosen_label_w + 28)
                .clamp(TAG_PANEL_MIN_WIDTH, TAG_PANEL_MAX_WIDTH)
        }
        FocusTagViewMode::TagCloud => {
            let w = match main_tags.len() {
                0..=4 => 160,
                5..=8 => 200,
                _ => 248,
            };
            w.clamp(TAG_PANEL_MIN_WIDTH, TAG_PANEL_MAX_WIDTH)
        }
    }
}

pub fn resolve_tag_panel_width(
    main_tags: &[FocusTagItem],
    mode: FocusTagViewMode,
    manual_width: Option<i32>,
    max_allowed: i32,
) -> i32 {
    let hi = max_allowed.max(TAG_PANEL_MIN_WIDTH);
    match manual_width {
        Some(w) => w.clamp(TAG_PANEL_MIN_WIDTH, hi),
        None => compute_tag_panel_width_for_tags(main_tags, mode)
            .clamp(TAG_PANEL_MIN_WIDTH, hi),
    }
}

pub fn compute_dragged_panel_width(
    start_width: i32,
    delta_x: f64,
    max_allowed: i32,
) -> i32 {
    (start_width + delta_x.round() as i32)
        .clamp(TAG_PANEL_MIN_WIDTH, max_allowed.max(TAG_PANEL_MIN_WIDTH))
}

pub fn stowed_drawer_height(
    stowed_count: usize,
    mode: FocusTagViewMode,
) -> i32 {
    let header_h = STOWED_BAR_HEIGHT;
    let body_h = if mode.is_list() {
        (stowed_count.max(1) as i32) * 28 + 10
    } else {
        let rows = ((stowed_count.max(1) + 2) / 3) as i32;
        rows * 30 + 14
    };
    (header_h + body_h).clamp(76, 196)
}

pub fn resolve_stowed_drawer_height(
    stowed_count: usize,
    mode: FocusTagViewMode,
    manual_height: Option<i32>,
    max_allowed: i32,
) -> i32 {
    match manual_height {
        Some(h) => {
            h.clamp(STOWED_DRAWER_MIN_H, max_allowed.max(STOWED_DRAWER_MIN_H))
        }
        None => stowed_drawer_height(stowed_count, mode),
    }
}

pub fn compute_dragged_stowed_height(
    start_height: i32,
    delta_y: f64,
    max_allowed: i32,
) -> i32 {
    (start_height - delta_y.round() as i32)
        .clamp(STOWED_DRAWER_MIN_H, max_allowed.max(STOWED_DRAWER_MIN_H))
}

pub fn compute_card_left_x(
    stage_w: i32,
    collapsed_w: i32,
    expanded_w: i32,
    total_w: i32,
    force_collapsed: bool,
    pinned_x: Option<i32>,
) -> i32 {
    if let Some(px) = pinned_x {
        return px.clamp(0, (stage_w - total_w).max(0));
    }
    let ref_w = if force_collapsed {
        collapsed_w
    } else {
        expanded_w
    };
    ((stage_w - ref_w) / 2).max(0)
}

pub fn is_within_click_slop(x: f64, y: f64, w: i32, h: i32) -> bool {
    x >= -CLICK_RELEASE_SLOP_PX
        && y >= -CLICK_RELEASE_SLOP_PX
        && x <= f64::from(w) + CLICK_RELEASE_SLOP_PX
        && y <= f64::from(h) + CLICK_RELEASE_SLOP_PX
}

pub fn is_drag_past_threshold(off_x: f64, off_y: f64) -> bool {
    off_x.hypot(off_y) >= RESIZE_DRAG_THRESHOLD_PX
}

pub fn parse_filter_tokens(filter: &str) -> Vec<String> {
    filter
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn tag_matches_filter(tag: &FocusTagItem, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    let hay = tag.display_text().to_lowercase();
    tokens.iter().all(|tok| hay.contains(tok.as_str()))
}

pub fn is_exact_filter_match(tag: &FocusTagItem, needle: &str) -> bool {
    !needle.is_empty()
        && !needle.chars().any(char::is_whitespace)
        && (tag.display_text().to_lowercase() == needle
            || tag.display_label.to_lowercase() == needle)
}

pub fn compute_filter_match_masks(
    tag_type: &str,
    label: &str,
    tokens: &[String],
) -> (Vec<bool>, Vec<bool>) {
    let full = format!("{tag_type}:{label}");
    let full_chars: Vec<char> = full.chars().collect();
    let ty_len = tag_type.chars().count();
    let lbl_len = label.chars().count();
    let mut full_mask = vec![false; full_chars.len()];
    if !tokens.is_empty() {
        let mut hay_chars: Vec<char> = Vec::new();
        let mut orig_idx: Vec<usize> = Vec::new();
        for (idx, ch) in full_chars.iter().enumerate() {
            for lc in ch.to_lowercase() {
                hay_chars.push(lc);
                orig_idx.push(idx);
            }
        }
        for tok in tokens {
            let tok_chars: Vec<char> = tok.chars().collect();
            if tok_chars.is_empty() || tok_chars.len() > hay_chars.len() {
                continue;
            }
            for i in 0..=(hay_chars.len() - tok_chars.len()) {
                if hay_chars[i..i + tok_chars.len()] == tok_chars[..] {
                    for &orig in &orig_idx[i..i + tok_chars.len()] {
                        full_mask[orig] = true;
                    }
                }
            }
        }
    }
    let ty_mask = full_mask[..ty_len].to_vec();
    let lbl_mask = full_mask[ty_len + 1..ty_len + 1 + lbl_len].to_vec();
    (ty_mask, lbl_mask)
}

fn escape_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn format_highlighted_markup(
    text: &str,
    mask: &[bool],
    matched_fg: &str,
    unmatched_fg: &str,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let is_match = mask.get(i).copied().unwrap_or(false);
        let mut j = i + 1;
        while j < chars.len()
            && mask.get(j).copied().unwrap_or(false) == is_match
        {
            j += 1;
        }
        let seg: String = chars[i..j].iter().collect();
        let esc = escape_markup(&seg);
        let fg = if is_match { matched_fg } else { unmatched_fg };
        out.push_str(&format!("<span foreground='{fg}'>{esc}</span>"));
        i = j;
    }
    out
}

pub fn stowed_types_summary(stowed: &[FocusTagItem]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for tag in stowed {
        if !names.contains(&tag.tag_type.as_str()) {
            names.push(&tag.tag_type);
        }
    }
    if names.is_empty() {
        "なし".to_string()
    } else {
        names.join(" · ")
    }
}

pub fn partition_and_sort_focus_tags(
    tags: &[FocusTagItem],
    stowed_overrides: &StowedOverrides,
    type_rank: impl Fn(&TagType) -> i64,
    tag_rank: impl Fn(&TypedTag) -> Option<i64>,
    filter: &str,
) -> (Vec<FocusTagItem>, Vec<FocusTagItem>) {
    let tokens = parse_filter_tokens(filter);
    let mut type_rank_cache: HashMap<&str, i64> = HashMap::new();
    let mut tag_rank_cache: HashMap<String, i64> = HashMap::new();
    let mut main = Vec::new();
    let mut stowed = Vec::new();
    for tag in tags {
        if !tag_matches_filter(tag, &tokens) {
            continue;
        }
        type_rank_cache
            .entry(tag.tag_type.as_str())
            .or_insert_with(|| type_rank(&tag.tag.tag_type()));
        tag_rank_cache
            .entry(tag.key())
            .or_insert_with(|| tag_rank(&tag.tag).unwrap_or(0));
        if stowed_overrides.is_stowed(&tag.tag_type) {
            stowed.push(tag.clone());
        } else {
            main.push(tag.clone());
        }
    }
    let sort_fn = |a: &FocusTagItem, b: &FocusTagItem| {
        let ra = type_rank_cache
            .get(a.tag_type.as_str())
            .copied()
            .unwrap_or(0);
        let rb = type_rank_cache
            .get(b.tag_type.as_str())
            .copied()
            .unwrap_or(0);
        let ta = tag_rank_cache.get(&a.key()).copied().unwrap_or(0);
        let tb = tag_rank_cache.get(&b.key()).copied().unwrap_or(0);
        rb.cmp(&ra)
            .then_with(|| a.tag_type.cmp(&b.tag_type))
            .then_with(|| tb.cmp(&ta))
            .then_with(|| a.display_label.cmp(&b.display_label))
    };
    main.sort_by(sort_fn);
    stowed.sort_by(sort_fn);
    (main, stowed)
}

pub fn step_focus_tag_selection(
    main: &[FocusTagItem],
    stowed: &[FocusTagItem],
    stowed_expanded: bool,
    current_key: Option<&str>,
    delta: isize,
) -> Option<String> {
    let mut keys: Vec<String> = main.iter().map(FocusTagItem::key).collect();
    if stowed_expanded {
        keys.extend(stowed.iter().map(FocusTagItem::key));
    }
    if keys.is_empty() {
        return None;
    }
    let next_idx =
        match current_key.and_then(|cur| keys.iter().position(|k| k == cur)) {
            Some(pos) => (pos as isize + delta)
                .clamp(0, (keys.len() - 1) as isize)
                as usize,
            None if delta >= 0 => 0,
            None => keys.len() - 1,
        };
    Some(keys[next_idx].clone())
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupBound {
    pub group_idx: usize,
    pub tag_type: TagType,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub fn hit_test_vertical_groups(
    bounds: &[GroupBound],
    content_y: f64,
) -> usize {
    for g in bounds {
        if content_y < g.y + g.h * 0.5 {
            return g.group_idx;
        }
    }
    bounds.len()
}

pub fn hit_test_cloud_groups(
    bounds: &[GroupBound],
    x: f64,
    content_y: f64,
) -> usize {
    let mut best: Option<(f64, usize)> = None;
    for g in bounds {
        let dy = if content_y < g.y {
            g.y - content_y
        } else if content_y > g.y + g.h {
            content_y - (g.y + g.h)
        } else {
            0.0
        };
        let dx = if x < g.x {
            g.x - x
        } else if x > g.x + g.w {
            x - (g.x + g.w)
        } else {
            0.0
        };
        let dist = dy * 4.0 + dx;
        let idx = if x < g.x + g.w * 0.5 {
            g.group_idx
        } else {
            g.group_idx + 1
        };
        if best.is_none_or(|(bd, _)| dist < bd) {
            best = Some((dist, idx));
        }
    }
    best.map(|(_, idx)| idx).unwrap_or(bounds.len())
}

pub fn parse_quick_add(
    input: &str,
    existing: &[FocusTagItem],
) -> Option<TypedTag> {
    let trimmed = input.trim();
    if !trimmed.contains(':') {
        return None;
    }
    let tag = definable_tag(trimmed).ok()?;
    if existing.iter().any(|t| t.tag == tag) {
        return None;
    }
    Some(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::tags::parse_tag;

    fn item(raw: &str) -> FocusTagItem {
        FocusTagItem::from_typed_tag(parse_tag(raw).unwrap(), 1, 1)
    }

    #[test]
    fn adaptive_type_and_label_widths_ignore_long_outliers() {
        assert_eq!(compute_adaptive_type_col_width(&[]), 40);
        let base = vec![
            item("project:selector"),
            item("status:todo"),
            item("priority:high"),
            item("parentdir:/home/sen/selector"),
            item("extension:md"),
            item("size:4.2KB"),
        ];
        let base_ty = compute_adaptive_type_col_width(&base);
        assert!((68..=80).contains(&base_ty));
        let mut with_long_ty = base.clone();
        with_long_ty.push(item("extremely_long_custom_namespace_id:selector"));
        assert_eq!(compute_adaptive_type_col_width(&with_long_ty), base_ty);
        assert_eq!(
            compute_tag_panel_width_for_tags(
                &with_long_ty,
                FocusTagViewMode::TagList
            ),
            compute_tag_panel_width_for_tags(&base, FocusTagViewMode::TagList)
        );
        let single = vec![item("extremely_long_custom_namespace_id:x")];
        assert!(compute_adaptive_type_col_width(&single) <= 96);

        let with_label_outlier = vec![
            item("status:in-progress-1"),
            item("origin:priority-high"),
            item("parent:selector-main"),
            item("review:approved-team"),
            item("mtime:2026-12-30-very-long-outlier-text"),
            item("note:extra-long-outlier-description-text"),
        ];
        let w_tag = compute_tag_panel_width_for_tags(
            &with_label_outlier,
            FocusTagViewMode::TagList,
        );
        let w_lbl = compute_tag_panel_width_for_tags(
            &with_label_outlier,
            FocusTagViewMode::LabelList,
        );
        let ty_w = compute_adaptive_type_col_width(&with_label_outlier);
        assert_eq!(w_tag - (ty_w + 22), w_lbl);

        let stowed_types = vec![
            item("name:README.md"),
            item("path:/tmp/README.md"),
            item("filename:README.md"),
        ];
        let stowed_ty_w = compute_adaptive_type_col_width(&stowed_types);
        assert!(stowed_ty_w >= 64, "filename must fit: {stowed_ty_w}");
        let mut stowed_with_outlier = stowed_types;
        stowed_with_outlier.push(item("extremely_long_custom_namespace_id:x"));
        assert_eq!(
            compute_adaptive_type_col_width(&stowed_with_outlier),
            stowed_ty_w
        );
    }

    #[test]
    fn focus_nav_gutter_and_auto_width_clamp_properly() {
        assert_eq!(focus_nav_gutter(800, true), FOCUS_NAV_SIDE_GUTTER);
        assert_eq!(focus_nav_gutter(800, false), 0);
        assert_eq!(focus_nav_gutter(500, true), 0);
        let many = vec![
            item("a:1"),
            item("b:2"),
            item("c:3"),
            item("d:4"),
            item("e:5"),
            item("f:6"),
            item("g:7"),
            item("h:8"),
            item("i:9"),
        ];
        assert_eq!(
            resolve_tag_panel_width(
                &many,
                FocusTagViewMode::TagCloud,
                None,
                160
            ),
            160
        );
        assert_eq!(
            resolve_tag_panel_width(
                &many,
                FocusTagViewMode::TagCloud,
                None,
                80
            ),
            TAG_PANEL_MIN_WIDTH
        );
    }

    #[test]
    fn card_left_x_and_resize_helpers_clamp_correctly() {
        // Expanded and user-collapsed share the same centered expanded left x.
        assert_eq!(compute_card_left_x(1200, 500, 700, 700, false, None), 250);
        assert_eq!(compute_card_left_x(1200, 500, 700, 500, false, None), 250);
        // Force-collapsed centers the collapsed width.
        assert_eq!(compute_card_left_x(600, 500, 700, 500, true, None), 50);
        // Active resize drag pins left x and clamps only on right overflow.
        assert_eq!(
            compute_card_left_x(1200, 500, 800, 800, false, Some(250)),
            250
        );
        assert_eq!(
            compute_card_left_x(900, 500, 700, 700, false, Some(250)),
            200
        );
        assert_eq!(
            resolve_tag_panel_width(
                &[],
                FocusTagViewMode::TagList,
                Some(50),
                300
            ),
            TAG_PANEL_MIN_WIDTH
        );
        assert_eq!(
            resolve_tag_panel_width(
                &[],
                FocusTagViewMode::TagList,
                Some(400),
                300
            ),
            300
        );
        assert_eq!(compute_dragged_panel_width(180, 40.2, 300), 220);
        assert_eq!(compute_dragged_stowed_height(140, -40.0, 260), 180);
        assert_eq!(
            compute_dragged_stowed_height(140, 200.0, 260),
            STOWED_DRAWER_MIN_H
        );
    }

    #[test]
    fn filter_masks_markup_partition_and_selection_work() {
        let tokens = parse_filter_tokens("proj 設計");
        let (tm, lm) =
            compute_filter_match_masks("Project", "設計メモ", &tokens);
        assert_eq!(tm, vec![true, true, true, true, false, false, false]);
        assert_eq!(lm, vec![true, true, false, false]);
        let markup = format_highlighted_markup(
            "設計<&>",
            &[true, true, false, false, false],
            COLOR_TAG_MATCH,
            COLOR_TAG_UNMATCH,
        );
        assert!(markup.contains(COLOR_TAG_MATCH));
        assert!(markup.contains("&lt;&amp;&gt;"));

        let tags = vec![
            item("name:README.md"),
            item("stem:README"),
            item("is_dir:false"),
            item("extension:md"),
            item("size:100"),
            item("parentdir:/tmp"),
            item("mtime:100"),
            item("selector_rank_boost:1"),
            item("project:alpha"),
            item("project:beta"),
            item("status:todo"),
        ];
        let mut stowed = StowedOverrides::default();
        assert!(!stowed.is_stowed("mtime"));
        assert!(!stowed.is_stowed("parentdir"));
        assert!(!stowed.is_stowed("extension"));
        assert!(!stowed.is_stowed("size"));
        assert!(!stowed.is_stowed("project"));
        assert!(stowed.is_stowed("name"));
        assert!(stowed.is_stowed("stem"));
        assert!(stowed.is_stowed("is_dir"));
        assert!(stowed.is_stowed("itemfile"));
        assert!(stowed.is_stowed("selector_rank_boost"));
        assert!(stowed.is_stowed("selector_future_tag"));

        stowed.set_stowed("project", true);
        assert!(stowed.is_stowed("project"));
        assert_eq!(stowed.added, vec!["project"]);
        stowed.set_stowed("project", false);
        assert!(!stowed.is_stowed("project"));
        assert!(stowed.added.is_empty());

        stowed.set_stowed("stem", false);
        assert!(!stowed.is_stowed("stem"));
        assert_eq!(stowed.removed, vec!["stem"]);
        stowed.set_stowed("stem", true);
        assert!(stowed.is_stowed("stem"));
        assert!(stowed.removed.is_empty());

        let (main, st) = partition_and_sort_focus_tags(
            &tags,
            &stowed,
            |t| match t.as_str() {
                "status" => 12_000,
                "project" => 11_000,
                _ => 10_000,
            },
            |tag| match tag.label.as_str().as_str() {
                "beta" => Some(5_000),
                "alpha" => Some(1_000),
                _ => None,
            },
            "",
        );
        assert_eq!(main[0].key(), "status:todo");
        assert_eq!(main[1].key(), "project:beta");
        assert_eq!(main[2].key(), "project:alpha");
        assert!(main.iter().any(|t| t.tag_type == "mtime"));
        assert!(main.iter().any(|t| t.tag_type == "parentdir"));
        assert!(main.iter().any(|t| t.tag_type == "extension"));
        assert!(main.iter().any(|t| t.tag_type == "size"));
        assert!(st.iter().any(|t| t.tag_type == "name"));
        assert!(st.iter().any(|t| t.tag_type == "stem"));
        assert!(st.iter().any(|t| t.tag_type == "is_dir"));
        assert!(st.iter().any(|t| t.tag_type == "selector_rank_boost"));

        let small_tags = vec![
            item("name:README.md"),
            item("project:selector"),
            item("status:todo"),
        ];
        let (main, st) = partition_and_sort_focus_tags(
            &small_tags,
            &StowedOverrides::default(),
            |t| match t.as_str() {
                "status" => 12_000,
                "project" => 11_000,
                _ => 10_000,
            },
            |_| None,
            "",
        );
        assert_eq!(main[0].key(), "status:todo");
        assert_eq!(main[1].key(), "project:selector");
        assert_eq!(st[0].key(), "name:README.md");
        assert_eq!(stowed_types_summary(&st), "name");

        assert_eq!(
            step_focus_tag_selection(&main, &st, false, None, 1).as_deref(),
            Some("status:todo")
        );
        assert_eq!(
            step_focus_tag_selection(
                &main,
                &st,
                false,
                Some("project:selector"),
                1
            )
            .as_deref(),
            Some("project:selector")
        );
        assert_eq!(
            step_focus_tag_selection(
                &main,
                &st,
                true,
                Some("project:selector"),
                1
            )
            .as_deref(),
            Some("name:README.md")
        );
        assert_eq!(
            step_focus_tag_selection(&main, &st, true, None, -1).as_deref(),
            Some("name:README.md")
        );
    }

    #[test]
    fn hit_tests_and_quick_add_validate_inputs() {
        let g =
            |idx: usize, ty: &str, x: f64, y: f64, w: f64, h: f64| GroupBound {
                group_idx: idx,
                tag_type: TagType::from(ty),
                x,
                y,
                w,
                h,
            };
        let v = vec![
            g(0, "a", 0.0, 0.0, 100.0, 20.0),
            g(1, "b", 0.0, 24.0, 100.0, 20.0),
        ];
        assert_eq!(hit_test_vertical_groups(&v, 5.0), 0);
        assert_eq!(hit_test_vertical_groups(&v, 25.0), 1);
        assert_eq!(hit_test_vertical_groups(&v, 60.0), 2);

        let c = vec![
            g(0, "a", 0.0, 0.0, 60.0, 24.0),
            g(1, "b", 66.0, 0.0, 60.0, 24.0),
        ];
        assert_eq!(hit_test_cloud_groups(&c, 10.0, 10.0), 0);
        assert_eq!(hit_test_cloud_groups(&c, 50.0, 10.0), 1);
        assert_eq!(hit_test_cloud_groups(&c, 120.0, 10.0), 2);

        let existing = vec![item("project:selector")];
        assert!(parse_quick_add("project:selector", &existing).is_none());
        assert!(parse_quick_add("size:10", &existing).is_none());
        assert!(parse_quick_add("plain", &existing).is_none());
        assert_eq!(
            parse_quick_add("topic:ui", &existing),
            Some(parse_tag("topic:ui").unwrap())
        );
    }
}
