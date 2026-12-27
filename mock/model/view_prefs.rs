use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use relm4::gtk::glib;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use ttfm::types::SType;
use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};
use unicode_segmentation::UnicodeSegmentation;

use super::favorites::FavoriteIcon;
use super::tags::{
    format_tag_label, is_dir, item_all_tags, item_title, parentdir,
};
use super::thumbnail::{thumb_source_for, ThumbSource};

pub const DEFAULT_LIST_COLUMNS: [&str; 4] =
    ["name", "size", "mtime", "parentdir"];

pub const THUMB_BUCKETS: [i32; 8] = [128, 256, 384, 512, 768, 1024, 1536, 2048];
pub const THUMB_TEXT_FONT_SIZE_DEFAULT: u16 = 12;
pub const THUMB_TEXT_FONT_SIZE_MIN: u16 = 6;
pub const THUMB_TEXT_FONT_SIZE_MAX: u16 = 24;

pub fn clamp_thumb_text_font_size(size: u16) -> u16 {
    size.clamp(THUMB_TEXT_FONT_SIZE_MIN, THUMB_TEXT_FONT_SIZE_MAX)
}

pub fn step_thumb_text_font_size(current: u16, delta: i16) -> u16 {
    (current as i16 + delta).clamp(
        THUMB_TEXT_FONT_SIZE_MIN as i16,
        THUMB_TEXT_FONT_SIZE_MAX as i16,
    ) as u16
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CardSize {
    IconSmall,
    IconMedium,
    #[default]
    IconLarge,
    Thumb6,
    Thumb5,
    Thumb4,
    Thumb3,
    Thumb2,
    Thumb1,
}

impl CardSize {
    pub const GRID_ALL: [Self; 9] = [
        Self::IconSmall,
        Self::IconMedium,
        Self::IconLarge,
        Self::Thumb6,
        Self::Thumb5,
        Self::Thumb4,
        Self::Thumb3,
        Self::Thumb2,
        Self::Thumb1,
    ];

    pub const LIST_ALL: [Self; 8] = [
        Self::IconSmall,
        Self::IconMedium,
        Self::IconLarge,
        Self::Thumb6,
        Self::Thumb5,
        Self::Thumb4,
        Self::Thumb3,
        Self::Thumb2,
    ];

    pub fn slider_index(self) -> usize {
        Self::GRID_ALL.iter().position(|&s| s == self).unwrap_or(2)
    }

    pub fn from_grid_index(index: usize) -> Self {
        Self::GRID_ALL
            .get(index.min(Self::GRID_ALL.len() - 1))
            .copied()
            .unwrap_or_default()
    }

    pub fn from_list_index(index: usize) -> Self {
        Self::LIST_ALL
            .get(index.min(Self::LIST_ALL.len() - 1))
            .copied()
            .unwrap_or_default()
    }

    pub fn clamp_for_list(self) -> Self {
        if self > Self::Thumb2 {
            Self::Thumb2
        } else {
            self
        }
    }

    pub fn step(self, list_view: bool, delta: i32) -> Self {
        let base = if list_view {
            self.clamp_for_list()
        } else {
            self
        };
        let list = if list_view {
            &Self::LIST_ALL[..]
        } else {
            &Self::GRID_ALL[..]
        };
        let cur = base.slider_index().min(list.len() - 1) as isize;
        let next = (cur + delta as isize).clamp(0, (list.len() - 1) as isize);
        list[next as usize]
    }

    pub fn is_thumbnail(self) -> bool {
        self >= Self::Thumb6
    }

    pub fn thumb_divisor(self) -> Option<u32> {
        match self {
            Self::Thumb6 => Some(6),
            Self::Thumb5 => Some(5),
            Self::Thumb4 => Some(4),
            Self::Thumb3 => Some(3),
            Self::Thumb2 => Some(2),
            Self::Thumb1 => Some(1),
            Self::IconSmall | Self::IconMedium | Self::IconLarge => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::IconSmall => "アイコン 小",
            Self::IconMedium => "アイコン 中",
            Self::IconLarge => "アイコン 大",
            Self::Thumb6 => "サムネ 1/6",
            Self::Thumb5 => "サムネ 1/5",
            Self::Thumb4 => "サムネ 1/4",
            Self::Thumb3 => "サムネ 1/3",
            Self::Thumb2 => "サムネ 1/2",
            Self::Thumb1 => "サムネ 1/1",
        }
    }

    pub fn compact_label(self) -> &'static str {
        match self {
            Self::IconSmall => "小",
            Self::IconMedium => "中",
            Self::IconLarge => "大",
            Self::Thumb6 => "1/6",
            Self::Thumb5 => "1/5",
            Self::Thumb4 => "1/4",
            Self::Thumb3 => "1/3",
            Self::Thumb2 => "1/2",
            Self::Thumb1 => "1/1",
        }
    }

    pub fn kind_icon_name(self) -> &'static str {
        if self.is_thumbnail() {
            "folder-pictures-symbolic"
        } else {
            "user-home-symbolic"
        }
    }

    pub fn max_card_tags(self) -> usize {
        match self {
            Self::IconSmall => 0,
            Self::IconMedium => 2,
            Self::IconLarge | _ => 4,
        }
    }

    pub fn icon_pixel_size(self) -> i32 {
        match self {
            Self::IconSmall => 24,
            Self::IconMedium => 32,
            _ => 40,
        }
    }

    pub fn list_icon_pixel_size(self) -> i32 {
        match self {
            Self::IconSmall => 16,
            Self::IconMedium => 24,
            _ => 32,
        }
    }

    pub fn card_css_class(self) -> &'static str {
        match self {
            Self::IconSmall => "item-card-icon-small",
            Self::IconMedium => "item-card-icon-medium",
            Self::IconLarge => "item-card-icon-large",
            _ => "item-card-thumb",
        }
    }
}

/// Transition view mode (`grid` <-> `list`) and `CardSize` continuously.
///
/// Wheel down (`wheel_delta < 0`) shrinks in grid until `IconSmall`, then
/// flips into list `IconSmall` and grows toward list `Thumb2` (inverted wheel
/// direction relative to grid size growth).
pub fn step_view_and_size(
    list_view: bool,
    grid_size: CardSize,
    list_size: CardSize,
    wheel_delta: i32,
) -> Option<(bool, CardSize)> {
    if wheel_delta == 0 {
        return None;
    }
    if !list_view {
        if wheel_delta < 0 && grid_size == CardSize::IconSmall {
            return Some((true, CardSize::IconSmall));
        }
        let next = grid_size.step(false, wheel_delta);
        return (next != grid_size).then_some((false, next));
    }
    let cur = list_size.clamp_for_list();
    if wheel_delta > 0 && cur == CardSize::IconSmall {
        return Some((false, CardSize::IconSmall));
    }
    let next = cur.step(true, -wheel_delta);
    (next != cur).then_some((true, next))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ItemIconMode {
    #[default]
    Default,
    Top,
    ByType(String),
}

impl ItemIconMode {
    pub fn as_key(&self) -> String {
        match self.normalized() {
            Self::Default => "default".to_string(),
            Self::Top => "top".to_string(),
            Self::ByType(name) => format!("type:{name}"),
        }
    }

    pub fn from_key(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("top") {
            return Self::Top;
        }
        if let Some((prefix, rest)) = trimmed.split_once(':') {
            if prefix.eq_ignore_ascii_case("type") {
                return Self::ByType(rest.to_string()).normalized();
            }
        }
        Self::Default
    }

    pub fn normalized(&self) -> Self {
        match self {
            Self::Default => Self::Default,
            Self::Top => Self::Top,
            Self::ByType(name) => {
                let clean = name.trim().to_ascii_lowercase();
                if clean.is_empty() || clean == "null" {
                    Self::Default
                } else {
                    Self::ByType(clean)
                }
            }
        }
    }

    pub fn menu_label(&self) -> String {
        match self.normalized() {
            Self::Default => "デフォルト".to_string(),
            Self::Top => "top (rank最上位)".to_string(),
            Self::ByType(name) => name,
        }
    }
}

impl Serialize for ItemIconMode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.as_key())
    }
}

impl<'de> Deserialize<'de> for ItemIconMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_key(&raw))
    }
}

/// Ordered list of icon-mode choices matching right-pane Type order:
/// `デフォルト`, `top (rank最上位)`, `name`, custom user Types (asc), then
/// remaining system Types (asc).
pub fn item_icon_mode_choices(all_type_names: &[String]) -> Vec<ItemIconMode> {
    let mut seen = HashSet::from(["name".to_string()]);
    let mut custom = Vec::new();
    let mut system = Vec::new();
    for raw in all_type_names {
        let clean = raw.trim().to_ascii_lowercase();
        if clean.is_empty() || clean == "null" || !seen.insert(clean.clone()) {
            continue;
        }
        if matches!(TagType::from(clean.as_str()), TagType::Custom(_))
            && !super::rank_adjust::is_selector_system_tag_name(&clean)
        {
            custom.push(clean);
        } else {
            system.push(clean);
        }
    }
    custom.sort();
    system.sort();
    let mut out = vec![
        ItemIconMode::Default,
        ItemIconMode::Top,
        ItemIconMode::ByType("name".to_string()),
    ];
    for name in custom.into_iter().chain(system) {
        out.push(ItemIconMode::ByType(name));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DefaultItemKind {
    Folder,
    File,
    Item,
    Tag,
    Type,
}

impl DefaultItemKind {
    pub fn for_item(item: &Item) -> Self {
        match item.item_kind {
            ItemKind::File if is_dir(item) => Self::Folder,
            ItemKind::File | ItemKind::Volatile => Self::File,
            ItemKind::Item => Self::Item,
            ItemKind::Tag => Self::Tag,
            ItemKind::Type => Self::Type,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::File => "file",
            Self::Item => "item",
            Self::Tag => "tag",
            Self::Type => "type",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "folder" => Some(Self::Folder),
            "file" => Some(Self::File),
            "item" => Some(Self::Item),
            "tag" => Some(Self::Tag),
            "type" => Some(Self::Type),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Folder => "フォルダ",
            Self::File => "ファイル",
            Self::Item => "アイテム",
            Self::Tag => "タグ",
            Self::Type => "タイプ",
        }
    }

    pub fn builtin_icon_name(self) -> &'static str {
        match self {
            Self::Folder => "folder-symbolic",
            Self::File => "text-x-generic-symbolic",
            Self::Item => "ttfm-item-symbolic",
            Self::Tag => "starred-symbolic",
            Self::Type => "preferences-system-symbolic",
        }
    }
}

pub fn first_icon_grapheme(raw: &str) -> Option<String> {
    raw.trim().graphemes(true).next().map(str::to_string)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefaultItemIcon {
    Theme(String),
    Symbol(String),
}

impl DefaultItemIcon {
    pub fn as_key(&self) -> String {
        match self {
            Self::Theme(name) => format!("theme:{name}"),
            Self::Symbol(sym) => format!("symbol:{sym}"),
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if let Some(name) = trimmed.strip_prefix("theme:") {
            let clean = name.trim();
            return (!clean.is_empty()).then(|| Self::Theme(clean.to_string()));
        }
        if let Some(sym) = trimmed.strip_prefix("symbol:") {
            return first_icon_grapheme(sym).map(Self::Symbol);
        }
        None
    }
}

impl Serialize for DefaultItemIcon {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.as_key())
    }
}

impl<'de> Deserialize<'de> for DefaultItemIcon {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::from_key(&raw)
            .ok_or_else(|| de::Error::custom("invalid default item icon"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbItemKind {
    Image,
    Text,
    Folder,
}

impl ThumbItemKind {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Image, Self::Text, Self::Folder];

    pub fn from_source(source: &ThumbSource) -> Option<Self> {
        match source {
            ThumbSource::Image { .. } => Some(Self::Image),
            ThumbSource::TextFile { .. } => Some(Self::Text),
            ThumbSource::Directory { .. } => Some(Self::Folder),
            ThumbSource::None => None,
        }
    }

    pub fn for_item(item: &Item) -> Option<Self> {
        Self::from_source(&thumb_source_for(item))
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Text => "text",
            Self::Folder => "folder",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "画像",
            Self::Text => "テキスト",
            Self::Folder => "フォルダ",
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ThumbDisplayMode {
    #[default]
    Thumbnail,
    Icon,
}

impl ThumbDisplayMode {
    pub const ALL: [Self; 2] = [Self::Thumbnail, Self::Icon];

    pub fn key(self) -> &'static str {
        match self {
            Self::Thumbnail => "thumbnail",
            Self::Icon => "icon",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Thumbnail => "サムネイル",
            Self::Icon => "アイコン",
        }
    }
}

pub fn thumb_display_mode_in(
    modes: &BTreeMap<String, ThumbDisplayMode>,
    kind: ThumbItemKind,
) -> ThumbDisplayMode {
    modes.get(kind.key()).copied().unwrap_or_default()
}

pub fn thumb_display_mode_for(
    modes: &BTreeMap<String, ThumbDisplayMode>,
    item: &Item,
) -> ThumbDisplayMode {
    ThumbItemKind::for_item(item).map_or(ThumbDisplayMode::Thumbnail, |k| {
        thumb_display_mode_in(modes, k)
    })
}

pub fn resolve_default_item_icon(
    icons: &BTreeMap<String, DefaultItemIcon>,
    kind: DefaultItemKind,
    has_icon: impl Fn(&str) -> bool,
) -> FavoriteIcon {
    match icons.get(kind.key()) {
        Some(DefaultItemIcon::Theme(name)) if has_icon(name) => {
            FavoriteIcon::Theme(name.clone())
        }
        Some(DefaultItemIcon::Symbol(sym)) => FavoriteIcon::Symbol(sym.clone()),
        _ => FavoriteIcon::Theme(kind.builtin_icon_name().to_string()),
    }
}

pub fn resolve_default_item_symbol(
    icons: &BTreeMap<String, DefaultItemIcon>,
    kind: DefaultItemKind,
) -> Option<&str> {
    match icons.get(kind.key())? {
        DefaultItemIcon::Symbol(sym) => Some(sym.as_str()),
        DefaultItemIcon::Theme(_) => None,
    }
}

fn is_user_display_tag(origin: Origin, tag: &TypedTag) -> bool {
    origin == Origin::User
        && matches!(tag.tag_type(), TagType::Custom(_))
        && !super::rank_adjust::is_selector_system_tag_name(
            tag.tag_type().as_str(),
        )
}

/// Select the tag whose icon represents `item` under `mode`, or `None` for
/// default item-kind icon fallback.
pub fn select_icon_tag(
    item: &Item,
    mode: &ItemIconMode,
    rank_of: impl Fn(&TypedTag) -> Option<i64>,
) -> Option<TypedTag> {
    let mode = mode.normalized();
    let wanted_type = match &mode {
        ItemIconMode::Default => return None,
        ItemIconMode::Top => None,
        ItemIconMode::ByType(name) => Some(TagType::from(name.as_str())),
    };
    let mut candidates: Vec<(TypedTag, bool, usize)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for entry in &item.tags.entries {
        if let Some(target) = &wanted_type {
            if entry.typed_tag.tag_type() != *target {
                continue;
            }
        }
        if seen.insert(entry.typed_tag.to_string()) {
            let idx = candidates.len();
            candidates.push((
                entry.typed_tag.clone(),
                is_user_display_tag(entry.origin, &entry.typed_tag),
                idx,
            ));
        }
    }
    if let Some(target) = &wanted_type {
        for tag in item_all_tags(item) {
            if tag.tag_type() == *target && seen.insert(tag.to_string()) {
                let idx = candidates.len();
                candidates.push((tag, false, idx));
            }
        }
    }
    candidates
        .into_iter()
        .max_by_key(|(tag, is_user, idx)| {
            let rank = rank_of(tag).unwrap_or(i64::MIN);
            (rank, *is_user, Reverse(*idx))
        })
        .map(|(tag, _, _)| tag)
}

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

pub const LIST_COLUMN_WIDTH_MIN: i32 = 40;
pub const LIST_COLUMN_WIDTH_MAX: i32 = 2000;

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
        if !super::rank_adjust::is_selector_system_tag_name(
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

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;
    use ttfm::ItemKind;

    use super::*;

    use super::{
        cache_satisfies, card_display_tags, column_default_width, column_title,
        compute_grid_layout, compute_list_thumb_size, default_list_columns,
        first_icon_grapheme, format_column_cell, item_icon_mode_choices,
        normalize_list_columns, resolve_default_item_icon,
        resolve_default_item_symbol, select_icon_tag, step_view_and_size,
        target_bucket_px, CardSize, DefaultItemIcon, DefaultItemKind,
        ItemIconMode,
    };

    #[test]
    fn card_size_indices_clamping_and_metadata() {
        assert_eq!(CardSize::GRID_ALL.len(), 9);
        assert_eq!(CardSize::LIST_ALL.len(), 8);
        assert_eq!(CardSize::default(), CardSize::IconLarge);
        for (idx, size) in CardSize::GRID_ALL.iter().enumerate() {
            assert_eq!(size.slider_index(), idx);
            assert_eq!(CardSize::from_grid_index(idx), *size);
        }
        assert_eq!(CardSize::from_grid_index(99), CardSize::Thumb1);
        assert_eq!(CardSize::from_list_index(99), CardSize::Thumb2);
        assert_eq!(CardSize::Thumb1.clamp_for_list(), CardSize::Thumb2);
        assert_eq!(CardSize::Thumb2.clamp_for_list(), CardSize::Thumb2);
        assert_eq!(CardSize::Thumb3.clamp_for_list(), CardSize::Thumb3);
        assert_eq!(CardSize::IconLarge.clamp_for_list(), CardSize::IconLarge);

        assert_eq!(CardSize::IconSmall.max_card_tags(), 0);
        assert_eq!(CardSize::IconMedium.max_card_tags(), 2);
        assert_eq!(CardSize::IconLarge.max_card_tags(), 4);
        assert_eq!(CardSize::Thumb4.max_card_tags(), 4);
        assert!(!CardSize::IconLarge.is_thumbnail());
        assert!(CardSize::Thumb6.is_thumbnail());

        assert_eq!(CardSize::IconSmall.step(false, -1), CardSize::IconSmall);
        assert_eq!(CardSize::IconSmall.step(false, 1), CardSize::IconMedium);
        assert_eq!(CardSize::IconLarge.step(false, 1), CardSize::Thumb6);
        assert_eq!(CardSize::Thumb1.step(false, 1), CardSize::Thumb1);
        assert_eq!(CardSize::Thumb2.step(false, -1), CardSize::Thumb3);
        assert_eq!(CardSize::Thumb4.step(false, 0), CardSize::Thumb4);

        assert_eq!(CardSize::IconSmall.step(true, -1), CardSize::IconSmall);
        assert_eq!(CardSize::Thumb4.step(true, 1), CardSize::Thumb3);
        assert_eq!(CardSize::Thumb3.step(true, 1), CardSize::Thumb2);
        assert_eq!(CardSize::Thumb2.step(true, 1), CardSize::Thumb2);
        assert_eq!(CardSize::Thumb1.step(true, -1), CardSize::Thumb3);
        assert_eq!(CardSize::Thumb1.step(true, 0), CardSize::Thumb2);

        assert_eq!(CardSize::IconSmall.compact_label(), "小");
        assert_eq!(CardSize::IconSmall.kind_icon_name(), "user-home-symbolic");
        assert_eq!(CardSize::IconMedium.compact_label(), "中");
        assert_eq!(CardSize::IconMedium.kind_icon_name(), "user-home-symbolic");
        assert_eq!(CardSize::IconLarge.compact_label(), "大");
        assert_eq!(CardSize::IconLarge.kind_icon_name(), "user-home-symbolic");
        assert_eq!(CardSize::Thumb6.compact_label(), "1/6");
        assert_eq!(
            CardSize::Thumb6.kind_icon_name(),
            "folder-pictures-symbolic"
        );
        assert_eq!(CardSize::Thumb1.compact_label(), "1/1");
        assert_eq!(
            CardSize::Thumb1.kind_icon_name(),
            "folder-pictures-symbolic"
        );
    }

    #[test]
    fn compute_grid_and_list_layouts_follow_plan_b() {
        let icon_s = compute_grid_layout(CardSize::IconSmall, 850, 600);
        let icon_l = compute_grid_layout(CardSize::IconLarge, 850, 600);
        assert_eq!(icon_s.min_columns, 1);
        assert_eq!(icon_s.max_columns, 24);
        assert_eq!(icon_s.card_width, 56);
        assert_eq!(icon_l.card_width, 140);

        let thumb3 = compute_grid_layout(CardSize::Thumb3, 900, 620);
        assert_eq!(thumb3.min_columns, 3);
        assert_eq!(thumb3.max_columns, 3);
        assert!(thumb3.thumb_width > 200);
        assert!(thumb3.thumb_height > 140);

        let narrow = compute_grid_layout(CardSize::Thumb6, 300, 500);
        assert!(narrow.max_columns < 6);
        assert!(narrow.card_width >= 96);

        let thumb1_wide = compute_grid_layout(CardSize::Thumb1, 1600, 400);
        assert_eq!(thumb1_wide.min_columns, 1);
        assert!(thumb1_wide.thumb_height <= 290);

        assert_eq!(
            compute_list_thumb_size(CardSize::IconLarge, 900, 600),
            (0, 0)
        );
        let (lw, lh) = compute_list_thumb_size(CardSize::Thumb1, 900, 600);
        assert_eq!(
            (lw, lh),
            compute_list_thumb_size(CardSize::Thumb2, 900, 600)
        );
        assert!(lw >= 200 && lh >= 140);

        let (w6, h6) = compute_list_thumb_size(CardSize::Thumb6, 1600, 800);
        let (w5, h5) = compute_list_thumb_size(CardSize::Thumb5, 1600, 800);
        let (w4, h4) = compute_list_thumb_size(CardSize::Thumb4, 1600, 800);
        let (w3, h3) = compute_list_thumb_size(CardSize::Thumb3, 1600, 800);
        let (w2, h2) = compute_list_thumb_size(CardSize::Thumb2, 1600, 800);
        assert!(w6 < w5 && w5 < w4 && w4 < w3 && w3 < w2);
        assert!(h6 < h5 && h5 < h4 && h4 < h3 && h3 < h2);
        assert_eq!(
            (w2, h2),
            compute_list_thumb_size(CardSize::Thumb1, 1600, 800)
        );
    }

    #[test]
    fn step_view_and_size_transitions_continuously_and_inverts_in_list() {
        assert_eq!(
            step_view_and_size(false, CardSize::Thumb1, CardSize::IconLarge, 1),
            None
        );
        assert_eq!(
            step_view_and_size(
                false,
                CardSize::IconMedium,
                CardSize::IconLarge,
                -1
            ),
            Some((false, CardSize::IconSmall))
        );
        assert_eq!(
            step_view_and_size(
                false,
                CardSize::IconSmall,
                CardSize::Thumb3,
                -1
            ),
            Some((true, CardSize::IconSmall))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::IconSmall, -1),
            Some((true, CardSize::IconMedium))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb4, -1),
            Some((true, CardSize::Thumb3))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb3, -1),
            Some((true, CardSize::Thumb2))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb2, -1),
            None
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb2, 1),
            Some((true, CardSize::Thumb3))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb3, 1),
            Some((true, CardSize::Thumb4))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::IconMedium, 1),
            Some((true, CardSize::IconSmall))
        );
        assert_eq!(
            step_view_and_size(true, CardSize::Thumb1, CardSize::IconSmall, 1),
            Some((false, CardSize::IconSmall))
        );
        assert_eq!(
            step_view_and_size(false, CardSize::Thumb3, CardSize::Thumb4, 0),
            None
        );
    }

    #[test]
    fn item_icon_mode_roundtrip_choices_and_tag_selection() {
        assert_eq!(ItemIconMode::default(), ItemIconMode::Default);
        assert_eq!(ItemIconMode::Default.as_key(), "default");
        assert_eq!(ItemIconMode::Top.as_key(), "top");
        assert_eq!(
            ItemIconMode::ByType("status".into()).as_key(),
            "type:status"
        );
        assert_eq!(ItemIconMode::from_key("default"), ItemIconMode::Default);
        assert_eq!(ItemIconMode::from_key("top"), ItemIconMode::Top);
        assert_eq!(
            ItemIconMode::from_key("type: Status "),
            ItemIconMode::ByType("status".into())
        );
        assert_eq!(ItemIconMode::from_key("type:"), ItemIconMode::Default);
        assert_eq!(ItemIconMode::from_key("unknown"), ItemIconMode::Default);
        assert_eq!(ItemIconMode::Default.menu_label(), "デフォルト");
        assert_eq!(ItemIconMode::Top.menu_label(), "top (rank最上位)");
        assert_eq!(
            ItemIconMode::ByType("status".into()).menu_label(),
            "status"
        );

        let choices = item_icon_mode_choices(&[
            "removed_file".into(),
            "status".into(),
            "name".into(),
            "extension".into(),
            "project".into(),
            "album".into(),
            "null".into(),
            "Status".into(),
        ]);
        assert_eq!(
            choices,
            vec![
                ItemIconMode::Default,
                ItemIconMode::Top,
                ItemIconMode::ByType("name".into()),
                ItemIconMode::ByType("album".into()),
                ItemIconMode::ByType("project".into()),
                ItemIconMode::ByType("status".into()),
                ItemIconMode::ByType("extension".into()),
                ItemIconMode::ByType("removed_file".into()),
            ]
        );

        let empty = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        assert_eq!(
            select_icon_tag(&empty, &ItemIconMode::Default, |_| None),
            None
        );
        assert_eq!(select_icon_tag(&empty, &ItemIconMode::Top, |_| None), None);
        assert_eq!(
            select_icon_tag(
                &empty,
                &ItemIconMode::ByType("status".into()),
                |_| None
            ),
            None
        );

        let mut item = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Name, "doc.txt"), Origin::Builtin);
        item.tags.push(TypedTag::new("status", "low"), Origin::User);
        item.tags
            .push(TypedTag::new("status", "high"), Origin::User);
        item.tags
            .push(TypedTag::new("project", "top_proj"), Origin::User);

        assert_eq!(
            select_icon_tag(&item, &ItemIconMode::Default, |_| Some(99)),
            None
        );
        let rank_of = |tag: &TypedTag| -> Option<i64> {
            match tag.to_string().as_str() {
                "status:low" => Some(5),
                "status:high" => Some(20),
                "project:top_proj" => Some(50),
                _ => None,
            }
        };
        assert_eq!(
            select_icon_tag(&item, &ItemIconMode::Top, rank_of),
            Some(TypedTag::new("project", "top_proj"))
        );
        assert_eq!(
            select_icon_tag(
                &item,
                &ItemIconMode::ByType("status".into()),
                rank_of
            ),
            Some(TypedTag::new("status", "high"))
        );
        assert_eq!(
            select_icon_tag(
                &item,
                &ItemIconMode::ByType("name".into()),
                |_| None
            ),
            Some(TypedTag::new(SType::Name, "doc.txt"))
        );
        assert_eq!(
            select_icon_tag(
                &item,
                &ItemIconMode::ByType("item_kind".into()),
                |_| None
            ),
            Some(TypedTag::new(SType::ItemKind, "file"))
        );

        let mut tie_item = Item::new_empty(ItemId::Stored(3), ItemKind::File);
        tie_item
            .tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
        tie_item
            .tags
            .push(TypedTag::new("status", "user_first"), Origin::User);
        assert_eq!(
            select_icon_tag(&tie_item, &ItemIconMode::Top, |_| Some(10)),
            Some(TypedTag::new("status", "user_first"))
        );
    }

    #[test]
    fn default_item_kind_and_icon_roundtrip_and_resolution() {
        let mut dir_item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        dir_item
            .tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        assert_eq!(
            DefaultItemKind::for_item(&dir_item),
            DefaultItemKind::Folder
        );
        assert_eq!(
            DefaultItemKind::for_item(&Item::new_empty(
                ItemId::Stored(11),
                ItemKind::File
            )),
            DefaultItemKind::File
        );
        assert_eq!(
            DefaultItemKind::for_item(&Item::new_empty(
                ItemId::Stored(12),
                ItemKind::Item
            )),
            DefaultItemKind::Item
        );
        assert_eq!(
            DefaultItemKind::for_item(&Item::new_empty(
                ItemId::Stored(13),
                ItemKind::Tag
            )),
            DefaultItemKind::Tag
        );
        assert_eq!(
            DefaultItemKind::for_item(&Item::new_empty(
                ItemId::Stored(14),
                ItemKind::Type
            )),
            DefaultItemKind::Type
        );
        assert_eq!(
            DefaultItemKind::for_item(&Item::new_empty(
                ItemId::Volatile(15),
                ItemKind::Volatile
            )),
            DefaultItemKind::File
        );

        assert_eq!(DefaultItemKind::Folder.key(), "folder");
        assert_eq!(DefaultItemKind::Folder.label(), "フォルダ");
        assert_eq!(
            DefaultItemKind::Folder.builtin_icon_name(),
            "folder-symbolic"
        );
        assert_eq!(
            DefaultItemKind::from_key("file"),
            Some(DefaultItemKind::File)
        );
        assert_eq!(DefaultItemKind::Item.key(), "item");
        assert_eq!(DefaultItemKind::Item.label(), "アイテム");
        assert_eq!(
            DefaultItemKind::Item.builtin_icon_name(),
            "ttfm-item-symbolic"
        );
        assert_eq!(
            DefaultItemKind::File.builtin_icon_name(),
            "text-x-generic-symbolic"
        );
        assert_eq!(
            DefaultItemKind::from_key("item"),
            Some(DefaultItemKind::Item)
        );
        assert_eq!(DefaultItemKind::from_key("note"), None);
        assert_eq!(DefaultItemKind::from_key("unknown"), None);

        assert_eq!(
            DefaultItemIcon::Theme("folder-open-symbolic".into()).as_key(),
            "theme:folder-open-symbolic"
        );
        assert_eq!(DefaultItemIcon::Symbol("📁".into()).as_key(), "symbol:📁");
        assert_eq!(
            DefaultItemIcon::from_key("theme:folder-open-symbolic"),
            Some(DefaultItemIcon::Theme("folder-open-symbolic".into()))
        );
        assert_eq!(
            DefaultItemIcon::from_key("symbol:📁abc"),
            Some(DefaultItemIcon::Symbol("📁".into()))
        );
        assert_eq!(DefaultItemIcon::from_key("theme:"), None);
        assert_eq!(DefaultItemIcon::from_key("bad:x"), None);
        assert_eq!(first_icon_grapheme("  "), None);
        assert_eq!(first_icon_grapheme(" 📄x ").as_deref(), Some("📄"));

        let mut map = BTreeMap::new();
        assert_eq!(
            resolve_default_item_icon(&map, DefaultItemKind::Folder, |_| true),
            FavoriteIcon::Theme("folder-symbolic".into())
        );
        assert_eq!(
            resolve_default_item_symbol(&map, DefaultItemKind::Folder),
            None
        );

        map.insert(
            "folder".into(),
            DefaultItemIcon::Theme("folder-open-symbolic".into()),
        );
        assert_eq!(
            resolve_default_item_icon(&map, DefaultItemKind::Folder, |n| n
                == "folder-open-symbolic"),
            FavoriteIcon::Theme("folder-open-symbolic".into())
        );
        assert_eq!(
            resolve_default_item_icon(&map, DefaultItemKind::Folder, |_| false),
            FavoriteIcon::Theme("folder-symbolic".into())
        );

        map.insert("file".into(), DefaultItemIcon::Symbol("📄".into()));
        assert_eq!(
            resolve_default_item_icon(&map, DefaultItemKind::File, |_| true),
            FavoriteIcon::Symbol("📄".into())
        );
        assert_eq!(
            resolve_default_item_symbol(&map, DefaultItemKind::File),
            Some("📄")
        );
    }

    #[test]
    fn bucket_selection_never_upscales_and_cache_satisfies_downscale() {
        assert_eq!(target_bucket_px(100, 90, 1), 128);
        assert_eq!(target_bucket_px(130, 90, 1), 256);
        assert_eq!(target_bucket_px(200, 150, 2), 512);
        assert_eq!(target_bucket_px(2400, 1200, 1), 2400);

        assert!(cache_satisfies(512, false, 384));
        assert!(cache_satisfies(512, false, 512));
        assert!(!cache_satisfies(256, false, 512));
        assert!(cache_satisfies(96, true, 512));
    }

    #[test]
    fn list_column_widths_normalize_clamp_and_resolve() {
        assert_eq!(normalize_list_column_width(0), None);
        assert_eq!(normalize_list_column_width(-1), None);
        assert_eq!(
            normalize_list_column_width(10),
            Some(LIST_COLUMN_WIDTH_MIN)
        );
        assert_eq!(
            normalize_list_column_width(5000),
            Some(LIST_COLUMN_WIDTH_MAX)
        );
        assert_eq!(normalize_list_column_width(280), Some(280));

        let raw = BTreeMap::from([
            (" ".to_string(), 200),
            (" ParentDir ".to_string(), 320),
            ("bad".to_string(), -5),
            ("tiny".to_string(), 12),
            ("huge".to_string(), 9999),
        ]);
        let norm = normalize_list_column_widths(&raw);
        assert_eq!(
            norm,
            BTreeMap::from([
                ("parentdir".to_string(), 320),
                ("tiny".to_string(), LIST_COLUMN_WIDTH_MIN),
                ("huge".to_string(), LIST_COLUMN_WIDTH_MAX),
            ])
        );
        assert_eq!(resolve_list_column_width("parentdir", &norm), 320);
        assert_eq!(resolve_list_column_width("name", &norm), -1);
        assert_eq!(resolve_list_column_width("size", &norm), 90);
        assert_eq!(resolve_list_column_width("mtime", &norm), 150);
    }

    #[test]
    fn list_columns_normalize_and_format_custom_type_values() {
        assert_eq!(
            default_list_columns(),
            vec!["name", "size", "mtime", "parentdir"]
        );
        assert_eq!(
            normalize_list_columns(&[
                " ".into(),
                "Status".into(),
                "name".into(),
                "status".into(),
                "project".into(),
            ]),
            vec!["name", "status", "project"]
        );
        assert_eq!(column_title("name"), "名前");
        assert_eq!(column_title("status"), "status");
        assert_eq!(column_default_width("name"), -1);
        assert_eq!(column_default_width("size"), 90);
        assert_eq!(column_default_width("mtime"), 150);
        assert_eq!(column_default_width("parentdir"), -1);
        assert_eq!(column_default_width("status"), -1);

        let mut item = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Name, "main.rs"), Origin::Builtin);
        item.tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        item.tags.push(TypedTag::new("status", "wip"), Origin::User);
        item.tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        assert_eq!(format_column_cell(&item, "name"), "main.rs");
        assert_eq!(format_column_cell(&item, "status"), "todo, wip");
        assert_eq!(format_column_cell(&item, "project"), "");
    }

    #[test]
    fn card_display_tags_prioritizes_user_tags_and_fills_with_system_tags() {
        let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
        item.tags
            .push(TypedTag::new(SType::Name, "main.rs"), Origin::Builtin);
        item.tags
            .push(TypedTag::new("status", "todo"), Origin::User);

        assert!(card_display_tags(&item, 0).is_empty());

        let top2 = card_display_tags(&item, 2);
        assert_eq!(top2.len(), 2);
        assert_eq!(top2[0], TypedTag::new("status", "todo"));
        assert_eq!(top2[1], TypedTag::new(SType::Parentdir, "/tmp"));

        let top4 = card_display_tags(&item, 4);
        assert_eq!(top4.len(), 4);
        assert_eq!(top4[0], TypedTag::new("status", "todo"));
        assert_eq!(top4[1], TypedTag::new(SType::Parentdir, "/tmp"));
        assert_eq!(top4[2], TypedTag::new(SType::Name, "main.rs"));

        let mut sys_only = Item::new_empty(ItemId::Stored(11), ItemKind::File);
        sys_only
            .tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
        sys_only
            .tags
            .push(TypedTag::new(SType::Name, "a.txt"), Origin::Builtin);
        assert_eq!(card_display_tags(&sys_only, 4).len(), 4);
    }

    #[test]
    fn user_display_tags_exclude_base_and_selector_system_tags() {
        let mut item = Item::new_empty(ItemId::Stored(20), ItemKind::Item);
        item.tags
            .push(TypedTag::new("selector_rank_boost", "2"), Origin::User);
        item.tags
            .push(TypedTag::new(SType::Name, "memo"), Origin::User);
        item.tags
            .push(TypedTag::new(SType::ItemKind, "item"), Origin::User);
        item.tags
            .push(TypedTag::new("project", "visible"), Origin::User);

        let top2 = card_display_tags(&item, 2);
        assert_eq!(
            top2,
            vec![
                TypedTag::new("project", "visible"),
                TypedTag::new(SType::Name, "memo"),
            ]
        );
        assert_eq!(
            select_icon_tag(&item, &ItemIconMode::Top, |_| Some(10)),
            Some(TypedTag::new("project", "visible"))
        );

        let choices = item_icon_mode_choices(&[
            "selector_rank_boost".into(),
            "zebra".into(),
        ]);
        assert_eq!(
            choices,
            vec![
                ItemIconMode::Default,
                ItemIconMode::Top,
                ItemIconMode::ByType("name".into()),
                ItemIconMode::ByType("zebra".into()),
                ItemIconMode::ByType("selector_rank_boost".into()),
            ]
        );
    }

    #[test]
    fn thumb_item_kind_and_display_mode_resolve_and_serialize() {
        let mut img = Item::new_empty(ItemId::Stored(1), ItemKind::File);
        img.tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::File);
        img.tags
            .push(TypedTag::new(SType::Filename, "cat.png"), Origin::File);

        let mut txt = Item::new_empty(ItemId::Stored(2), ItemKind::File);
        txt.tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::File);
        txt.tags
            .push(TypedTag::new(SType::Filename, "main.rs"), Origin::File);

        let mut dir = Item::new_empty(ItemId::Stored(3), ItemKind::File);
        dir.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::File);
        dir.tags
            .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::File);
        dir.tags
            .push(TypedTag::new(SType::Filename, "docs"), Origin::File);

        let item = Item::new_empty(ItemId::Stored(4), ItemKind::Item);

        let mut gz_txt = Item::new_empty(ItemId::Stored(7), ItemKind::File);
        gz_txt.tags.push(
            TypedTag::new(SType::Itemfile, "/tmp/memo.txt.gz"),
            Origin::File,
        );
        gz_txt
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);

        let tag_item = Item::new_empty(ItemId::Stored(5), ItemKind::Tag);
        let type_item = Item::new_empty(ItemId::Stored(6), ItemKind::Type);

        assert_eq!(
            ThumbItemKind::ALL
                .iter()
                .map(|k| (k.key(), k.label()))
                .collect::<Vec<_>>(),
            vec![
                ("image", "画像"),
                ("text", "テキスト"),
                ("folder", "フォルダ"),
            ]
        );
        assert_eq!(ThumbItemKind::for_item(&img), Some(ThumbItemKind::Image));
        assert_eq!(ThumbItemKind::for_item(&txt), Some(ThumbItemKind::Text));
        assert_eq!(ThumbItemKind::for_item(&gz_txt), Some(ThumbItemKind::Text));
        assert_eq!(ThumbItemKind::for_item(&dir), Some(ThumbItemKind::Folder));
        assert_eq!(ThumbItemKind::for_item(&item), None);
        assert_eq!(ThumbItemKind::for_item(&tag_item), None);
        assert_eq!(ThumbItemKind::for_item(&type_item), None);

        assert_eq!(ThumbDisplayMode::default(), ThumbDisplayMode::Thumbnail);
        assert_eq!(ThumbDisplayMode::Thumbnail.label(), "サムネイル");
        assert_eq!(ThumbDisplayMode::Icon.label(), "アイコン");

        let mut modes = BTreeMap::new();
        assert_eq!(
            thumb_display_mode_in(&modes, ThumbItemKind::Image),
            ThumbDisplayMode::Thumbnail
        );
        assert_eq!(
            thumb_display_mode_for(&modes, &img),
            ThumbDisplayMode::Thumbnail
        );
        modes.insert("image".to_string(), ThumbDisplayMode::Icon);
        assert_eq!(
            thumb_display_mode_for(&modes, &img),
            ThumbDisplayMode::Icon
        );
        assert_eq!(
            thumb_display_mode_for(&modes, &txt),
            ThumbDisplayMode::Thumbnail
        );
        assert_eq!(
            thumb_display_mode_for(&modes, &tag_item),
            ThumbDisplayMode::Thumbnail
        );
    }

    #[test]
    fn thumb_text_font_size_clamps_and_steps_within_bounds() {
        assert_eq!(THUMB_TEXT_FONT_SIZE_DEFAULT, 12);
        assert_eq!(THUMB_TEXT_FONT_SIZE_MIN, 6);
        assert_eq!(THUMB_TEXT_FONT_SIZE_MAX, 24);
        assert_eq!(clamp_thumb_text_font_size(0), 6);
        assert_eq!(clamp_thumb_text_font_size(12), 12);
        assert_eq!(clamp_thumb_text_font_size(99), 24);
        assert_eq!(step_thumb_text_font_size(6, -1), 6);
        assert_eq!(step_thumb_text_font_size(12, -1), 11);
        assert_eq!(step_thumb_text_font_size(12, 1), 13);
        assert_eq!(step_thumb_text_font_size(24, 1), 24);
    }
}
