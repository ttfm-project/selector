use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::SType;
use ttfm::{TagType, TypedTag};

use super::cut::{CutEntry, CutKind};
use super::listing::sync_wrap_compaction;
use super::mode_model::{
    attached_types_for_filter, format_inspector_heading,
    sort_attached_tags_for_filter,
};
use super::selection::{selectable_tag_chip, ChipEntry, TagChipSpec};
use super::tag_editor::{TagInlineEditor, TypeInlineEditor};
use super::{replaced, tag_chip_classes, ShownAttached, Side};
use crate::domain::tags::{
    can_delete_library_type, can_replace_tag, can_untag, format_tag_display,
    format_tag_label, is_meta_wildcard_tag,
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
        let active_ty = self.editing_type.borrow_mut().take();
        if let Some(ed) = active_ty {
            ed.cancel();
        }
    }

    pub fn start_inline_edit(
        &self,
        tag: &TypedTag,
        origin: Origin,
        label_only: bool,
    ) -> bool {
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
            label_only,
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

    fn find_type_chip_for_edit(
        &self,
        tag_type: &TagType,
    ) -> Option<(gtk::Box, gtk::Label)> {
        if self.modes.is_grouped_mode() {
            if let Some((_, w, lbl)) = self
                .grouped_type_chips
                .borrow()
                .iter()
                .find(|(t, w, _)| t == tag_type && w.get_visible())
            {
                return Some((w.clone(), lbl.clone()));
            }
        }
        if let Some(entry) = self
            .attached_type_chips
            .borrow()
            .iter()
            .find(|e| &e.tag_type == tag_type && e.widget.get_visible())
        {
            return Some((entry.widget.clone(), entry.label.clone()));
        }
        self.tags
            .type_chips
            .borrow()
            .iter()
            .find(|e| &e.tag_type == tag_type && e.widget.get_visible())
            .map(|e| (e.widget.clone(), e.label.clone()))
    }

    pub fn start_type_inline_edit(&self, tag_type: &TagType) -> bool {
        if self.modes.is_preview_readonly()
            || !can_delete_library_type(tag_type)
        {
            return false;
        }
        self.cancel_inline_edit();
        let target = self.find_type_chip_for_edit(tag_type);
        let editing_ref = Rc::downgrade(&self.editing_type);
        let slot = self.floating_editor_slot.downgrade();
        let target_finish =
            target.as_ref().map(|(w, l)| (w.downgrade(), l.downgrade()));
        let finish: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(ed_cell) = editing_ref.upgrade() {
                ed_cell.borrow_mut().take();
            }
            if let Some((w_ref, l_ref)) = &target_finish {
                if let (Some(w), Some(l)) = (w_ref.upgrade(), l_ref.upgrade()) {
                    w.remove_css_class("tag-chip-editing");
                    let mut child = w.first_child();
                    while let Some(c) = child {
                        child = c.next_sibling();
                        if c != *l.upcast_ref::<gtk::Widget>() {
                            w.remove(&c);
                        }
                    }
                    l.set_visible(true);
                }
            }
            if let Some(slot) = slot.upgrade() {
                clear(&slot);
                slot.set_visible(false);
            }
        });
        let editor = TypeInlineEditor::new(
            &self.shell,
            self.completer.clone(),
            tag_type.clone(),
            finish,
        );
        if let Some((w, l)) = target {
            w.add_css_class("tag-chip-editing");
            l.set_visible(false);
            w.append(&editor.root);
        } else {
            clear(&self.floating_editor_slot);
            self.floating_editor_slot.append(&editor.root);
            self.floating_editor_slot.set_visible(true);
        }
        self.editing_type.replace(Some(editor.clone()));
        editor.focus_initial();
        true
    }

    pub fn selected_single_tag_for_edit(&self) -> Option<(TypedTag, Origin)> {
        if self.modes.is_type_mode() || self.modes.is_preview_readonly() {
            return None;
        }
        let selected = self.tag_ctrl.selection.borrow().items().to_vec();
        let [tag] = selected.as_slice() else {
            return None;
        };
        let in_attached =
            self.attached_chips.borrow().iter().any(|e| &e.tag == tag);
        let origin = if in_attached {
            Origin::Inspector
        } else {
            Origin::Library
        };
        Some((tag.clone(), origin))
    }

    pub fn start_edit_selected_tag(&self) -> bool {
        let Some((tag, origin)) = self.selected_single_tag_for_edit() else {
            return false;
        };
        let label_only =
            origin == Origin::Library && self.modes.is_grouped_mode();
        self.start_inline_edit(&tag, origin, label_only)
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
        let show_frame = targets > 0 && !self.card_tag_area_active.get();
        self.selected_tag_overlay.set_visible(show_frame);
        self.selected_tag_box.set_visible(show_frame);
        if !show_frame {
            self.attached_collapse.expanded.set(false);
        }
        let fallback_name = tags
            .iter()
            .find(|(t, _)| t.tag_type() == TagType::Base(SType::Name))
            .map(|(t, _)| t.label.as_str());
        let stored_title = self.inspector_title.borrow().clone();
        let heading = format_inspector_heading(
            stored_title.as_deref().or(fallback_name.as_deref()),
            targets,
        );
        self.selected_tag_heading.set_text(&heading);
        self.selected_tag_heading.set_tooltip_text(
            (!heading.is_empty()).then_some(heading.as_str()),
        );
        let filter = self.finder.filter();
        if self.modes.is_type_mode() {
            self.attached.set_single_per_row(false);
            let filtered = if targets == 0 {
                Vec::new()
            } else {
                attached_types_for_filter(tags, &filter, |ty| {
                    self.catalog.type_rank(ty)
                })
            };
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
            self.rebuild_type_chips();
            self.type_ctrl.retain_visible();
            self.sync_attached_layout();
            return;
        }

        self.attached.set_single_per_row(true);
        let mut filtered: Vec<(TypedTag, usize)> = if targets == 0 {
            Vec::new()
        } else {
            tags.iter()
                .filter(|(tag, _)| {
                    tag.tag_type() != TagType::Base(SType::Name)
                        && filter.admits(tag)
                })
                .cloned()
                .collect()
        };
        sort_attached_tags_for_filter(&mut filtered, &filter, |tag| {
            self.catalog.tag_rank(tag)
        });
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
        let next_keys: Vec<TypedTag> =
            filtered.iter().map(|(tag, _)| tag.clone()).collect();
        if *self.attached_keys.borrow() != next_keys {
            *self.attached_keys.borrow_mut() = next_keys;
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
