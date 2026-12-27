use ttfm::types::ItemId;
use ttfm::{Item, ItemKind, TagType, TypedTag};

use super::{Staged, STAGE_RANK_COLLAPSED_MIN};
use crate::model::query::STAR_QUERY;
use crate::model::tags::{
    definition_key, item_title, parse_tag_title, tag_text,
};

pub fn tags_query(tags: &[TypedTag]) -> String {
    tags.iter().map(tag_text).collect::<Vec<_>>().join(" & ")
}

pub fn tags_or_query(tags: &[TypedTag]) -> String {
    if tags.is_empty() {
        return STAR_QUERY.to_string();
    }
    tags.iter().map(tag_text).collect::<Vec<_>>().join(" | ")
}

pub fn types_or_query(types: &[TagType]) -> String {
    if types.is_empty() {
        return STAR_QUERY.to_string();
    }
    types
        .iter()
        .map(|tag_type| format!("{tag_type}:"))
        .collect::<Vec<_>>()
        .join(" | ")
}

pub fn staged_for_focus(items: &[Item]) -> Option<Staged> {
    match items {
        [] => None,
        many if many.iter().all(|item| item.item_kind == ItemKind::Tag) => {
            let tags: Vec<TypedTag> = many
                .iter()
                .filter_map(|item| parse_tag_title(&definition_key(item)))
                .collect();
            (!tags.is_empty()).then_some(Staged::Tags(tags))
        }
        many if many.iter().all(|item| item.item_kind == ItemKind::Type) => {
            let types: Vec<TagType> = many
                .iter()
                .map(|item| TagType::from(definition_key(item)))
                .collect();
            (!types.is_empty()).then_some(Staged::Types(types))
        }
        many => {
            let entries: Vec<(ItemId, String)> = many
                .iter()
                .filter(|item| item.id.is_stored())
                .map(|item| (item.id, item_title(item)))
                .collect();
            (!entries.is_empty()).then_some(Staged::Items(entries))
        }
    }
}

/// Multi-selection state for rubberband drag selection on Tag or Type chips.
#[derive(Clone, Debug, PartialEq)]
pub struct ChipSelection<T> {
    selected: Vec<T>,
}

impl<T> Default for ChipSelection<T> {
    fn default() -> Self {
        Self {
            selected: Vec::new(),
        }
    }
}

pub type TagSelection = ChipSelection<TypedTag>;
pub type TypeSelection = ChipSelection<TagType>;

impl<T: Clone + PartialEq> ChipSelection<T> {
    pub fn items(&self) -> &[T] {
        &self.selected
    }

    pub fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub fn contains(&self, item: &T) -> bool {
        self.selected.contains(item)
    }

    pub fn clear(&mut self) {
        self.selected.clear();
    }

    pub fn select_single(&mut self, item: T) {
        self.selected = vec![item];
    }

    pub fn set_items(&mut self, items: Vec<T>) {
        let mut unique = Vec::with_capacity(items.len());
        for item in items {
            if !unique.contains(&item) {
                unique.push(item);
            }
        }
        self.selected = unique;
    }

    pub fn remove(&mut self, item: &T) -> bool {
        let before = self.selected.len();
        self.selected.retain(|existing| existing != item);
        self.selected.len() != before
    }

    pub fn set_from_drag(&mut self, base: &[T], hits: &[T]) {
        let mut next = base.to_vec();
        for item in hits {
            if !next.contains(item) {
                next.push(item.clone());
            }
        }
        self.selected = next;
    }

    pub fn drag_targets(&self, dragged: &T) -> Vec<T> {
        if self.contains(dragged) {
            self.selected.clone()
        } else {
            vec![dragged.clone()]
        }
    }

    pub fn retain_in(&mut self, visible: &[T]) {
        self.selected.retain(|item| visible.contains(item));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

pub fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.left <= b.right
        && a.right >= b.left
        && a.top <= b.bottom
        && a.bottom >= b.top
}

pub fn visible_stage_chip_count(
    widths: &[i32],
    spacing: i32,
    available: i32,
) -> usize {
    if available <= 0 {
        return widths.len();
    }
    let mut used = 0;
    let mut count = 0;
    for &width in widths {
        let gap = if count > 0 { spacing } else { 0 };
        if used + gap + width > available {
            break;
        }
        used += gap + width;
        count += 1;
    }
    count
}

/// Return whether a temporary stage rank appears in the collapsed bottom pane.
pub fn is_collapsed_stage_visible(rank: u8) -> bool {
    rank >= STAGE_RANK_COLLAPSED_MIN
}

/// Map a 0..=15 stage rank onto CSS opacity classes (rank <= 7 shares class 7).
pub fn stage_temp_rank_class(rank: u8) -> &'static str {
    match rank {
        0..=7 => "stage-temp-rank-7",
        8 => "stage-temp-rank-8",
        9 => "stage-temp-rank-9",
        10 => "stage-temp-rank-10",
        11 => "stage-temp-rank-11",
        12 => "stage-temp-rank-12",
        13 => "stage-temp-rank-13",
        14 => "stage-temp-rank-14",
        15..=u8::MAX => "stage-temp-rank-15",
    }
}

pub const STAGE_BAR_HEIGHT: i32 = 42;
pub const STAGE_RESIZE_HANDLE_HEIGHT: i32 = 6;
pub const STAGE_RESIZE_HANDLE_MARGIN: i32 = 3;
pub const STAGE_EXPANDED_MIN_HEIGHT: i32 = 100;
const STAGE_CENTER_MIN_HEIGHT: i32 = 160;
const STAGE_EXPANDED_FALLBACK_HEIGHT: i32 = 160;
const STAGE_HOVER_UNMUTE_DISTANCE_PX: f64 = 3.0;

pub fn should_clear_stage_hover_mute(
    origin: Option<(f64, f64)>,
    pos: (f64, f64),
) -> bool {
    let Some((ox, oy)) = origin else {
        return false;
    };
    (pos.0 - ox).hypot(pos.1 - oy) > STAGE_HOVER_UNMUTE_DISTANCE_PX
}

pub fn stage_expanded_height(
    container_height: i32,
    requested: Option<i32>,
) -> i32 {
    const OVERHEAD: i32 = STAGE_BAR_HEIGHT
        + STAGE_RESIZE_HANDLE_HEIGHT
        + STAGE_RESIZE_HANDLE_MARGIN * 2;
    if container_height <= 0 {
        return requested.map_or(STAGE_EXPANDED_FALLBACK_HEIGHT, |height| {
            height.max(STAGE_EXPANDED_MIN_HEIGHT)
        });
    }
    let max_h = (container_height - STAGE_CENTER_MIN_HEIGHT - OVERHEAD)
        .max(STAGE_EXPANDED_MIN_HEIGHT);
    let raw = requested.unwrap_or(container_height / 2 - OVERHEAD);
    raw.clamp(STAGE_EXPANDED_MIN_HEIGHT, max_h)
}

pub fn dragged_stage_height(
    start_height: i32,
    dy: f64,
    container_height: i32,
) -> i32 {
    let target = start_height.saturating_sub(dy.round() as i32);
    stage_expanded_height(container_height, Some(target))
}
