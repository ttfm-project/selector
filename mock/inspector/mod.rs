mod attached;
mod build;
mod cut;
mod finder;
mod library;
mod listing;
mod mode_bar;
pub mod mode_model;
mod modes;
mod rubberband;
mod selection;
pub mod tag_editor;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::{TagType, TypedTag};

use self::cut::CutEntry;
use self::finder::Finder;
use self::library::AddButton;
use self::listing::{AttachedCollapseState, Listing, ListingKey};
#[cfg(test)]
pub use self::mode_model::ClickMods;
#[cfg(test)]
use self::mode_model::SideViewMode;
use self::mode_model::{
    ensure_type_group_expanded, DEFAULT_EXPANDED_TYPE_COUNT,
};
use self::modes::SideModeController;
use self::selection::{
    ChipEntry, TagSelectionController, TypeChipEntry, TypeSelectionController,
};
use self::tag_editor::{TagInlineEditor, TypeInlineEditor};
use crate::app::Msg;
use crate::domain::db::{TagCursor, TypeEntry};
#[cfg(test)]
pub use crate::domain::prefs::ClickMode;
use crate::domain::prefs::{normalize_side_type_overrides, ClickModePrefs};
use crate::domain::tags::{
    can_delete_library_type, can_replace_tag, is_meta_wildcard_tag,
};
use crate::domain::{QueryCompleter, TagCatalog};
use crate::kit::dnd;
use crate::kit::wrap_box::WrapBox;
use crate::kit::{scrolled, set_class, UiShell};
use crate::query_bar::{QueryChipStates, QueryFunc};

pub(super) fn tag_chip_classes(
    tag: &TypedTag,
    removable: bool,
) -> (&'static str, bool) {
    if is_meta_wildcard_tag(tag) {
        return ("tag-chip-forbidden", false);
    }
    let editable = can_replace_tag(&tag.tag_type());
    if !editable && !removable {
        ("tag-chip-forbidden", false)
    } else {
        ("tag-chip", !removable)
    }
}

pub(super) fn type_chip_classes(tag_type: &TagType) -> (&'static str, bool) {
    let removable = can_delete_library_type(tag_type);
    let editable = can_replace_tag(tag_type);
    if !editable && !removable {
        ("tag-chip-forbidden", false)
    } else {
        ("tag-chip", !removable)
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Grouped,
    Types,
    Tags,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideAddKind {
    Attach,
    CreateTag,
    CreateType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagList {
    User,
    Bottom,
}

fn replaced<T: PartialEq>(shown: &RefCell<T>, next: T) -> bool {
    let changed = *shown.borrow() != next;
    if changed {
        shown.replace(next);
    }
    changed
}

fn page(content: &[&gtk::Widget]) -> gtk::ScrolledWindow {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for widget in content {
        list.append(*widget);
    }
    scrolled(&list, false)
}

fn load_at_bottom(page: &gtk::ScrolledWindow, shell: &UiShell, list: TagList) {
    let tx = shell.tx.clone();
    page.connect_edge_reached(move |_, edge| {
        if edge == gtk::PositionType::Bottom {
            tx.emit(Msg::MoreTags(list));
        }
    });
}

#[derive(Default, PartialEq)]
enum ShownAttached {
    #[default]
    Empty,
    Tags(usize, Vec<(TypedTag, usize)>),
    Types(usize, Vec<TypeEntry>),
}

pub struct Side {
    pub inspector: gtk::Box,
    shell: UiShell,
    catalog: Rc<dyn TagCatalog>,
    completer: Rc<dyn QueryCompleter>,
    modes: SideModeController,
    trash: gtk::Button,
    cut_type_box: gtk::Box,
    cut_types_flow: WrapBox,
    cut_types: RefCell<Vec<CutEntry>>,
    next_cut_id: Cell<u64>,
    filter_box: gtk::Box,
    filter_heading: gtk::Label,
    selected_tag_overlay: gtk::Overlay,
    selected_tag_box: gtk::Box,
    selected_tag_section: gtk::Expander,
    selected_tag_heading: gtk::Label,
    inspector_title: RefCell<Option<String>>,
    can_edit_heading: Rc<Cell<bool>>,
    attached_collapse: Rc<AttachedCollapseState>,
    attached_tick_pending: Rc<Cell<bool>>,
    attached: WrapBox,
    attached_chips: RefCell<Vec<ChipEntry>>,
    attached_keys: Rc<RefCell<Vec<TypedTag>>>,
    create_attach: AddButton,
    attached_type_chips: RefCell<Vec<TypeChipEntry>>,
    finder: Finder,
    floating_editor_slot: gtk::Box,
    editing: Rc<RefCell<Option<TagInlineEditor>>>,
    editing_type: Rc<RefCell<Option<TypeInlineEditor>>>,
    create_tag: AddButton,
    create_type: AddButton,
    grouped_box: gtk::Box,
    grouped_frames: gtk::Box,
    grouped_types_flow: WrapBox,
    grouped_more: gtk::Button,
    grouped_types: RefCell<Vec<TypeEntry>>,
    grouped_type_cursor: Cell<Option<TagCursor>>,
    grouped_started: Cell<bool>,
    grouped_loaded_for: RefCell<Option<ListingKey>>,
    grouped_default_top: RefCell<Vec<String>>,
    grouped_tag_chips: Rc<RefCell<Vec<ChipEntry>>>,
    grouped_type_chips: RefCell<Vec<(TagType, gtk::Box, gtk::Label)>>,
    manual_expanded_types: Rc<RefCell<Vec<String>>>,
    manual_collapsed_types: Rc<RefCell<Vec<String>>>,
    tags: Listing,
    shown_attached: RefCell<ShownAttached>,
    last_inspector: RefCell<(usize, Vec<(TypedTag, usize)>)>,
    card_tag_area_active: Cell<bool>,
    epoch: Cell<u64>,
    tags_scroll: gtk::ScrolledWindow,
    tags_width: Rc<Cell<i32>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_ctrl: Rc<TagSelectionController>,
    type_ctrl: Rc<TypeSelectionController>,
}

impl Side {
    pub fn bind_modifier_keys(&self, window: &impl IsA<gtk::Widget>) {
        self.modes.bind_modifier_keys(window);
    }

    pub fn is_focused(&self) -> bool {
        self.modes.is_focused()
    }

    pub fn set_preview_readonly(&self, readonly: bool) {
        dnd::set_drag_blocked(readonly);
        set_class(&self.inspector, "side-preview-readonly", readonly);
        if !self.modes.set_preview_readonly(readonly) {
            return;
        }
        if readonly {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        }
        self.modes.sync_func_sensitivity();
        self.refresh_inspector_view();
        self.modes.sync_clear();
    }

    pub fn set_card_tag_area_active(&self, active: bool) {
        if self.card_tag_area_active.replace(active) == active {
            return;
        }
        let (targets, tags) = self.last_inspector.borrow().clone();
        self.sync_attached(targets, &tags);
    }

    pub fn set_focused(&self, focused: bool) {
        dnd::set_focus_active(focused);
        if self.modes.set_focus_active(focused).is_none() {
            return;
        }
        self.cancel_inline_edit();
        self.tag_ctrl.clear_anchor();
        self.type_ctrl.clear_anchor();
        if focused {
            self.tag_ctrl.clear_focus_selection();
            self.type_ctrl.clear_focus_selection();
        } else {
            self.selected_tag_section.set_expanded(true);
            self.attached_collapse.collapse();
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        }
        self.modes.sync_click_visual();
        self.modes.sync_type_toggle();
        self.modes.sync_clear();
    }

    pub fn apply_click_mode_prefs(&self, prefs: ClickModePrefs) {
        self.modes.apply_prefs(prefs);
    }

    pub fn apply_type_overrides(
        &self,
        expanded: &[String],
        collapsed: &[String],
    ) {
        let (exp, col) = normalize_side_type_overrides(expanded, collapsed);
        let changed = *self.manual_expanded_types.borrow() != exp
            || *self.manual_collapsed_types.borrow() != col;
        if !changed {
            return;
        }
        *self.manual_expanded_types.borrow_mut() = exp;
        *self.manual_collapsed_types.borrow_mut() = col;
        if self.modes.is_grouped_mode() {
            self.show_lists();
        }
    }

    pub fn plan_expand_type_group(
        &self,
        tag_type: &TagType,
    ) -> Option<(Vec<String>, Vec<String>)> {
        if !self.modes.is_grouped_mode() {
            return None;
        }
        let name = tag_type.as_str();
        let top = self.grouped_default_top.borrow();
        let in_default_top = if top.is_empty() {
            self.grouped_types
                .borrow()
                .iter()
                .take(DEFAULT_EXPANDED_TYPE_COUNT)
                .any(|e| e.tag_type == *tag_type)
        } else {
            top.iter().any(|t| t == name)
        };
        ensure_type_group_expanded(
            name,
            in_default_top,
            &self.manual_expanded_types.borrow(),
            &self.manual_collapsed_types.borrow(),
        )
    }

    pub fn set_type_overrides_deferred(
        &self,
        expanded: &[String],
        collapsed: &[String],
    ) {
        let (exp, col) = normalize_side_type_overrides(expanded, collapsed);
        *self.manual_expanded_types.borrow_mut() = exp;
        *self.manual_collapsed_types.borrow_mut() = col;
    }

    pub fn current_func(&self) -> QueryFunc {
        self.modes.current_func()
    }

    pub fn consume_func_oneshot(&self) {
        self.modes.consume_func_oneshot();
    }

    pub fn sync_query_chips(&self, states: &QueryChipStates) {
        *self.query_chips.borrow_mut() = states.clone();
        if !self.modes.is_focused() {
            self.tag_ctrl.apply_query_chips();
            self.type_ctrl.apply_query_chips();
        } else {
            self.modes.sync_clear();
        }
    }

    #[cfg(test)]
    pub fn tab(&self) -> SideTab {
        match self.modes.view_mode() {
            SideViewMode::Grouped => SideTab::Grouped,
            SideViewMode::Types => SideTab::Types,
            SideViewMode::Tags => SideTab::Tags,
        }
    }

    pub fn has_tag_selection(&self) -> bool {
        !self.tag_ctrl.selection.borrow().is_empty()
    }

    pub fn clear_tag_selection(&self) {
        self.tag_ctrl.clear_selection();
    }

    pub fn has_type_selection(&self) -> bool {
        !self.type_ctrl.selection.borrow().is_empty()
    }

    pub fn clear_type_selection(&self) {
        self.type_ctrl.clear_selection();
    }

    pub fn clear_finder(&self) {
        self.finder.reset();
    }

    #[cfg(test)]
    pub fn has_finder_filter(&self) -> bool {
        self.finder.has_any_filter()
    }

    pub fn is_finder_pinned(&self) -> bool {
        self.finder.is_pinned()
    }

    #[cfg(test)]
    pub(crate) fn set_finder_pinned(&self, pinned: bool) {
        self.finder.set_pinned(pinned);
    }

    pub fn clear_finder_if_unpinned(&self) -> bool {
        if !self.is_finder_pinned() && self.finder.has_any_filter() {
            self.finder.reset_quiet();
            self.refresh_inspector_view();
            return true;
        }
        false
    }

    fn refresh_inspector_view(&self) {
        let (targets, tags) = self.last_inspector.borrow().clone();
        let epoch = self.epoch.get();
        self.finder.sync();
        self.sync_filter_frames();
        self.show_create_buttons(&tags, targets, epoch);
        self.sync_attached(targets, &tags);
        self.show_lists();
        self.tag_ctrl.sync_styles();
        self.type_ctrl.sync_styles();
    }

    pub fn set_inspector_title(&self, title: Option<String>, can_edit: bool) {
        self.inspector_title.replace(title);
        self.can_edit_heading.set(can_edit);
    }

    pub fn show_inspector(
        &self,
        targets: usize,
        tags: Vec<(TypedTag, usize)>,
        epoch: u64,
    ) {
        self.last_inspector.replace((targets, tags));
        self.epoch.set(epoch);
        self.refresh_inspector_view();
    }

    pub fn set_trash_active(&self, trash_mode: bool) {
        set_class(&self.trash, "trash-active", trash_mode);
    }

    pub fn apply_finder_filter(&self, query: &str) {
        self.finder.set_filter(query);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_grouped_tab(&self) {
        self.modes.apply_manual_view_mode(SideViewMode::Grouped);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_types_tab(&self) {
        self.modes.apply_manual_view_mode(SideViewMode::Types);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_tags_tab(&self) {
        self.modes.apply_manual_view_mode(SideViewMode::Tags);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click(&self, tag: &TypedTag, ctrl: bool) {
        self.simulate_tag_click_mods(
            tag,
            ClickMods {
                ctrl,
                ..Default::default()
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn simulate_tag_click_mods(
        &self,
        tag: &TypedTag,
        mods: ClickMods,
    ) {
        self.tag_ctrl.handle_chip_click(tag.clone(), mods);
    }

    #[cfg(test)]
    pub(crate) fn simulate_type_click_mods(
        &self,
        tag_type: &TagType,
        mods: ClickMods,
    ) {
        self.type_ctrl.handle_chip_click(tag_type.clone(), mods);
    }

    #[cfg(test)]
    pub(crate) fn set_modifier_keys_for_test(&self, ctrl: bool, alt: bool) {
        self.modes.set_modifiers(ctrl, alt);
    }

    #[cfg(test)]
    pub(crate) fn open_click_mode_menu_for_test(&self) {
        self.modes.open_click_mode_menu();
    }

    #[cfg(test)]
    pub(crate) fn open_func_mode_menu_for_test(&self) {
        self.modes.open_func_mode_menu();
    }

    #[cfg(test)]
    pub(crate) fn visible_tag_order_for_test(&self) -> Vec<TypedTag> {
        self.tag_ctrl.ordered_keys()
    }

    #[cfg(test)]
    pub(crate) fn random_seed_for_test(&self) -> Option<u64> {
        self.modes.random_seed()
    }

    #[cfg(test)]
    pub(crate) fn visible_attached_tag_order_for_test(&self) -> Vec<TypedTag> {
        self.attached_chips
            .borrow()
            .iter()
            .map(|entry| entry.tag.clone())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn visible_library_tag_order_for_test(&self) -> Vec<TypedTag> {
        if self.modes.is_grouped_mode() {
            return self
                .grouped_tag_chips
                .borrow()
                .iter()
                .filter(|entry| entry.compact.root.get_visible())
                .map(|entry| entry.tag.clone())
                .collect();
        }
        self.tags
            .chips
            .borrow()
            .iter()
            .filter(|entry| entry.compact.root.get_visible())
            .map(|entry| entry.tag.clone())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn library_chip_widget_ptr_for_test(
        &self,
        tag: &TypedTag,
    ) -> Option<usize> {
        if self.modes.is_grouped_mode() {
            return self
                .grouped_tag_chips
                .borrow()
                .iter()
                .find(|entry| &entry.tag == tag)
                .map(|entry| entry.compact.root.as_ptr() as usize);
        }
        self.tags
            .chips
            .borrow()
            .iter()
            .find(|entry| &entry.tag == tag)
            .map(|entry| entry.compact.root.as_ptr() as usize)
    }

    #[cfg(test)]
    pub(crate) fn library_type_chip_widget_ptr_for_test(
        &self,
        tag_type: &TagType,
    ) -> Option<usize> {
        self.tags
            .type_chips
            .borrow()
            .iter()
            .find(|entry| &entry.tag_type == tag_type)
            .map(|entry| entry.widget.as_ptr() as usize)
    }

    #[cfg(test)]
    pub(crate) fn simulate_rubberband_select(&self, tags: &[TypedTag]) {
        self.simulate_tag_drag(&[], tags);
    }

    #[cfg(test)]
    pub(crate) fn simulate_rubberband_add(&self, tags: &[TypedTag]) {
        let base = self.tag_ctrl.selection.borrow().items().to_vec();
        self.simulate_tag_drag(&base, tags);
    }

    #[cfg(test)]
    fn simulate_tag_drag(&self, base: &[TypedTag], tags: &[TypedTag]) {
        if self.tab() == SideTab::Types {
            return;
        }
        self.tag_ctrl
            .selection
            .borrow_mut()
            .set_from_drag(base, tags);
        self.tag_ctrl.sync_styles();
        self.tag_ctrl.commit_selection();
    }

    #[cfg(test)]
    pub(crate) fn simulate_type_rubberband_select(&self, types: &[TagType]) {
        self.type_ctrl
            .selection
            .borrow_mut()
            .set_from_drag(&[], types);
        self.type_ctrl.sync_styles();
        self.type_ctrl.commit_selection();
    }

    #[cfg(test)]
    pub(crate) fn backspace_finder_kind_ghost_for_test(&self) -> bool {
        self.finder.input.clear_ghost_if_empty()
    }
}
