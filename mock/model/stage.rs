mod entry;

use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

pub use self::entry::{
    StageClickOutcome, StageEntry, StageId, Staged, STAGE_RANK_ADD,
    STAGE_RANK_COLLAPSED_MIN, STAGE_RANK_INITIAL, STAGE_RANK_MAX,
    STAGE_RANK_OPEN_THRESHOLD, STAGE_RANK_RESCUE_TARGET,
};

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

mod selection;

pub use self::selection::{
    dragged_stage_height, is_collapsed_stage_visible, rects_overlap,
    should_clear_stage_hover_mute, stage_expanded_height,
    stage_temp_rank_class, staged_for_focus, tags_or_query, tags_query,
    types_or_query, visible_stage_chip_count, ChipSelection, Rect,
    TagSelection, TypeSelection, STAGE_BAR_HEIGHT, STAGE_EXPANDED_MIN_HEIGHT,
    STAGE_RESIZE_HANDLE_HEIGHT, STAGE_RESIZE_HANDLE_MARGIN,
};

#[cfg(test)]
mod tests;
