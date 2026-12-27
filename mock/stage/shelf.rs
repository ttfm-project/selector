//! Pure stage shelf state, ranking rules, and layout geometry (no DB or GTK).

use ttfm::types::ItemId;
use ttfm::{Item, ItemKind, TagType, TypedTag};

use crate::domain::dnd::{Origin, Payload};
use crate::domain::identicon::parse_always_icon_tag_text;
use crate::domain::tags::{
    definition_key, format_tag_display, format_tag_label, is_dir, item_title,
    parse_tag_title, tag_text,
};
use crate::query_bar::STAR_QUERY;

pub type StageId = u64;

/// Metadata cached on a staged item so chips render without querying `Db`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedItem {
    pub id: ItemId,
    pub title: String,
    pub is_dir: bool,
}

impl StagedItem {
    pub fn new(id: ItemId, title: String, is_dir: bool) -> Self {
        Self { id, title, is_dir }
    }

    pub fn from_item(item: &Item) -> Self {
        Self {
            id: item.id,
            title: item_title(item),
            is_dir: is_dir(item),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Staged {
    Items(Vec<StagedItem>),
    Tags(Vec<TypedTag>),
    Types(Vec<TagType>),
}

impl Staged {
    #[cfg(test)]
    pub fn single_item(id: ItemId, title: String) -> Self {
        Self::Items(vec![StagedItem::new(id, title, false)])
    }

    #[cfg(test)]
    pub fn single_dir(id: ItemId, title: String) -> Self {
        Self::Items(vec![StagedItem::new(id, title, true)])
    }

    #[cfg(test)]
    pub fn single_tag(tag: TypedTag) -> Self {
        Self::Tags(vec![tag])
    }

    #[cfg(test)]
    pub fn single_type(tag_type: TagType) -> Self {
        Self::Types(vec![tag_type])
    }

    /// Return the hover drop badge label when staging a single stored dir.
    pub fn single_dir_drop_badge(&self) -> Option<String> {
        let Self::Items(items) = self else {
            return None;
        };
        let [only] = items.as_slice() else {
            return None;
        };
        (only.id.is_stored() && only.is_dir)
            .then(|| format!("{} へ移動 / コピー", only.title))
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
                [only] => only.title.clone(),
                [first, rest @ ..] => {
                    format!("{} (+{})", first.title, rest.len())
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
        let item_parts = |title: &str, suffix: Option<String>| {
            if let Some((prefix, lbl)) = parse_always_icon_tag_text(title) {
                (Some(prefix.to_string()), lbl.to_string(), suffix)
            } else {
                (None, title.to_string(), suffix)
            }
        };
        match self {
            Self::Items(items) => match items.as_slice() {
                [] => None,
                [only] => Some(item_parts(&only.title, None)),
                [first, rest @ ..] => Some(item_parts(
                    &first.title,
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
                .map(|item| item.title.as_str())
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
                .any(|item| item.title.to_ascii_lowercase().contains(&needle)),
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
                let ids = items.iter().map(|item| item.id).collect();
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
            .any(|item| right.iter().any(|r| r.id == item.id)),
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
        Staged::Items(items) if member < items.len() => {
            items.remove(member).title
        }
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
            items.retain(|item| existing.contains(&item.id));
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

    pub fn sync_selected_items(&mut self, items: Vec<StagedItem>) {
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
            for item in items {
                if !ids.contains(&item.id) {
                    ids.push(item.id);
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
            let entries: Vec<StagedItem> = many
                .iter()
                .filter(|item| item.id.is_stored())
                .map(StagedItem::from_item)
                .collect();
            (!entries.is_empty()).then_some(Staged::Items(entries))
        }
    }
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

/// Map a 0..=15 stage rank onto CSS opacity classes (rank <= 7 shares 7).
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
