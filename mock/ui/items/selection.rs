use std::collections::HashSet;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::ItemId;

use super::super::set_class;
use super::input::sync_checkbox_subtree;
use super::{shift_after_key, Items};

impl Items {
    pub fn selected(&self) -> Vec<ItemId> {
        self.shared.selected()
    }

    pub fn toggle_selected(&self, position: u32) {
        self.shared.clear_rubberband_base();
        let selection = &self.shared.selection;
        if selection.is_selected(position) {
            selection.unselect_item(position);
        } else {
            selection.select_item(position, false);
            self.shared.selection_anchor.set(Some(position));
        }
    }

    pub fn select_only(&self, position: u32) {
        self.shared.clear_rubberband_base();
        self.shared.selection.select_item(position, true);
        self.shared.selection_anchor.set(Some(position));
    }

    pub fn select_range_to(&self, position: u32) {
        self.shared.clear_rubberband_base();
        let anchor = self
            .shared
            .selection_anchor
            .get()
            .or_else(|| {
                let chosen = self.shared.selection.selection();
                (!chosen.is_empty()).then(|| chosen.nth(0))
            })
            .unwrap_or(position);
        let lo = anchor.min(position);
        let hi = anchor.max(position);
        self.shared.selection.select_range(lo, hi - lo + 1, false);
    }

    pub fn select_ids_add(&self, ids: &[ItemId]) -> usize {
        self.shared.clear_rubberband_base();
        let mut added = 0usize;
        let mut first_pos = None;
        for (pos, item) in self.shared.items().enumerate() {
            if ids.contains(&item.id) {
                let pos_u32 = pos as u32;
                self.shared.selection.select_item(pos_u32, false);
                first_pos.get_or_insert(pos_u32);
                added += 1;
            }
        }
        if self.shared.selection_anchor.get().is_none() {
            self.shared.selection_anchor.set(first_pos);
        }
        added
    }

    pub fn clear_selection(&self) {
        self.shared.clear_rubberband_base();
        self.shared.selection_anchor.set(None);
        self.shared.programmatic_selection.set(true);
        self.shared.selection.unselect_all();
        self.shared.programmatic_selection.set(false);
    }

    pub fn select_all(&self) {
        self.shared.programmatic_selection.set(true);
        self.shared.selection.select_all();
        self.shared.programmatic_selection.set(false);
    }

    pub fn select_all_except(&self, excluded: &HashSet<ItemId>) {
        self.shared.clear_rubberband_base();
        let n = self.shared.store.n_items();
        if n == 0 {
            return;
        }
        let selected = gtk::Bitset::new_empty();
        for (pos, item) in self.shared.items().enumerate() {
            if !excluded.contains(&item.id) {
                selected.add(pos as u32);
            }
        }
        let mask = gtk::Bitset::new_range(0, n);
        self.shared.programmatic_selection.set(true);
        self.shared.selection.set_selection(&selected, &mask);
        self.shared.programmatic_selection.set(false);
    }

    pub fn select_range(&self, start: u32, count: u32) {
        if count > 0 {
            self.shared.programmatic_selection.set(true);
            self.shared.selection.select_range(start, count, false);
            self.shared.programmatic_selection.set(false);
        }
    }

    pub fn bind_modifier_keys(&self, window: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let c_mod = self.shift_cursor.clone();
        keys.connect_modifiers(move |_, mods| {
            c_mod.set_shift(mods.contains(gdk::ModifierType::SHIFT_MASK));
            glib::Propagation::Proceed
        });
        let c_press = self.shift_cursor.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            c_press.set_shift(shift_after_key(key, mods, true));
            glib::Propagation::Proceed
        });
        let c_rel = self.shift_cursor.clone();
        keys.connect_key_released(move |_, key, _, mods| {
            c_rel.set_shift(shift_after_key(key, mods, false));
        });
        window.add_controller(keys);
        if let Some(win) = window.dynamic_cast_ref::<gtk::Window>() {
            let c_act = self.shift_cursor.clone();
            win.connect_is_active_notify(move |w| {
                if !w.is_active() {
                    c_act.set_shift(false);
                }
            });
        }
    }

    pub(super) fn sync_trash_checkboxes(&self, trash_mode: bool) {
        let prev = self.shared.trash_mode.replace(trash_mode);
        if prev != trash_mode {
            self.shared.non_trash_rubberband.set(false);
            let next_gen = self.shared.non_trash_rb_gen.get().wrapping_add(1);
            self.shared.non_trash_rb_gen.set(next_gen);
        }
        if !trash_mode {
            self.shared.clear_rubberband_base();
        }
        self.shift_cursor.sync();
        set_class(&self.stack, "trash-mode", trash_mode);
        if !trash_mode && !prev {
            return;
        }
        let selected: HashSet<String> = self
            .selected()
            .into_iter()
            .map(|id| id.to_string())
            .collect();
        sync_checkbox_subtree(self.grid.upcast_ref(), trash_mode, &selected);
        sync_checkbox_subtree(self.column.upcast_ref(), trash_mode, &selected);
    }
}
