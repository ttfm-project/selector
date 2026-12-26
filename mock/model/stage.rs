use ttfm::types::ItemId;
use ttfm::{Item, ItemKind, TagType, TypedTag};

use super::dnd::{Origin, Payload};
use super::query::STAR_QUERY;
use super::tags::{
    definition_key, format_tag_display, format_tag_label, item_title,
    parse_tag_title, tag_text,
};

pub type StageId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Staged {
    Items(Vec<(ItemId, String)>),
    Tags(Vec<TypedTag>),
    Types(Vec<TagType>),
}

impl Staged {
    #[cfg(test)]
    pub fn single_item(id: ItemId, title: String) -> Self {
        Self::Items(vec![(id, title)])
    }

    #[cfg(test)]
    pub fn single_tag(tag: TypedTag) -> Self {
        Self::Tags(vec![tag])
    }

    #[cfg(test)]
    pub fn single_type(tag_type: TagType) -> Self {
        Self::Types(vec![tag_type])
    }

    pub fn is_stack(&self) -> bool {
        self.len() >= 2
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Items(items) => items.len(),
            Self::Tags(tags) => tags.len(),
            Self::Types(types) => types.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Items(items) => items.is_empty(),
            Self::Tags(tags) => tags.is_empty(),
            Self::Types(types) => types.is_empty(),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Items(items) => match items.as_slice() {
                [] => String::new(),
                [(_, title)] => title.clone(),
                [(_, first), rest @ ..] => {
                    format!("{first} (+{})", rest.len())
                }
            },
            Self::Tags(tags) => match tags.as_slice() {
                [] => String::new(),
                [only] => format_tag_display(only),
                [first, rest @ ..] => {
                    format!("{} (+{})", format_tag_display(first), rest.len())
                }
            },
            Self::Types(types) => match types.as_slice() {
                [] => String::new(),
                [only] => format!("{only}:"),
                [first, rest @ ..] => format!("{first}: (+{})", rest.len()),
            },
        }
    }

    /// Return `(prefix, label_text, suffix)` for compact identicon rendering.
    pub fn compact_parts(
        &self,
    ) -> Option<(Option<String>, String, Option<String>)> {
        match self {
            Self::Items(items) => match items.as_slice() {
                [] => None,
                [(_, title)] => Some((None, title.clone(), None)),
                [(_, first), rest @ ..] => Some((
                    None,
                    first.clone(),
                    Some(format!(" (+{})", rest.len())),
                )),
            },
            Self::Tags(tags) => match tags.as_slice() {
                [] => None,
                [only] => Some((
                    Some(format!("{}:", only.tag_type())),
                    format_tag_label(only),
                    None,
                )),
                [first, rest @ ..] => Some((
                    Some(format!("{}:", first.tag_type())),
                    format_tag_label(first),
                    Some(format!(" (+{})", rest.len())),
                )),
            },
            Self::Types(_) => None,
        }
    }

    pub fn tooltip(&self) -> String {
        match self {
            Self::Items(items) => items
                .iter()
                .map(|(_, title)| title.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Tags(tags) => tags
                .iter()
                .map(format_tag_display)
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Types(types) => types
                .iter()
                .map(|tag_type| format!("{tag_type}:"))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    pub fn matches_filter(&self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return true;
        }
        match self {
            Self::Items(items) => items
                .iter()
                .any(|(_, title)| title.to_ascii_lowercase().contains(&needle)),
            Self::Tags(tags) => tags.iter().any(|tag| {
                format_tag_display(tag)
                    .to_ascii_lowercase()
                    .contains(&needle)
                    || tag.to_string().to_ascii_lowercase().contains(&needle)
            }),
            Self::Types(types) => types.iter().any(|tag_type| {
                tag_type.to_string().to_ascii_lowercase().contains(&needle)
            }),
        }
    }

    pub fn payload(&self, id: StageId) -> Payload {
        let origin = Origin::Staged(id);
        match self {
            Self::Items(items) => {
                let ids = items.iter().map(|(item_id, _)| *item_id).collect();
                Payload::StagedItems(id, ids)
            }
            Self::Tags(tags) if tags.len() == 1 => {
                Payload::Tag(tags[0].clone(), origin)
            }
            Self::Tags(tags) => Payload::Tags(tags.clone(), origin),
            Self::Types(types) if types.len() == 1 => {
                Payload::Type(types[0].clone(), origin)
            }
            Self::Types(types) => Payload::Types(types.clone(), origin),
        }
    }
}

pub const STAGE_RANK_MAX: u8 = 15;
pub const STAGE_RANK_INITIAL: u8 = 10;
pub const STAGE_RANK_ADD: u8 = 10;
pub const STAGE_RANK_OPEN_THRESHOLD: u8 = 10;
pub const STAGE_RANK_RESCUE_TARGET: u8 = 13;
pub const STAGE_RANK_COLLAPSED_MIN: u8 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct StageEntry {
    pub id: StageId,
    pub staged: Staged,
    pub rank: u8,
    pub touched_seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageClickOutcome {
    Missing,
    OpenPinned,
    BoostedOnly { new_rank: u8 },
    BoostedAndOpen { new_rank: u8 },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageShelf {
    next_id: StageId,
    next_seq: u64,
    explicit: Vec<StageEntry>,
    temp: Vec<StageEntry>,
    active_items: Option<StageId>,
    active_tags: Option<StageId>,
    active_types: Option<StageId>,
    keep_zero_rank: bool,
    last_boosted: Option<(StageId, u64)>,
    last_boost_mutes_hover: bool,
}

#[derive(Clone, Copy)]
enum ActiveKind {
    Items,
    Tags,
    Types,
}

fn shares_content(a: &Staged, b: &Staged) -> bool {
    match (a, b) {
        (Staged::Items(left), Staged::Items(right)) => left
            .iter()
            .any(|(id, _)| right.iter().any(|(r, _)| r == id)),
        (Staged::Tags(left), Staged::Tags(right)) => {
            left.iter().any(|tag| right.contains(tag))
        }
        (Staged::Types(left), Staged::Types(right)) => {
            left.iter().any(|tag_type| right.contains(tag_type))
        }
        _ => false,
    }
}

fn remove_from_list(
    list: &mut Vec<StageEntry>,
    id: StageId,
) -> Option<StageEntry> {
    let pos = list.iter().position(|entry| entry.id == id)?;
    Some(list.remove(pos))
}

#[cfg(test)]
fn remove_member_from_list(
    list: &mut Vec<StageEntry>,
    id: StageId,
    member: usize,
) -> Option<(String, bool)> {
    let pos = list.iter().position(|entry| entry.id == id)?;
    let entry = &mut list[pos];
    let removed = match &mut entry.staged {
        Staged::Items(items) if member < items.len() => items.remove(member).1,
        Staged::Tags(tags) if member < tags.len() => {
            tags.remove(member).to_string()
        }
        Staged::Types(types) if member < types.len() => {
            format!("{}:", types.remove(member))
        }
        _ => return None,
    };
    let emptied = entry.staged.is_empty();
    if emptied {
        list.remove(pos);
    }
    Some((removed, emptied))
}

fn prune_list(list: &mut Vec<StageEntry>, existing: &[ItemId]) {
    for entry in list.iter_mut() {
        if let Staged::Items(items) = &mut entry.staged {
            items.retain(|(id, _)| existing.contains(id));
        }
    }
    list.retain(|entry| !entry.staged.is_empty());
}

impl StageShelf {
    pub fn explicit(&self) -> &[StageEntry] {
        &self.explicit
    }

    pub fn temp(&self) -> &[StageEntry] {
        &self.temp
    }

    pub fn get(&self, id: StageId) -> Option<&Staged> {
        self.explicit
            .iter()
            .chain(&self.temp)
            .find(|entry| entry.id == id)
            .map(|entry| &entry.staged)
    }

    #[cfg(test)]
    pub fn keep_zero_rank(&self) -> bool {
        self.keep_zero_rank
    }

    pub fn set_keep_zero_rank(&mut self, keep: bool) {
        self.keep_zero_rank = keep;
        if !keep {
            self.prune_zero_rank();
        }
    }

    pub fn last_boosted(&self) -> Option<(StageId, u64)> {
        self.last_boosted
    }

    pub fn last_boost_mutes_hover(&self) -> bool {
        self.last_boost_mutes_hover
    }

    fn alloc_id(&mut self) -> StageId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn alloc_seq(&mut self) -> u64 {
        self.next_seq += 1;
        self.next_seq
    }

    fn sort_temp(&mut self) {
        self.temp.sort_by(|a, b| {
            b.rank
                .cmp(&a.rank)
                .then_with(|| b.touched_seq.cmp(&a.touched_seq))
        });
    }

    fn prune_zero_rank(&mut self) {
        if self.keep_zero_rank {
            return;
        }
        let mut removed = Vec::new();
        self.temp.retain(|entry| {
            if entry.rank > 0 {
                true
            } else {
                removed.push(entry.id);
                false
            }
        });
        for id in removed {
            self.clear_active_if(id);
        }
    }

    fn decay_others(&mut self, except_id: StageId) {
        for entry in &mut self.temp {
            if entry.id != except_id {
                entry.rank = entry.rank.saturating_sub(1);
            }
        }
        self.prune_zero_rank();
    }

    fn record_boost(&mut self, id: StageId, seq: u64, mute_hover: bool) {
        self.last_boosted = Some((id, seq));
        self.last_boost_mutes_hover = mute_hover;
    }

    fn boost_or_insert_temp(
        &mut self,
        staged: Staged,
        dedup_latest: bool,
    ) -> StageId {
        if let Some(id) = self
            .temp
            .iter()
            .find(|entry| entry.staged == staged)
            .map(|entry| entry.id)
        {
            if dedup_latest
                && self
                    .temp
                    .iter()
                    .find(|entry| entry.id == id)
                    .is_some_and(|entry| entry.touched_seq == self.next_seq)
            {
                return id;
            }
            let seq = self.alloc_seq();
            if let Some(entry) = self.temp.iter_mut().find(|e| e.id == id) {
                entry.rank = entry
                    .rank
                    .saturating_add(STAGE_RANK_ADD)
                    .min(STAGE_RANK_MAX);
                entry.touched_seq = seq;
            }
            self.record_boost(id, seq, false);
            self.decay_others(id);
            self.sort_temp();
            return id;
        }
        let id = self.alloc_id();
        let seq = self.alloc_seq();
        self.temp.push(StageEntry {
            id,
            staged,
            rank: STAGE_RANK_INITIAL,
            touched_seq: seq,
        });
        self.record_boost(id, seq, false);
        self.decay_others(id);
        self.sort_temp();
        id
    }

    fn clear_active_if(&mut self, id: StageId) {
        for slot in [
            &mut self.active_items,
            &mut self.active_tags,
            &mut self.active_types,
        ] {
            if *slot == Some(id) {
                *slot = None;
            }
        }
    }

    fn active_slot(&mut self, kind: ActiveKind) -> &mut Option<StageId> {
        match kind {
            ActiveKind::Items => &mut self.active_items,
            ActiveKind::Tags => &mut self.active_tags,
            ActiveKind::Types => &mut self.active_types,
        }
    }

    fn take_temp_matching(&mut self, staged: &Staged) -> Option<StageEntry> {
        let pos = self.temp.iter().position(|entry| entry.staged == *staged)?;
        let entry = self.temp.remove(pos);
        self.clear_active_if(entry.id);
        Some(entry)
    }

    pub fn push_explicit(&mut self, staged: Staged) -> Option<StageId> {
        if staged.is_empty() {
            return None;
        }
        if let Some(existing) =
            self.explicit.iter().find(|entry| entry.staged == staged)
        {
            let id = existing.id;
            let seq = self.alloc_seq();
            if let Some(entry) = self.explicit.iter_mut().find(|e| e.id == id) {
                entry.touched_seq = seq;
            }
            self.take_temp_matching(&staged);
            self.record_boost(id, seq, false);
            return Some(id);
        }
        let id = match self.take_temp_matching(&staged) {
            Some(entry) => entry.id,
            None => self.alloc_id(),
        };
        let touched_seq = self.alloc_seq();
        self.explicit.push(StageEntry {
            id,
            staged,
            rank: STAGE_RANK_MAX,
            touched_seq,
        });
        self.record_boost(id, touched_seq, false);
        Some(id)
    }

    pub fn sync_selected_items(&mut self, items: Vec<(ItemId, String)>) {
        let next = (!items.is_empty()).then_some(Staged::Items(items));
        self.sync_active(next, ActiveKind::Items);
    }

    pub fn sync_selected_tags(&mut self, tags: Vec<TypedTag>) {
        let next = (!tags.is_empty()).then_some(Staged::Tags(tags));
        self.sync_active(next, ActiveKind::Tags);
    }

    pub fn sync_selected_types(&mut self, types: Vec<TagType>) {
        let next = (!types.is_empty()).then_some(Staged::Types(types));
        self.sync_active(next, ActiveKind::Types);
    }

    fn sync_active(&mut self, next: Option<Staged>, kind: ActiveKind) {
        let active_id = *self.active_slot(kind);
        let Some(staged) = next else {
            *self.active_slot(kind) = None;
            return;
        };
        if self.explicit.iter().any(|entry| entry.staged == staged) {
            if let Some(id) = active_id {
                let overlaps = self
                    .temp
                    .iter()
                    .find(|e| e.id == id)
                    .is_some_and(|e| shares_content(&e.staged, &staged));
                if overlaps {
                    self.temp.retain(|e| e.id != id);
                }
            }
            *self.active_slot(kind) = None;
            return;
        }
        if let Some(id) = active_id {
            let can_update = self
                .temp
                .iter()
                .find(|e| e.id == id)
                .is_some_and(|e| shares_content(&e.staged, &staged));
            if can_update {
                self.temp.retain(|e| e.id == id || e.staged != staged);
                let changed =
                    self.temp.iter().find(|e| e.id == id).is_some_and(
                        |entry| {
                            entry.staged != staged
                                || entry.rank < STAGE_RANK_INITIAL
                        },
                    );
                if !changed {
                    return;
                }
                let seq = self.alloc_seq();
                if let Some(entry) = self.temp.iter_mut().find(|e| e.id == id) {
                    entry.staged = staged;
                    entry.rank = entry.rank.max(STAGE_RANK_INITIAL);
                    entry.touched_seq = seq;
                }
                self.record_boost(id, seq, false);
                self.sort_temp();
                return;
            }
        }
        let id = self.boost_or_insert_temp(staged, true);
        *self.active_slot(kind) = Some(id);
    }

    /// Record `staged` as a ranked temporary stage entry on press,
    /// without altering active-selection pointers or explicitly pinned entries.
    pub fn record_temp(&mut self, staged: Staged) {
        if staged.is_empty()
            || self.explicit.iter().any(|entry| entry.staged == staged)
        {
            return;
        }
        self.boost_or_insert_temp(staged, false);
    }

    /// Handle a click on a staged chip: pinned entries open immediately;
    /// temporary entries < 10 jump to 13 without opening, and >= 10 jump to 15
    /// and open.
    pub fn click_stage(&mut self, id: StageId) -> StageClickOutcome {
        if self.is_explicit(id) {
            return StageClickOutcome::OpenPinned;
        }
        let Some(pos) = self.temp.iter().position(|entry| entry.id == id)
        else {
            return StageClickOutcome::Missing;
        };
        let prev_rank = self.temp[pos].rank;
        let was_openable = prev_rank >= STAGE_RANK_OPEN_THRESHOLD;
        let seq = self.alloc_seq();
        let new_rank = if was_openable {
            STAGE_RANK_MAX
        } else {
            STAGE_RANK_RESCUE_TARGET
        };
        self.temp[pos].rank = new_rank;
        self.temp[pos].touched_seq = seq;
        self.record_boost(id, seq, true);
        self.sort_temp();
        if was_openable {
            StageClickOutcome::BoostedAndOpen { new_rank }
        } else {
            StageClickOutcome::BoostedOnly { new_rank }
        }
    }

    pub fn promote_by_id(&mut self, id: StageId) -> bool {
        let Some(mut entry) = remove_from_list(&mut self.temp, id) else {
            return false;
        };
        self.clear_active_if(id);
        let seq = self.alloc_seq();
        entry.rank = STAGE_RANK_MAX;
        entry.touched_seq = seq;
        let boost_id =
            match self.explicit.iter_mut().find(|e| e.staged == entry.staged) {
                Some(existing) => {
                    existing.touched_seq = seq;
                    existing.id
                }
                None => {
                    let id = entry.id;
                    self.explicit.push(entry);
                    id
                }
            };
        self.record_boost(boost_id, seq, false);
        true
    }

    pub fn is_explicit(&self, id: StageId) -> bool {
        self.explicit.iter().any(|entry| entry.id == id)
    }

    pub fn is_staged_explicit(&self, staged: &Staged) -> bool {
        self.explicit.iter().any(|entry| entry.staged == *staged)
    }

    pub fn demote_by_id(&mut self, id: StageId) -> bool {
        let Some(mut entry) = remove_from_list(&mut self.explicit, id) else {
            return false;
        };
        self.take_temp_matching(&entry.staged);
        let seq = self.alloc_seq();
        entry.rank = STAGE_RANK_MAX;
        entry.touched_seq = seq;
        let boost_id = entry.id;
        self.temp.push(entry);
        self.record_boost(boost_id, seq, false);
        self.sort_temp();
        true
    }

    pub fn toggle_pin_by_id(&mut self, id: StageId) -> Option<bool> {
        if self.is_explicit(id) {
            self.demote_by_id(id);
            return Some(false);
        }
        self.promote_by_id(id).then_some(true)
    }

    /// Demote the pinned entry matching `staged` to temp top (rank 15).
    pub fn demote_staged(&mut self, staged: &Staged) -> bool {
        let Some(id) = self
            .explicit
            .iter()
            .find(|entry| entry.staged == *staged)
            .map(|entry| entry.id)
        else {
            return false;
        };
        self.demote_by_id(id)
    }

    pub fn toggle_pin_staged(&mut self, staged: Staged) -> bool {
        if self.demote_staged(&staged) {
            return false;
        }
        self.push_explicit(staged).is_some()
    }

    pub fn remove_by_id(&mut self, id: StageId) -> Option<String> {
        self.clear_active_if(id);
        remove_from_list(&mut self.explicit, id)
            .or_else(|| remove_from_list(&mut self.temp, id))
            .map(|entry| entry.staged.text())
    }

    #[cfg(test)]
    pub fn remove_member_by_id(
        &mut self,
        id: StageId,
        member: usize,
    ) -> Option<String> {
        let result = remove_member_from_list(&mut self.explicit, id, member)
            .or_else(|| remove_member_from_list(&mut self.temp, id, member));
        let (removed, emptied) = result?;
        if emptied {
            self.clear_active_if(id);
        }
        Some(removed)
    }

    pub fn staged_item_ids(&self) -> Vec<ItemId> {
        let mut ids = Vec::new();
        for entry in self.explicit.iter().chain(&self.temp) {
            let Staged::Items(items) = &entry.staged else {
                continue;
            };
            for (id, _) in items {
                if !ids.contains(id) {
                    ids.push(*id);
                }
            }
        }
        ids
    }

    pub fn retain_existing_items(&mut self, existing: &[ItemId]) {
        prune_list(&mut self.explicit, existing);
        prune_list(&mut self.temp, existing);
        if let Some(id) = self.active_items {
            if !self.temp.iter().any(|e| e.id == id) {
                self.active_items = None;
            }
        }
    }
}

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

#[cfg(test)]
mod tests {
    use ttfm::types::ItemId;
    use ttfm::{TagType, TypedTag};

    use super::{
        dragged_stage_height, is_collapsed_stage_visible, rects_overlap,
        should_clear_stage_hover_mute, stage_expanded_height,
        stage_temp_rank_class, staged_for_focus, tags_or_query, tags_query,
        types_or_query, visible_stage_chip_count, Rect, StageClickOutcome,
        StageShelf, Staged, TagSelection, STAGE_RANK_INITIAL, STAGE_RANK_MAX,
    };
    use crate::model::dnd::{Origin, Payload};
    use crate::model::tags::parse_tag;

    fn tag(text: &str) -> ttfm::TypedTag {
        parse_tag(text).unwrap()
    }

    #[test]
    fn staged_formats_single_stack_filter_and_payloads() {
        let single_item = Staged::single_item(ItemId::Stored(1), "a.rs".into());
        assert!(!single_item.is_stack());
        assert_eq!(single_item.text(), "a.rs");
        assert_eq!(
            single_item.payload(0),
            Payload::StagedItems(0, vec![ItemId::Stored(1)])
        );

        let item_stack = Staged::Items(vec![
            (ItemId::Stored(1), "alpha.rs".into()),
            (ItemId::Stored(2), "beta.rs".into()),
            (ItemId::Stored(3), "gamma.rs".into()),
        ]);
        assert!(item_stack.is_stack());
        assert_eq!(item_stack.text(), "alpha.rs (+2)");
        assert_eq!(item_stack.tooltip(), "alpha.rs\nbeta.rs\ngamma.rs");
        assert!(item_stack.matches_filter(""));
        assert!(item_stack.matches_filter("BETA"));
        assert!(!item_stack.matches_filter("delta"));
        assert_eq!(
            item_stack.payload(1),
            Payload::StagedItems(
                1,
                vec![ItemId::Stored(1), ItemId::Stored(2), ItemId::Stored(3)],
            )
        );

        let single_tag = Staged::single_tag(tag("status:todo"));
        assert!(!single_tag.is_stack());
        assert_eq!(single_tag.text(), "status:todo");
        assert!(single_tag.matches_filter("TODO"));
        assert_eq!(
            single_tag.payload(2),
            Payload::Tag(tag("status:todo"), Origin::Staged(2))
        );

        let tag_stack =
            Staged::Tags(vec![tag("status:todo"), tag("project:selector")]);
        assert!(tag_stack.is_stack());
        assert_eq!(tag_stack.text(), "status:todo (+1)");
        assert!(tag_stack.matches_filter("selector"));
        assert_eq!(
            tag_stack.payload(3),
            Payload::Tags(
                vec![tag("status:todo"), tag("project:selector")],
                Origin::Staged(3),
            )
        );

        let kind = Staged::single_type(TagType::from("project"));
        assert!(!kind.is_stack());
        assert_eq!(kind.text(), "project:");
        assert!(kind.matches_filter("proj"));
        assert_eq!(kind.compact_parts(), None);
        assert_eq!(
            kind.payload(4),
            Payload::Type(TagType::from("project"), Origin::Staged(4))
        );

        let type_stack = Staged::Types(vec![
            TagType::from("project"),
            TagType::from("status"),
        ]);
        assert!(type_stack.is_stack());
        assert_eq!(type_stack.text(), "project: (+1)");
        assert_eq!(type_stack.tooltip(), "project:\nstatus:");
        assert!(type_stack.matches_filter("STAT"));
        assert_eq!(
            type_stack.payload(5),
            Payload::Types(
                vec![TagType::from("project"), TagType::from("status")],
                Origin::Staged(5),
            )
        );

        assert_eq!(
            single_item.compact_parts(),
            Some((None, "a.rs".into(), None))
        );
        assert_eq!(
            item_stack.compact_parts(),
            Some((None, "alpha.rs".into(), Some(" (+2)".into())))
        );
        assert_eq!(
            single_tag.compact_parts(),
            Some((Some("status:".into()), "todo".into(), None))
        );
        assert_eq!(
            tag_stack.compact_parts(),
            Some((Some("status:".into()), "todo".into(), Some(" (+1)".into())))
        );

        let sized = Staged::single_tag(TypedTag::new(
            ttfm::types::SType::Size,
            1500_i64,
        ));
        assert_eq!(sized.text(), "size:1.50KB");
        assert_eq!(sized.tooltip(), "size:1.50KB");
        assert_eq!(
            sized.compact_parts(),
            Some((Some("size:".into()), "1.50KB".into(), None))
        );
        assert!(sized.matches_filter("1.50kb"));
    }

    #[test]
    fn stage_shelf_tracks_explicit_temp_updates_history_and_promote() {
        let mut shelf = StageShelf::default();
        assert_eq!(shelf.push_explicit(Staged::Items(Vec::new())), None);

        // Expanding selection updates active temp entry in place.
        shelf.sync_selected_items(vec![(ItemId::Stored(1), "a.rs".into())]);
        assert_eq!(shelf.temp().len(), 1);
        let active_id = shelf.temp()[0].id;
        shelf.sync_selected_items(vec![
            (ItemId::Stored(1), "a.rs".into()),
            (ItemId::Stored(2), "b.rs".into()),
        ]);
        assert_eq!(shelf.temp().len(), 1);
        assert_eq!(shelf.temp()[0].id, active_id);
        assert_eq!(shelf.temp()[0].staged.text(), "a.rs (+1)");

        // Clearing selection keeps history in temp; new selection prepends.
        shelf.sync_selected_items(Vec::new());
        assert_eq!(shelf.temp().len(), 1);
        shelf.sync_selected_items(vec![(ItemId::Stored(3), "c.rs".into())]);
        assert_eq!(shelf.temp().len(), 2);
        assert_eq!(shelf.temp()[0].staged.text(), "c.rs");
        assert_eq!(shelf.temp()[1].staged.text(), "a.rs (+1)");

        // Promote moves entry from temp to explicit without duplicating.
        assert!(shelf.promote_by_id(active_id));
        assert!(!shelf.promote_by_id(active_id));
        assert_eq!(shelf.explicit().len(), 1);
        assert_eq!(shelf.explicit()[0].id, active_id);
        assert_eq!(shelf.temp().len(), 1);

        // Tag selection deduplicates against explicit and updates in place.
        shelf.sync_selected_tags(vec![tag("status:todo")]);
        let tag_id = shelf.temp()[0].id;
        shelf.sync_selected_tags(vec![
            tag("status:todo"),
            tag("project:selector"),
        ]);
        assert_eq!(shelf.temp()[0].id, tag_id);
        assert_eq!(shelf.temp()[0].staged.text(), "status:todo (+1)");

        // Member removal and item pruning across both lists.
        assert_eq!(
            shelf.remove_member_by_id(active_id, 0).as_deref(),
            Some("a.rs")
        );
        assert_eq!(shelf.explicit()[0].staged.text(), "b.rs");
        assert_eq!(
            shelf.staged_item_ids(),
            vec![ItemId::Stored(2), ItemId::Stored(3)]
        );
        shelf.retain_existing_items(&[ItemId::Stored(3)]);
        assert!(shelf.explicit().is_empty());
        assert_eq!(shelf.staged_item_ids(), vec![ItemId::Stored(3)]);

        // Type selection deduplicates against explicit and updates in place.
        shelf.sync_selected_types(vec![TagType::from("project")]);
        let type_id = shelf.temp()[0].id;
        shelf.sync_selected_types(vec![
            TagType::from("project"),
            TagType::from("status"),
        ]);
        assert_eq!(shelf.temp()[0].id, type_id);
        assert_eq!(shelf.temp()[0].staged.text(), "project: (+1)");
        assert_eq!(
            shelf.remove_by_id(type_id).as_deref(),
            Some("project: (+1)")
        );

        assert_eq!(
            shelf.remove_by_id(tag_id).as_deref(),
            Some("status:todo (+1)")
        );
        assert!(shelf.get(tag_id).is_none());
    }

    #[test]
    fn tags_query_joins_with_ampersand_and_quotes_spaces() {
        let tags = vec![tag("status:todo"), tag("project:\"two words\"")];
        assert_eq!(tags_query(&tags), "status:todo & project:\"two words\"");
    }

    #[test]
    fn tag_selection_handles_rubberband_drag_targets_retain_and_clear() {
        let mut sel = TagSelection::default();
        assert!(sel.is_empty());

        sel.set_from_drag(&[tag("a:1")], &[tag("c:3"), tag("d:4")]);
        assert_eq!(sel.items(), &[tag("a:1"), tag("c:3"), tag("d:4")]);
        assert!(sel.contains(&tag("c:3")));
        assert_eq!(
            sel.drag_targets(&tag("a:1")),
            &[tag("a:1"), tag("c:3"), tag("d:4")]
        );
        assert_eq!(sel.drag_targets(&tag("b:2")), &[tag("b:2")]);

        sel.retain_in(&[tag("a:1"), tag("c:3")]);
        assert_eq!(sel.items(), &[tag("a:1"), tag("c:3")]);

        sel.select_single(tag("b:2"));
        assert_eq!(sel.items(), &[tag("b:2")]);

        sel.clear();
        assert!(sel.is_empty());

        sel.select_single(tag("a:1"));
        assert_eq!(sel.items(), &[tag("a:1")]);
    }

    #[test]
    fn rects_overlap_detects_intersection() {
        let a = Rect {
            left: 10.0,
            top: 20.0,
            right: 50.0,
            bottom: 40.0,
        };
        let b = Rect {
            left: 45.0,
            top: 35.0,
            right: 80.0,
            bottom: 60.0,
        };
        let far = Rect {
            left: 100.0,
            top: 100.0,
            right: 120.0,
            bottom: 120.0,
        };
        assert!(rects_overlap(a, b));
        assert!(!rects_overlap(a, far));
    }

    #[test]
    fn visible_stage_chip_count_hides_overflow_without_shrinking() {
        assert_eq!(visible_stage_chip_count(&[], 6, 200), 0);
        assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 0), 3);
        assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 166), 2);
        assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 165), 1);
        assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 252), 3);
        assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 50), 0);
    }

    #[test]
    fn stage_temp_rank_class_maps_ranks_from_seven_to_fifteen() {
        for rank in 0..=6 {
            assert!(!is_collapsed_stage_visible(rank));
            assert_eq!(stage_temp_rank_class(rank), "stage-temp-rank-7");
        }
        for rank in 7..=15 {
            assert!(is_collapsed_stage_visible(rank));
        }
        assert_eq!(stage_temp_rank_class(7), "stage-temp-rank-7");
        assert_eq!(stage_temp_rank_class(8), "stage-temp-rank-8");
        assert_eq!(stage_temp_rank_class(10), "stage-temp-rank-10");
        assert_eq!(stage_temp_rank_class(13), "stage-temp-rank-13");
        assert_eq!(stage_temp_rank_class(14), "stage-temp-rank-14");
        assert_eq!(stage_temp_rank_class(15), "stage-temp-rank-15");
        assert_eq!(stage_temp_rank_class(99), "stage-temp-rank-15");
    }

    #[test]
    fn stage_shelf_demote_and_toggle_pin_move_between_explicit_and_temp() {
        let mut shelf = StageShelf::default();
        let staged = Staged::single_tag(tag("project:selector"));
        let id = shelf.push_explicit(staged.clone()).unwrap();
        assert!(shelf.is_explicit(id));
        assert!(shelf.is_staged_explicit(&staged));

        // Demote moves back to temp[0] with STAGE_RANK_MAX.
        assert!(shelf.demote_by_id(id));
        assert!(!shelf.is_explicit(id));
        assert!(!shelf.is_staged_explicit(&staged));
        assert_eq!(shelf.temp().len(), 1);
        assert_eq!(shelf.temp()[0].id, id);
        assert_eq!(shelf.temp()[0].rank, STAGE_RANK_MAX);

        assert_eq!(shelf.toggle_pin_by_id(id), Some(true));
        assert!(shelf.is_explicit(id));
        assert!(shelf.is_staged_explicit(&staged));
        assert_eq!(shelf.toggle_pin_by_id(id), Some(false));
        assert!(!shelf.is_explicit(id));
        assert_eq!(shelf.toggle_pin_by_id(999_999), None);

        let tag_b = Staged::single_tag(tag("status:todo"));
        assert!(shelf.toggle_pin_staged(tag_b.clone()));
        assert!(shelf.is_staged_explicit(&tag_b));
        assert!(!shelf.toggle_pin_staged(tag_b.clone()));
        assert!(!shelf.is_staged_explicit(&tag_b));
        assert!(shelf.toggle_pin_staged(tag_b.clone()));
        assert!(shelf.is_staged_explicit(&tag_b));
    }

    #[test]
    fn stage_shelf_demote_staged_moves_matching_explicit_to_temp_top() {
        let mut shelf = StageShelf::default();
        let staged_tag = Staged::single_tag(tag("project:selector"));
        let staged_type = Staged::single_type(TagType::from("status"));
        let id = shelf.push_explicit(staged_tag.clone()).unwrap();
        shelf.record_temp(staged_type.clone());

        assert!(shelf.demote_staged(&staged_tag));
        assert!(!shelf.is_explicit(id));
        assert_eq!(shelf.temp()[0].id, id);
        assert_eq!(shelf.temp()[0].rank, STAGE_RANK_MAX);

        assert!(!shelf.demote_staged(&staged_tag));
        assert!(!shelf.demote_staged(&staged_type));
        assert!(!shelf.demote_staged(&Staged::single_tag(tag("missing:1"))));
    }

    #[test]
    fn staged_for_focus_maps_tag_type_and_stored_items() {
        let tag_item =
            crate::model::tags::virtual_tag_item(&tag("status:todo"));
        assert_eq!(
            staged_for_focus(std::slice::from_ref(&tag_item)),
            Some(Staged::single_tag(tag("status:todo")))
        );

        let type_item = crate::model::tags::virtual_type_item(
            &ttfm::TagType::from("project"),
        );
        let type_two = crate::model::tags::virtual_type_item(
            &ttfm::TagType::from("status"),
        );
        assert_eq!(
            staged_for_focus(std::slice::from_ref(&type_item)),
            Some(Staged::single_type(ttfm::TagType::from("project")))
        );
        assert_eq!(
            staged_for_focus(&[type_item, type_two]),
            Some(Staged::Types(vec![
                ttfm::TagType::from("project"),
                ttfm::TagType::from("status"),
            ]))
        );

        let mut file =
            ttfm::Item::new_empty(ItemId::Stored(5), ttfm::ItemKind::File);
        file.tags.push(
            TypedTag::new(ttfm::types::SType::Name, "main.rs"),
            ttfm::Origin::Builtin,
        );
        let mut file2 =
            ttfm::Item::new_empty(ItemId::Stored(6), ttfm::ItemKind::File);
        file2.tags.push(
            TypedTag::new(ttfm::types::SType::Name, "lib.rs"),
            ttfm::Origin::Builtin,
        );
        assert_eq!(
            staged_for_focus(std::slice::from_ref(&file)),
            Some(Staged::single_item(ItemId::Stored(5), "main.rs".into()))
        );
        assert_eq!(
            staged_for_focus(&[file, file2]),
            Some(Staged::Items(vec![
                (ItemId::Stored(5), "main.rs".into()),
                (ItemId::Stored(6), "lib.rs".into()),
            ]))
        );

        let tag_two = crate::model::tags::virtual_tag_item(&tag("status:done"));
        assert_eq!(
            staged_for_focus(&[tag_item, tag_two]),
            Some(Staged::Tags(vec![tag("status:todo"), tag("status:done")]))
        );
        assert_eq!(staged_for_focus(&[]), None);
    }

    #[test]
    fn stage_shelf_record_temp_moves_to_front_and_skips_explicit() {
        let mut shelf = StageShelf::default();
        let pinned = Staged::single_item(ItemId::Stored(1), "pin.rs".into());
        let pin_id = shelf.push_explicit(pinned.clone()).unwrap();

        let item = Staged::single_item(ItemId::Stored(2), "a.rs".into());
        shelf.record_temp(item.clone());
        assert_eq!(shelf.temp().len(), 1);
        let a_id = shelf.temp()[0].id;
        assert_eq!(shelf.temp()[0].staged, item);

        let kind = Staged::single_type(ttfm::TagType::from("project"));
        shelf.record_temp(kind.clone());
        assert_eq!(shelf.temp().len(), 2);
        assert_eq!(shelf.temp()[0].staged, kind);

        // Consecutive record_temp adds +10 (max 15); re-recording an older
        // temp entry also adds +10 and sorts it to front with same id.
        shelf.record_temp(kind.clone());
        assert_eq!(shelf.temp()[0].staged, kind);
        assert_eq!(shelf.temp()[0].rank, 15);
        shelf.record_temp(item.clone());
        assert_eq!(shelf.temp().len(), 2);
        assert_eq!(shelf.temp()[0].id, a_id);
        assert_eq!(shelf.temp()[0].staged, item);
        assert_eq!(shelf.temp()[0].rank, 15);

        // Recording an explicitly pinned or empty entry is a no-op.
        shelf.record_temp(pinned);
        shelf.record_temp(Staged::Items(Vec::new()));
        assert_eq!(shelf.explicit().len(), 1);
        assert_eq!(shelf.explicit()[0].id, pin_id);
        assert_eq!(shelf.temp().len(), 2);
    }

    #[test]
    fn stage_shelf_ranks_decay_sort_click_threshold_demote_and_zero_pruning() {
        let mut shelf = StageShelf::default();
        assert!(!shelf.keep_zero_rank());

        let s1 = Staged::single_item(ItemId::Stored(1), "one.rs".into());
        let s2 = Staged::single_item(ItemId::Stored(2), "two.rs".into());
        let s3 = Staged::single_item(ItemId::Stored(3), "three.rs".into());
        shelf.record_temp(s1.clone());
        let id1 = shelf.temp()[0].id;
        assert_eq!(shelf.temp()[0].rank, STAGE_RANK_INITIAL);

        shelf.record_temp(s2.clone());
        assert_eq!(shelf.temp().iter().find(|e| e.id == id1).unwrap().rank, 9);
        let id2 = shelf.temp().iter().find(|e| e.staged == s2).unwrap().id;
        assert_eq!(
            shelf.click_stage(id2),
            StageClickOutcome::BoostedAndOpen { new_rank: 15 }
        );

        // Clicking a low-rank entry (< 10) jumps to 13 without opening.
        assert_eq!(
            shelf.click_stage(id1),
            StageClickOutcome::BoostedOnly { new_rank: 13 }
        );
        assert_eq!(shelf.temp().iter().find(|e| e.id == id1).unwrap().rank, 13);
        assert_eq!(shelf.last_boosted().map(|(id, _)| id), Some(id1));

        // Clicking at rank >= 10 lifts to 15 and opens.
        assert_eq!(
            shelf.click_stage(id1),
            StageClickOutcome::BoostedAndOpen { new_rank: 15 }
        );
        assert_eq!(
            shelf.click_stage(id1),
            StageClickOutcome::BoostedAndOpen { new_rank: 15 }
        );
        assert_eq!(shelf.click_stage(999_999), StageClickOutcome::Missing);

        // Pinned entries return OpenPinned and demote to temp[0] at rank 15.
        assert!(shelf.promote_by_id(id1));
        assert_eq!(shelf.click_stage(id1), StageClickOutcome::OpenPinned);
        assert!(shelf.demote_by_id(id1));
        assert_eq!(shelf.temp()[0].id, id1);
        assert_eq!(shelf.temp()[0].rank, STAGE_RANK_MAX);

        // Default mode removes entries reaching rank 0 (10 decays from 10).
        shelf.record_temp(s3.clone());
        let id3 = shelf.temp().iter().find(|e| e.staged == s3).unwrap().id;
        for n in 10..20 {
            shelf.record_temp(Staged::single_item(
                ItemId::Stored(n),
                format!("f{n}.rs"),
            ));
        }
        assert!(shelf.get(id3).is_none());

        // keep_zero_rank preserves rank 0, and turning it back off prunes them.
        shelf.set_keep_zero_rank(true);
        shelf.record_temp(s3.clone());
        let id3_kept = shelf.temp().iter().find(|e| e.staged == s3).unwrap().id;
        for n in 20..30 {
            shelf.record_temp(Staged::single_item(
                ItemId::Stored(n),
                format!("f{n}.rs"),
            ));
        }
        assert_eq!(
            shelf.temp().iter().find(|e| e.id == id3_kept).unwrap().rank,
            0
        );
        shelf.set_keep_zero_rank(false);
        assert!(shelf.get(id3_kept).is_none());
    }

    #[test]
    fn or_query_helpers_and_selection_set_remove() {
        use crate::model::query::STAR_QUERY;

        assert_eq!(tags_or_query(&[]), STAR_QUERY);
        assert_eq!(
            tags_or_query(&[tag("status:todo"), tag("project:\"two words\"")]),
            "status:todo | project:\"two words\""
        );
        assert_eq!(types_or_query(&[]), STAR_QUERY);
        assert_eq!(
            types_or_query(&[
                TagType::from("project"),
                TagType::from("status")
            ]),
            "project: | status:"
        );

        let mut sel = TagSelection::default();
        sel.set_items(vec![
            tag("project:selector"),
            tag("status:todo"),
            tag("project:selector"),
        ]);
        assert_eq!(sel.items(), &[tag("project:selector"), tag("status:todo")]);
        assert!(sel.remove(&tag("project:selector")));
        assert!(!sel.remove(&tag("project:selector")));
        assert_eq!(sel.items(), &[tag("status:todo")]);
    }

    #[test]
    fn stage_expanded_height_and_drag_clamp_bounds() {
        assert_eq!(stage_expanded_height(700, None), 296);
        assert_eq!(stage_expanded_height(0, None), 160);
        assert_eq!(stage_expanded_height(700, Some(20)), 100);
        assert_eq!(stage_expanded_height(700, Some(900)), 486);

        assert_eq!(dragged_stage_height(200, -40.0, 700), 240);
        assert_eq!(dragged_stage_height(200, 40.0, 700), 160);
        assert_eq!(dragged_stage_height(200, 500.0, 700), 100);
        assert_eq!(dragged_stage_height(200, -500.0, 700), 486);
    }

    #[test]
    fn stage_hover_unmute_distance_threshold() {
        assert!(!should_clear_stage_hover_mute(None, (10.0, 20.0)));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (10.0, 20.0)
        ));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (13.0, 20.0)
        ));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (12.0, 22.0)
        ));
        assert!(should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (13.1, 20.0)
        ));
        assert!(should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (12.5, 22.5)
        ));
        assert!(!should_clear_stage_hover_mute(
            Some((10.0, 20.0)),
            (f64::NAN, 20.0)
        ));
    }

    #[test]
    fn stage_shelf_records_boost_for_adds_updates_ranks_pins_and_mute_flag() {
        let mut shelf = StageShelf::default();
        let s1 = Staged::single_item(ItemId::Stored(1), "one.rs".into());
        let s2 = Staged::single_item(ItemId::Stored(2), "two.rs".into());

        // New temp insertion records boost without muting hover.
        shelf.record_temp(s1.clone());
        let id1 = shelf.temp()[0].id;
        let b1 = shelf.last_boosted().expect("boost on temp insert");
        assert_eq!(b1.0, id1);
        assert!(!shelf.last_boost_mutes_hover());

        // Re-hitting existing temp boosts rank and updates boost seq.
        shelf.record_temp(s1.clone());
        let b2 = shelf.last_boosted().expect("boost on temp rank add");
        assert_eq!(b2.0, id1);
        assert!(b2.1 > b1.1);
        assert!(!shelf.last_boost_mutes_hover());

        // Active selection change records boost; identical resync does not.
        shelf.sync_selected_items(vec![(ItemId::Stored(2), "two.rs".into())]);
        let b3 = shelf.last_boosted().expect("boost on active insert");
        let id2 = b3.0;
        assert!(!shelf.last_boost_mutes_hover());
        shelf.sync_selected_items(vec![(ItemId::Stored(2), "two.rs".into())]);
        assert_eq!(shelf.last_boosted(), Some(b3));

        shelf.sync_selected_items(vec![
            (ItemId::Stored(2), "two.rs".into()),
            (ItemId::Stored(3), "three.rs".into()),
        ]);
        let b4 = shelf.last_boosted().expect("boost on active stack update");
        assert_eq!(b4.0, id2);
        assert!(b4.1 > b3.1);
        assert!(!shelf.last_boost_mutes_hover());

        // Explicit pin insert, re-push, promote, and demote all record boost.
        let pin_id = shelf.push_explicit(s2).expect("pin insert");
        let b5 = shelf.last_boosted().expect("boost on pin insert");
        assert_eq!(b5.0, pin_id);
        assert!(!shelf.last_boost_mutes_hover());

        assert_eq!(
            shelf.push_explicit(Staged::single_item(
                ItemId::Stored(2),
                "two.rs".into()
            )),
            Some(pin_id)
        );
        let b6 = shelf.last_boosted().expect("boost on pin re-push");
        assert_eq!(b6.0, pin_id);
        assert!(b6.1 > b5.1);
        assert!(!shelf.last_boost_mutes_hover());

        assert!(shelf.promote_by_id(id1));
        let b7 = shelf.last_boosted().expect("boost on promote");
        assert_eq!(b7.0, id1);
        assert!(b7.1 > b6.1);
        assert!(!shelf.last_boost_mutes_hover());

        assert!(shelf.demote_by_id(id1));
        let b8 = shelf.last_boosted().expect("boost on demote");
        assert_eq!(b8.0, id1);
        assert!(b8.1 > b7.1);
        assert!(!shelf.last_boost_mutes_hover());

        // click_stage is the only path that sets hover-mute to true.
        assert_eq!(
            shelf.click_stage(id1),
            StageClickOutcome::BoostedAndOpen { new_rank: 15 }
        );
        assert!(shelf.last_boost_mutes_hover());
    }
}
