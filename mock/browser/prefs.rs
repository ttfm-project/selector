use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};
use unicode_segmentation::UnicodeSegmentation;

use super::thumbnail::{thumb_source_for, ThumbSource};
use crate::domain::tags::{is_dir, item_all_tags};
use crate::navigation::favorites::FavoriteIcon;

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
            && !crate::domain::rank_adjust::is_selector_system_tag_name(&clean)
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
            ItemKind::File => Self::File,
            ItemKind::Volatile => match item.get_tag_value("type").as_deref() {
                Some("tag") => Self::Tag,
                Some("type") => Self::Type,
                _ => Self::File,
            },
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
            Self::Tag => "typedtag-symbolic",
            Self::Type => "typedtag-type-symbolic",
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

pub(super) fn is_user_display_tag(origin: Origin, tag: &TypedTag) -> bool {
    origin == Origin::User
        && matches!(tag.tag_type(), TagType::Custom(_))
        && !crate::domain::rank_adjust::is_selector_system_tag_name(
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

pub use super::layout::{
    cache_satisfies, card_display_tags, column_default_width, column_title,
    compute_auto_column_width, compute_grid_layout, compute_list_thumb_size,
    compute_media_column_width, default_list_columns, format_column_cell,
    list_label_max_lines, normalize_list_column_width,
    normalize_list_column_widths, normalize_list_columns,
    resolve_list_column_width, target_bucket_px, MEDIA_COLUMN_TITLE,
};
#[cfg(test)]
pub use super::layout::{
    LIST_COLUMN_WIDTH_MAX, LIST_COLUMN_WIDTH_MIN, NAME_AUTO_TEXT_MAX_PX,
    NAME_CLICK_MARGIN_PX, OTHER_AUTO_COL_MAX_PX,
};
