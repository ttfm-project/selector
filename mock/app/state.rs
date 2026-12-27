use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use ttfm::types::ItemId;
use ttfm::Item;

use crate::stage::StagedItem;

pub type Outcome = Result<(), String>;

#[derive(Clone, Default)]
pub(crate) struct AppMode {
    pub(crate) focus: Rc<Cell<bool>>,
    pub(crate) delete_preview: Rc<Cell<bool>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LoadedQuery {
    pub(crate) query: String,
    pub(crate) order: Vec<ttfm::types::Order>,
    pub(crate) db_epoch: u64,
}

impl LoadedQuery {
    pub(crate) fn matches(
        &self,
        query: &str,
        order: &[ttfm::types::Order],
        db_epoch: u64,
    ) -> bool {
        self.query == query && self.order == order && self.db_epoch == db_epoch
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AllSelection {
    pub(crate) active: bool,
    pub(crate) total: usize,
    pub(crate) excluded: HashSet<ItemId>,
    pub(crate) query: String,
    pub(crate) db_epoch: u64,
    pub(crate) all_items: Option<Vec<StagedItem>>,
}

impl AllSelection {
    #[cfg(test)]
    pub(crate) fn activate(&mut self, total: usize) {
        self.activate_for(String::new(), 0, total, None);
    }

    pub(crate) fn activate_for(
        &mut self,
        query: String,
        db_epoch: u64,
        total: usize,
        all_items: Option<Vec<StagedItem>>,
    ) {
        self.active = total > 0;
        self.total = total;
        self.excluded.clear();
        self.query = query;
        self.db_epoch = db_epoch;
        self.all_items = all_items;
    }

    pub(crate) fn is_valid_for(&self, query: &str, db_epoch: u64) -> bool {
        self.active && self.query == query && self.db_epoch == db_epoch
    }

    pub(crate) fn resolved_ids(&self) -> Option<Vec<ItemId>> {
        self.all_items.as_ref().map(|items| {
            items
                .iter()
                .filter(|item| !self.excluded.contains(&item.id))
                .map(|item| item.id)
                .collect()
        })
    }

    pub(crate) fn resolved_items(&self) -> Option<Vec<StagedItem>> {
        self.all_items.as_ref().map(|items| {
            items
                .iter()
                .filter(|item| !self.excluded.contains(&item.id))
                .cloned()
                .collect()
        })
    }

    pub(crate) fn clear(&mut self) {
        self.active = false;
        self.total = 0;
        self.excluded.clear();
        self.query.clear();
        self.db_epoch = 0;
        self.all_items = None;
    }

    pub(crate) fn sync_loaded(
        &mut self,
        loaded: &[Item],
        selected_loaded: &[ItemId],
    ) {
        if !self.active {
            return;
        }
        let sel: HashSet<ItemId> = selected_loaded.iter().copied().collect();
        for item in loaded {
            if sel.contains(&item.id) {
                self.excluded.remove(&item.id);
            } else {
                self.excluded.insert(item.id);
            }
        }
        if self.effective_count(selected_loaded.len()) == 0 {
            self.clear();
        }
    }

    pub(crate) fn effective_count(&self, selected_loaded_len: usize) -> usize {
        if self.active {
            self.total.saturating_sub(self.excluded.len())
        } else {
            selected_loaded_len
        }
    }

    #[cfg(test)]
    pub(crate) fn is_unexcluded_all(&self) -> bool {
        self.active && self.excluded.is_empty()
    }
}
