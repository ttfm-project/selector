use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::cut::{CutEntry, CutKind};
use super::listing::sync_wrap_compaction;
use super::mode_model::{
    attached_types_for_filter, selected_tags_heading, selected_types_heading,
    sort_attached_tags_for_filter,
};
use super::selection::{selectable_tag_chip, ChipEntry, TagChipSpec};
use super::tag_editor::TagInlineEditor;
use super::{replaced, tag_chip_classes, ShownAttached, Side};
use crate::domain::db::TagFilter;
use crate::domain::tags::{
    can_replace_tag, can_untag, format_tag_display, format_tag_label,
    is_meta_wildcard_tag,
};
use crate::kit::dnd::{self, Origin, Zone};
use crate::kit::identicon::CompactTagChip;
use crate::kit::{clear, set_class, tag_menu};

impl Side {
    fn attached_chip(&self, tag: &TypedTag, count: usize, of: usize) {
        let tag_type = tag.tag_type();
        let removable = can_untag(&tag_type);
        let (base_class, unremovable) = tag_chip_classes(tag, removable);
        let prefix = format!("{tag_type}:");
        let label_text = format_tag_label(tag);
        let display = format_tag_display(tag);
        let suffix = (count < of).then(|| format!(" ({count}/{of})"));
        let text = match &suffix {
            Some(tail) => format!("{display}{tail}"),
            None => display,
        };
        let shown_text = self.modes.effective_func().display_chip(&text);
        let attached = selectable_tag_chip(
            TagChipSpec {
                prefix: Some(&prefix),
                label_text: &label_text,
                suffix: suffix.as_deref(),
                full_display: &shown_text,
                tooltip: &shown_text,
                base_class,
                tag,
                origin: Origin::Inspector,
            },
            &self.tag_ctrl,
            &self.attached_keys,
        );
        let root = &attached.root;
        set_class(root, "tag-chip-unremovable", unremovable);
        let zone = Zone::Chip(tag.clone(), Origin::Inspector);
        dnd::drop_target(root, &self.shell.tx, move || zone.clone());
        tag_menu(root, &self.shell, tag.clone(), Origin::Inspector, removable);
        self.attached.append(root);
        self.attached_chips.borrow_mut().push(ChipEntry {
            tag: tag.clone(),
            compact: attached,
            base_class,
            base_display: text.clone(),
            base_tooltip: text,
        });
    }

    pub(super) fn sync_tag_compaction(&self) {
        sync_wrap_compaction(
            &self.tags_scroll,
            &self.tag_ctrl.chips.borrow(),
            &self.tags_width,
            true,
        );
        let (sc, ch, lw) = (
            self.tags_scroll.clone(),
            self.tag_ctrl.chips.clone(),
            self.tags_width.clone(),
        );
        glib::idle_add_local_once(move || {
            sync_wrap_compaction(&sc, &ch.borrow(), &lw, true);
        });
    }

    fn find_chip_for_edit(
        &self,
        tag: &TypedTag,
        origin: Origin,
    ) -> Option<CompactTagChip> {
        let find_in = |chips: &RefCell<Vec<ChipEntry>>, visible_only: bool| {
            chips
                .borrow()
                .iter()
                .find(|e| {
                    &e.tag == tag
                        && (!visible_only || e.compact.root.get_visible())
                })
                .map(|e| e.compact.clone())
        };
        match origin {
            Origin::Inspector => find_in(&self.attached_chips, false),
            _ if self.modes.is_grouped_mode() => {
                find_in(&self.grouped_tag_chips, true)
                    .or_else(|| find_in(&self.attached_chips, false))
            }
            _ => find_in(&self.tags.chips, true)
                .or_else(|| find_in(&self.attached_chips, false)),
        }
    }

    #[cfg(test)]
    pub fn is_editing_tag(&self) -> bool {
        self.editing.borrow().is_some()
    }

    pub fn cancel_inline_edit(&self) {
        let active = self.editing.borrow_mut().take();
        if let Some(ed) = active {
            ed.cancel();
        }
    }

    pub fn start_inline_edit(&self, tag: &TypedTag, origin: Origin) -> bool {
        if self.modes.is_preview_readonly()
            || is_meta_wildcard_tag(tag)
            || !can_replace_tag(&tag.tag_type())
        {
            return false;
        }
        self.cancel_inline_edit();
        let chip = self.find_chip_for_edit(tag, origin);
        let editing_ref = Rc::downgrade(&self.editing);
        let slot = self.floating_editor_slot.downgrade();
        let chip_finish = chip.as_ref().map(|c| c.downgrade());
        let finish: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(ed_cell) = editing_ref.upgrade() {
                ed_cell.borrow_mut().take();
            }
            if let Some(c) = &chip_finish {
                c.clear_inline_editor();
            }
            if let Some(slot) = slot.upgrade() {
                clear(&slot);
                slot.set_visible(false);
            }
        });
        let editor = TagInlineEditor::new(
            &self.shell,
            self.completer.clone(),
            tag.clone(),
            origin,
            finish,
        );
        if let Some(c) = chip {
            c.set_inline_editor(Some(editor.root.upcast_ref()));
        } else {
            clear(&self.floating_editor_slot);
            self.floating_editor_slot.append(&editor.root);
            self.floating_editor_slot.set_visible(true);
        }
        self.editing.replace(Some(editor.clone()));
        editor.focus_initial();
        true
    }

    pub fn start_edit_selected_tag(&self) -> bool {
        if self.modes.is_type_mode() || self.modes.is_preview_readonly() {
            return false;
        }
        let selected = self.tag_ctrl.selection.borrow().items().to_vec();
        let [tag] = selected.as_slice() else {
            return false;
        };
        let in_attached =
            self.attached_chips.borrow().iter().any(|e| &e.tag == tag);
        let origin = if in_attached {
            Origin::Inspector
        } else {
            Origin::Library
        };
        self.start_inline_edit(tag, origin)
    }

    fn sync_attached_layout(&self) {
        self.attached_collapse.sync();
        let collapse = self.attached_collapse.clone();
        glib::idle_add_local_once(move || collapse.sync());
        if self.attached.width() == 0 && !self.attached_tick_pending.get() {
            self.attached_tick_pending.set(true);
            let collapse_tick = Rc::downgrade(&self.attached_collapse);
            let pending = Rc::downgrade(&self.attached_tick_pending);
            let ticks = std::cell::Cell::new(0u8);
            self.attached.add_tick_callback(move |w, _| {
                let clear_pending = || {
                    if let Some(flag) = pending.upgrade() {
                        flag.set(false);
                    }
                };
                let Some(collapse) = collapse_tick.upgrade() else {
                    clear_pending();
                    return glib::ControlFlow::Break;
                };
                if !collapse.selected_tag_box.is_visible()
                    || !collapse.selected_tag_section.is_expanded()
                {
                    clear_pending();
                    return glib::ControlFlow::Break;
                }
                collapse.sync();
                let count = ticks.get() + 1;
                ticks.set(count);
                if w.width() > 0 || count >= 4 {
                    clear_pending();
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
        }
    }

    pub(super) fn sync_attached(
        &self,
        targets: usize,
        tags: &[(TypedTag, usize)],
    ) {
        self.selected_tag_overlay.set_visible(targets > 0);
        self.selected_tag_box.set_visible(targets > 0);
        if targets == 0 {
            self.attached_collapse.expanded.set(false);
        }
        let filter = self.finder.filter();
        if self.modes.is_type_mode() {
            let (filtered, total) = if targets == 0 {
                (Vec::new(), 0)
            } else {
                let total =
                    attached_types_for_filter(tags, &TagFilter::default())
                        .len();
                (attached_types_for_filter(tags, &filter), total)
            };
            let heading = selected_types_heading(
                targets,
                filtered.len(),
                total,
                !filter.is_empty(),
            );
            self.selected_tag_section.set_label(Some(&heading));
            if !replaced(
                &self.shown_attached,
                ShownAttached::Types(targets, filtered.clone()),
            ) {
                self.type_ctrl.sync_styles();
                self.attached_collapse.sync();
                return;
            }
            self.attached_collapse.expanded.set(false);
            self.cancel_inline_edit();
            self.attached.remove_all();
            self.attached_chips.borrow_mut().clear();
            self.attached_type_chips.borrow_mut().clear();
            for entry in &filtered {
                let chip = self.type_chip(&self.attached, entry);
                self.attached_type_chips.borrow_mut().push(chip);
            }
            self.attached_keys.borrow_mut().clear();
            let next_keys: Vec<TagType> =
                filtered.iter().map(|e| e.tag_type.clone()).collect();
            if *self.attached_type_keys.borrow() != next_keys {
                *self.attached_type_keys.borrow_mut() = next_keys.clone();
                self.tags.sync_excluded_types(&next_keys);
            }
            self.rebuild_type_chips();
            self.type_ctrl.retain_visible();
            self.sync_attached_layout();
            return;
        }

        let mut filtered: Vec<(TypedTag, usize)> = if targets == 0 {
            Vec::new()
        } else {
            tags.iter()
                .filter(|(tag, _)| filter.admits(tag))
                .cloned()
                .collect()
        };
        sort_attached_tags_for_filter(&mut filtered, &filter);
        let heading = selected_tags_heading(
            targets,
            filtered.len(),
            tags.len(),
            !filter.is_empty(),
        );
        self.selected_tag_section.set_label(Some(&heading));
        if !replaced(
            &self.shown_attached,
            ShownAttached::Tags(targets, filtered.clone()),
        ) {
            self.tag_ctrl.sync_styles();
            self.attached_collapse.sync();
            return;
        }
        self.attached_collapse.expanded.set(false);
        self.cancel_inline_edit();
        self.attached.remove_all();
        self.attached_chips.borrow_mut().clear();
        self.attached_type_chips.borrow_mut().clear();
        for (tag, count) in &filtered {
            self.attached_chip(tag, *count, targets);
        }
        self.attached_type_keys.borrow_mut().clear();
        let next_keys: Vec<TypedTag> =
            filtered.iter().map(|(tag, _)| tag.clone()).collect();
        if *self.attached_keys.borrow() != next_keys {
            *self.attached_keys.borrow_mut() = next_keys.clone();
            self.tags.sync_excluded_tags(&next_keys);
            for entry in self.grouped_tag_chips.borrow().iter() {
                let visible = !next_keys.contains(&entry.tag);
                if entry.compact.root.get_visible() != visible {
                    entry.compact.root.set_visible(visible);
                }
            }
        }
        self.rebuild_tag_chips();
        self.tag_ctrl.retain_visible();
        self.sync_tag_compaction();
        self.sync_attached_layout();
    }

    pub fn add_cut_types(&self, types: Vec<TagType>) -> Option<u64> {
        if types.is_empty() {
            return None;
        }
        let id = self.next_cut_id.get().wrapping_add(1);
        self.next_cut_id.set(id);
        self.cut_types.borrow_mut().push(CutEntry {
            id,
            kind: CutKind::Types(types),
        });
        self.rebuild_cut_type_chips();
        Some(id)
    }

    pub fn add_cut_operand(&self, operand: String) -> Option<u64> {
        if operand.trim().is_empty() {
            return None;
        }
        let id = self.next_cut_id.get().wrapping_add(1);
        self.next_cut_id.set(id);
        self.cut_types.borrow_mut().push(CutEntry {
            id,
            kind: CutKind::Operand(operand),
        });
        self.rebuild_cut_type_chips();
        Some(id)
    }

    pub fn remove_cut_type(&self, id: u64) -> bool {
        let mut list = self.cut_types.borrow_mut();
        let before = list.len();
        list.retain(|entry| entry.id != id);
        let removed = list.len() != before;
        drop(list);
        if removed {
            self.rebuild_cut_type_chips();
        }
        removed
    }

    fn rebuild_cut_type_chips(&self) {
        self.cut_types_flow.remove_all();
        let entries = self.cut_types.borrow().clone();
        self.cut_type_box.set_visible(!entries.is_empty());
        for entry in &entries {
            let chip =
                super::cut::build_cut_chip(entry, &self.shell, &self.modes);
            self.cut_types_flow.append(&chip);
        }
    }
}
