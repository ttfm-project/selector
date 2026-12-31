use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use super::finder::Finder;
use super::mode_model::{chip_range, resolve_drag_origin, ClickMods};
use super::modes::SideModeController;
use crate::app::{ChipTarget, Msg, QueryApplyMode, SingleChip};
use crate::domain::db::{TagFilter, TypeMatch};
use crate::domain::prefs::ClickMode;
use crate::domain::selection::ChipSelection;
use crate::domain::tags::{format_tag_display, tag_text};
use crate::kit::dnd::{self, Origin, Payload};
pub(super) use crate::kit::identicon::CompactTagChip;
use crate::kit::tag_shape::{
    wrap_in_func_bracket, BracketFrame, TagShape, TagShapeStyle,
};
use crate::kit::{clear, set_class, style, UiShell};
use crate::query_bar::{ChipQueryRole, QueryChipStates, QueryFunc};

#[derive(Clone)]
pub(super) struct ChipEntry {
    pub(super) tag: TypedTag,
    pub(super) compact: CompactTagChip,
    pub(super) base_class: &'static str,
    pub(super) base_display: String,
    pub(super) base_tooltip: String,
}

#[derive(Clone)]
pub(super) struct TypeChipEntry {
    pub(super) tag_type: TagType,
    pub(super) match_kind: TypeMatch,
    pub(super) widget: gtk::Box,
    pub(super) inner_slot: gtk::Box,
    pub(super) shape: TagShape,
    pub(super) label: gtk::Label,
    pub(super) func_state: Rc<Cell<QueryFunc>>,
    pub(super) active_frame: Rc<RefCell<Option<BracketFrame>>>,
}

impl TypeChipEntry {
    pub(super) fn set_func_wrapper(&self, func: QueryFunc) {
        if self.func_state.get() == func {
            return;
        }
        if let Some(parent) = self.shape.parent() {
            if let Ok(bx) = parent.downcast::<gtk::Box>() {
                bx.remove(&self.shape);
            }
        }
        clear(&self.inner_slot);
        self.active_frame.replace(None);
        if func == QueryFunc::Id {
            self.inner_slot.append(&self.shape);
        } else {
            let pal = style::tag_palette();
            let frame = wrap_in_func_bracket(
                func.button_label(),
                func.menu_label(),
                pal.calm_teal,
                &self.shape,
            );
            self.inner_slot.append(&frame);
            self.active_frame.replace(Some(frame));
        }
        self.func_state.set(func);
    }
}

fn shape_style_for(
    base_class: &str,
    role: Option<ChipQueryRole>,
    exact: bool,
    unremovable: bool,
    indirect: bool,
) -> TagShapeStyle {
    let pal = style::tag_palette();
    if role == Some(ChipQueryRole::Or) {
        pal.selected()
    } else if exact {
        pal.exact()
    } else if role == Some(ChipQueryRole::And) {
        pal.query_and()
    } else if role == Some(ChipQueryRole::Not) {
        pal.query_not()
    } else if role == Some(ChipQueryRole::Nest) {
        pal.query_nest()
    } else if base_class == "tag-chip-forbidden" {
        pal.forbidden()
    } else if indirect {
        pal.indirect()
    } else if unremovable {
        pal.unremovable()
    } else {
        pal.outline_default()
    }
}

pub(super) fn apply_chip_visual(
    widget: &gtk::Widget,
    base_class: &str,
    role: Option<ChipQueryRole>,
    exact: bool,
) {
    let selected = role == Some(ChipQueryRole::Or);
    set_class(widget, "tag-chip-selected", selected);
    set_class(widget, base_class, !selected);
    set_class(widget, "tag-chip-exact", exact);
    set_class(
        widget,
        "tag-chip-query-and",
        role == Some(ChipQueryRole::And),
    );
    set_class(
        widget,
        "tag-chip-query-not",
        role == Some(ChipQueryRole::Not),
    );
    set_class(
        widget,
        "tag-chip-query-nest",
        role == Some(ChipQueryRole::Nest),
    );
}

pub(super) trait SelectableChip<T> {
    fn key(&self) -> &T;
    fn widget(&self) -> &gtk::Widget;
    fn set_visual(&self, role: Option<ChipQueryRole>, exact: bool);
}

impl SelectableChip<TypedTag> for ChipEntry {
    fn key(&self) -> &TypedTag {
        &self.tag
    }

    fn widget(&self) -> &gtk::Widget {
        self.compact.root.upcast_ref()
    }

    fn set_visual(&self, role: Option<ChipQueryRole>, exact: bool) {
        let w = self.compact.root.upcast_ref::<gtk::Widget>();
        let unremovable = w.has_css_class("tag-chip-unremovable");
        let indirect = w.has_css_class("tag-chip-indirect");
        apply_chip_visual(w, self.base_class, role, exact);
        self.compact.set_shape_style(shape_style_for(
            self.base_class,
            role,
            exact,
            unremovable,
            indirect,
        ));
        self.compact.set_bold(exact);
    }
}

impl SelectableChip<TagType> for TypeChipEntry {
    fn key(&self) -> &TagType {
        &self.tag_type
    }

    fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    fn set_visual(&self, role: Option<ChipQueryRole>, exact: bool) {
        let w = self.widget.upcast_ref::<gtk::Widget>();
        let is_exact = exact || self.match_kind == TypeMatch::Exact;
        let is_indirect = self.match_kind == TypeMatch::Indirect;
        let unremovable = w.has_css_class("tag-chip-unremovable");
        apply_chip_visual(w, "tag-chip", role, is_exact);
        set_class(w, "tag-chip-indirect", is_indirect);
        self.shape.set_style(shape_style_for(
            "tag-chip",
            role,
            is_exact,
            unremovable,
            is_indirect,
        ));
        set_class(&self.shape, "tag-shape-bold", is_exact);
    }
}

pub(super) fn sync_chip_classes<T: Clone + PartialEq, C: SelectableChip<T>>(
    chips: &[C],
    selection: &ChipSelection<T>,
    focus_active: bool,
    use_selection: bool,
    query_role: impl Fn(&T) -> Option<ChipQueryRole>,
    exact_match: impl Fn(&T) -> bool,
) {
    for entry in chips {
        let key = entry.key();
        let role = if focus_active {
            selection.contains(key).then_some(ChipQueryRole::Or)
        } else if !use_selection {
            query_role(key)
        } else if selection.contains(key) {
            Some(ChipQueryRole::Or)
        } else {
            query_role(key).filter(|r| *r != ChipQueryRole::Or)
        };
        entry.set_visual(role, exact_match(key));
    }
}

#[cfg(test)]
pub(super) fn tag_chip_label(text: &str, base_class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_max_width_chars(26);
    label.set_tooltip_text(Some(text));
    label.add_css_class(base_class);
    label
}

pub(super) trait ChipKind: Clone + PartialEq + 'static {
    fn expr(item: &Self) -> String;
    fn role_in(query: &QueryChipStates, item: &Self) -> Option<ChipQueryRole>;
    fn role_for(
        query: &QueryChipStates,
        func: QueryFunc,
        item: &Self,
    ) -> Option<ChipQueryRole>;
    fn or_items(query: &QueryChipStates) -> &[Self];
    fn set_or_items(query: &mut QueryChipStates, items: Vec<Self>);
    fn exact_in(filter: &TagFilter, item: &Self) -> bool;
    fn supports_nest() -> bool;
    fn chip_target(items: Vec<Self>) -> ChipTarget;
    fn single_chip(item: Self) -> SingleChip;
    fn msg_selection_changed(items: Vec<Self>) -> Msg;

    fn apply_mode(mode: ClickMode) -> QueryApplyMode {
        match mode {
            ClickMode::Replace => QueryApplyMode::Replace,
            ClickMode::Or => QueryApplyMode::Or,
            ClickMode::And => QueryApplyMode::And,
            ClickMode::Diff => QueryApplyMode::Diff,
            ClickMode::Nest if Self::supports_nest() => QueryApplyMode::Nest,
            ClickMode::Nest => QueryApplyMode::And,
        }
    }

    fn msg_apply(mode: ClickMode, items: Vec<Self>) -> Msg {
        Msg::ApplyChipQuery {
            mode: Self::apply_mode(mode),
            target: Self::chip_target(items),
        }
    }

    fn msg_remove_role(role: ChipQueryRole, item: Self) -> Option<Msg> {
        if role == ChipQueryRole::Nest && !Self::supports_nest() {
            return None;
        }
        Some(Msg::RemoveChipQuery {
            role,
            func: None,
            chip: Self::single_chip(item),
        })
    }

    fn msg_remove_func(
        role: ChipQueryRole,
        func: QueryFunc,
        item: Self,
    ) -> Msg {
        Msg::RemoveChipQuery {
            role,
            func: Some(func),
            chip: Self::single_chip(item),
        }
    }
}

impl ChipKind for TypedTag {
    fn expr(item: &Self) -> String {
        tag_text(item)
    }

    fn role_in(query: &QueryChipStates, item: &Self) -> Option<ChipQueryRole> {
        query.tag_role(item)
    }

    fn role_for(
        query: &QueryChipStates,
        func: QueryFunc,
        item: &Self,
    ) -> Option<ChipQueryRole> {
        query.tag_role_for(func, item)
    }

    fn or_items(query: &QueryChipStates) -> &[Self] {
        &query.or_tags
    }

    fn set_or_items(query: &mut QueryChipStates, items: Vec<Self>) {
        query.or_tags = items;
    }

    fn exact_in(filter: &TagFilter, item: &Self) -> bool {
        filter.is_exact_tag(item)
    }

    fn supports_nest() -> bool {
        false
    }

    fn chip_target(items: Vec<Self>) -> ChipTarget {
        ChipTarget::Tags(items)
    }

    fn single_chip(item: Self) -> SingleChip {
        SingleChip::Tag(item)
    }

    fn msg_selection_changed(items: Vec<Self>) -> Msg {
        Msg::TagSelectionChanged(items)
    }
}

impl ChipKind for TagType {
    fn expr(item: &Self) -> String {
        format!("{item}:")
    }

    fn role_in(query: &QueryChipStates, item: &Self) -> Option<ChipQueryRole> {
        query.type_role(item)
    }

    fn role_for(
        query: &QueryChipStates,
        func: QueryFunc,
        item: &Self,
    ) -> Option<ChipQueryRole> {
        query.type_role_for(func, item)
    }

    fn or_items(query: &QueryChipStates) -> &[Self] {
        &query.or_types
    }

    fn set_or_items(query: &mut QueryChipStates, items: Vec<Self>) {
        query.or_types = items;
    }

    fn exact_in(filter: &TagFilter, item: &Self) -> bool {
        filter.is_exact_type(item)
    }

    fn supports_nest() -> bool {
        true
    }

    fn chip_target(items: Vec<Self>) -> ChipTarget {
        ChipTarget::Types(items)
    }

    fn single_chip(item: Self) -> SingleChip {
        SingleChip::Type(item)
    }

    fn msg_selection_changed(items: Vec<Self>) -> Msg {
        Msg::TypeSelectionChanged(items)
    }
}

#[derive(Clone)]
pub(super) struct SelectionController<K: ChipKind, C: SelectableChip<K>> {
    pub(super) shell: UiShell,
    pub(super) selection: Rc<RefCell<ChipSelection<K>>>,
    pub(super) anchor: Rc<RefCell<Option<K>>>,
    pub(super) last_emitted: Rc<RefCell<Vec<K>>>,
    pub(super) chips: Rc<RefCell<Vec<C>>>,
    pub(super) query_chips: Rc<RefCell<QueryChipStates>>,
    pub(super) finder: Finder,
    pub(super) modes: SideModeController,
}

pub(super) type TagSelectionController =
    SelectionController<TypedTag, ChipEntry>;
pub(super) type TypeSelectionController =
    SelectionController<TagType, TypeChipEntry>;

impl<K: ChipKind, C: SelectableChip<K>> SelectionController<K, C> {
    pub(super) fn sync_styles(&self) {
        let query = self.query_chips.borrow();
        let filter = self.finder.filter();
        let focused = self.modes.is_focused();
        let func = self.modes.effective_func();
        let use_selection = func == QueryFunc::Id;
        sync_chip_classes(
            &self.chips.borrow(),
            &self.selection.borrow(),
            focused,
            use_selection,
            |item| K::role_for(&query, func, item),
            |item| K::exact_in(&filter, item),
        );
        self.modes.sync_clear();
    }

    fn notify_selection(&self) {
        let items = self.selection.borrow().items().to_vec();
        if *self.last_emitted.borrow() != items {
            *self.last_emitted.borrow_mut() = items.clone();
            self.shell.tx.emit(K::msg_selection_changed(items));
        }
    }

    pub(super) fn commit_selection(&self) {
        if self.modes.is_focused() {
            self.notify_selection();
            return;
        }
        let items = self.selection.borrow().items().to_vec();
        *self.last_emitted.borrow_mut() = items.clone();
        let mut next = QueryChipStates {
            active: !items.is_empty(),
            ..Default::default()
        };
        K::set_or_items(&mut next, items.clone());
        *self.query_chips.borrow_mut() = next;
        self.sync_styles();
        self.shell.tx.emit(K::msg_apply(ClickMode::Replace, items));
    }

    pub(super) fn apply_query_chips(&self) {
        let items = K::or_items(&self.query_chips.borrow()).to_vec();
        self.selection.borrow_mut().set_items(items.clone());
        *self.last_emitted.borrow_mut() = items;
        self.sync_styles();
    }

    pub(super) fn clear_anchor(&self) {
        self.anchor.borrow_mut().take();
    }

    pub(super) fn clear_focus_selection(&self) {
        self.clear_anchor();
        self.selection.borrow_mut().clear();
        self.last_emitted.borrow_mut().clear();
        self.sync_styles();
    }

    pub(super) fn retain_visible(&self) {
        if !self.modes.is_focused() {
            self.sync_styles();
            return;
        }
        let visible: Vec<K> = self
            .chips
            .borrow()
            .iter()
            .map(|entry| entry.key().clone())
            .collect();
        self.selection.borrow_mut().retain_in(&visible);
        self.sync_styles();
        self.notify_selection();
    }

    pub(super) fn ordered_keys(&self) -> Vec<K> {
        self.chips
            .borrow()
            .iter()
            .filter(|entry| entry.widget().is_visible())
            .map(|entry| entry.key().clone())
            .collect()
    }

    fn add_items_to_selection(&self, added: &[K]) {
        let base = self.selection.borrow().items().to_vec();
        self.selection.borrow_mut().set_from_drag(&base, added);
        self.sync_styles();
    }

    fn apply_range(&self, range: Vec<K>, mode: ClickMode) {
        if self.modes.is_focused() {
            if mode == ClickMode::Or {
                self.add_items_to_selection(&range);
            } else {
                self.selection.borrow_mut().set_items(range);
                self.sync_styles();
            }
            self.notify_selection();
            return;
        }
        match mode {
            ClickMode::Replace => {
                self.selection.borrow_mut().set_items(range);
                self.sync_styles();
                self.commit_selection();
            }
            ClickMode::Or => {
                let added: Vec<K> = {
                    let sel = self.selection.borrow();
                    range
                        .into_iter()
                        .filter(|item| !sel.contains(item))
                        .collect()
                };
                if !added.is_empty() {
                    self.add_items_to_selection(&added);
                    self.shell.tx.emit(K::msg_apply(ClickMode::Or, added));
                }
            }
            ClickMode::And | ClickMode::Diff | ClickMode::Nest => {
                self.shell.tx.emit(K::msg_apply(mode, range));
            }
        }
    }

    fn apply_func_click(&self, items: &[K], mode: ClickMode, func: QueryFunc) {
        let operands: Vec<String> =
            items.iter().map(|k| func.apply(&K::expr(k))).collect();
        if operands.is_empty() {
            return;
        }
        self.shell.tx.emit(Msg::ApplyFuncQuery { mode, operands });
        self.modes.consume_func_oneshot();
    }

    pub(super) fn handle_chip_click(&self, key: K, mods: ClickMods) {
        if self.modes.is_preview_readonly() {
            return;
        }
        let focused = self.modes.is_focused();
        let mode = self.modes.effective_click_mode(mods);
        let func = self.modes.effective_func();
        if mods.shift {
            let ordered = self.ordered_keys();
            let range =
                chip_range(&ordered, self.anchor.borrow().as_ref(), &key);
            if self.anchor.borrow().is_none() {
                *self.anchor.borrow_mut() = Some(key);
            }
            if func != QueryFunc::Id {
                self.apply_func_click(&range, mode, func);
            } else {
                self.apply_range(range, mode);
            }
            return;
        }
        if func != QueryFunc::Id {
            if self.try_remove_func_role(&key, func) {
                return;
            }
            *self.anchor.borrow_mut() = Some(key.clone());
            self.apply_func_click(&[key], mode, func);
            return;
        }
        if focused {
            if self.selection.borrow().contains(&key) {
                self.selection.borrow_mut().remove(&key);
                self.sync_styles();
                self.commit_selection();
                return;
            }
        } else if self.try_remove_active_role(&key) {
            return;
        }
        *self.anchor.borrow_mut() = Some(key.clone());
        match mode {
            ClickMode::Replace => {
                self.selection.borrow_mut().select_single(key);
                self.sync_styles();
                self.commit_selection();
            }
            ClickMode::Or => {
                self.add_items_to_selection(std::slice::from_ref(&key));
                if focused {
                    self.notify_selection();
                } else {
                    self.shell.tx.emit(K::msg_apply(ClickMode::Or, vec![key]));
                }
            }
            ClickMode::And | ClickMode::Diff | ClickMode::Nest => {
                self.shell.tx.emit(K::msg_apply(mode, vec![key]));
            }
        }
    }

    pub(super) fn clear_selection(&self) {
        self.clear_anchor();
        self.selection.borrow_mut().clear();
        self.sync_styles();
        self.commit_selection();
    }

    fn try_remove_active_role(&self, key: &K) -> bool {
        let role = if self.selection.borrow().contains(key) {
            Some(ChipQueryRole::Or)
        } else {
            K::role_in(&self.query_chips.borrow(), key)
        };
        match role {
            Some(ChipQueryRole::Or) => {
                self.selection.borrow_mut().remove(key);
                self.sync_styles();
                if self.query_chips.borrow().has_non_or() {
                    if let Some(msg) =
                        K::msg_remove_role(ChipQueryRole::Or, key.clone())
                    {
                        self.shell.tx.emit(msg);
                    }
                } else {
                    self.commit_selection();
                }
                true
            }
            Some(role) => {
                if let Some(msg) = K::msg_remove_role(role, key.clone()) {
                    self.shell.tx.emit(msg);
                }
                true
            }
            None => false,
        }
    }

    fn try_remove_func_role(&self, key: &K, func: QueryFunc) -> bool {
        let Some(role) = K::role_for(&self.query_chips.borrow(), func, key)
        else {
            return false;
        };
        self.shell
            .tx
            .emit(K::msg_remove_func(role, func, key.clone()));
        self.modes.consume_func_oneshot();
        true
    }
}

pub(super) fn finish_rubberband_selection<K: ChipKind, C: SelectableChip<K>>(
    ctrl: &SelectionController<K, C>,
    base: &[K],
) {
    if !ctrl.modes.is_focused()
        && !base.is_empty()
        && ctrl.query_chips.borrow().has_non_or()
    {
        let added: Vec<K> = ctrl
            .selection
            .borrow()
            .items()
            .iter()
            .filter(|item| !base.contains(item))
            .cloned()
            .collect();
        if !added.is_empty() {
            ctrl.shell.tx.emit(K::msg_apply(ClickMode::Or, added));
        }
        return;
    }
    ctrl.commit_selection();
}

// --- chips ---

pub(in crate::inspector) struct TagChipSpec<'a> {
    pub(in crate::inspector) prefix: Option<&'a str>,
    pub(in crate::inspector) label_text: &'a str,
    pub(in crate::inspector) suffix: Option<&'a str>,
    pub(in crate::inspector) full_display: &'a str,
    pub(in crate::inspector) tooltip: &'a str,
    pub(in crate::inspector) base_class: &'static str,
    pub(in crate::inspector) tag: &'a TypedTag,
    pub(in crate::inspector) origin: Origin,
}

pub(in crate::inspector) fn selectable_tag_chip(
    spec: TagChipSpec<'_>,
    ctrl: &Rc<TagSelectionController>,
    attached_keys: &Rc<RefCell<Vec<TypedTag>>>,
) -> CompactTagChip {
    let tag_type = spec.tag.tag_type().to_string();
    let chip = CompactTagChip::new_wrapping(
        &tag_type,
        spec.prefix,
        spec.label_text,
        spec.suffix,
        spec.full_display,
        spec.tooltip,
        spec.base_class,
    );
    let root = &chip.root;

    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let mods = Rc::new(Cell::new(gdk::ModifierType::empty()));
    let (captured, sel_press, tag_press, tx_press, modes_press, root_press) = (
        mods.clone(),
        Rc::downgrade(&ctrl.selection),
        spec.tag.clone(),
        ctrl.shell.tx.clone(),
        ctrl.modes.downgrade(),
        root.downgrade(),
    );
    click.connect_pressed(move |gesture, _, _, _| {
        if root_press
            .upgrade()
            .is_some_and(|w| w.has_css_class("tag-chip-editing"))
        {
            return;
        }
        captured.set(gesture.current_event_state());
        let (Some(modes_p), Some(sel_p)) =
            (modes_press.upgrade(), sel_press.upgrade())
        else {
            return;
        };
        if modes_p.is_preview_readonly() {
            return;
        }
        let targets = sel_p.borrow().drag_targets(&tag_press);
        tx_press.emit(Msg::StageTempTags(targets));
    });
    let (ctrl_c, tag_c, root_rel) =
        (Rc::downgrade(ctrl), spec.tag.clone(), root.downgrade());
    click.connect_released(move |_, _, _, _| {
        if root_rel
            .upgrade()
            .is_some_and(|w| w.has_css_class("tag-chip-editing"))
        {
            return;
        }
        if let Some(ctrl_c) = ctrl_c.upgrade() {
            ctrl_c.handle_chip_click(
                tag_c.clone(),
                ClickMods::from_state(mods.get()),
            );
        }
    });
    root.add_controller(click);

    let (
        sel_drag,
        attached_drag,
        tag_drag,
        text_drag,
        modes_drag,
        origin,
        root_drag,
    ) = (
        Rc::downgrade(&ctrl.selection),
        Rc::downgrade(attached_keys),
        spec.tag.clone(),
        format_tag_display(spec.tag),
        ctrl.modes.downgrade(),
        spec.origin,
        root.downgrade(),
    );
    dnd::drag_source(root, move |_| {
        if root_drag
            .upgrade()
            .is_some_and(|w| w.has_css_class("tag-chip-editing"))
        {
            return None;
        }
        let (Some(sel_d), Some(attached_d), Some(modes_d)) = (
            sel_drag.upgrade(),
            attached_drag.upgrade(),
            modes_drag.upgrade(),
        ) else {
            return None;
        };
        let targets = sel_d.borrow().drag_targets(&tag_drag);
        let func = modes_d.effective_func();
        if func != QueryFunc::Id {
            let joined =
                targets.iter().map(tag_text).collect::<Vec<_>>().join(" | ");
            let expr = func.apply(&joined);
            let badge = func.display_chip(&joined);
            return Some((badge, dnd::provider(Payload::Operand(expr), &[])));
        }
        let eff_origin =
            resolve_drag_origin(&targets, &attached_d.borrow(), origin);
        let (badge, payload) = match targets.as_slice() {
            [one] => (text_drag.clone(), Payload::Tag(one.clone(), eff_origin)),
            many => (
                format!("{} 件のタグ", many.len()),
                Payload::Tags(many.to_vec(), eff_origin),
            ),
        };
        Some((badge, dnd::provider(payload, &[])))
    });
    chip
}
