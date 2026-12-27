mod build;
mod cut;
mod finder;
mod inspector;
mod library;
mod listing;
mod mode_bar;
mod modes;
mod rubberband;
mod selection;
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
use self::listing::{AttachedCollapseState, Listing};
use self::modes::SideModeController;
use self::selection::{
    ChipEntry, TagSelectionController, TypeChipEntry, TypeSelectionController,
};
use super::dnd;
use super::stage::StagePane;
use super::tag_editor::TagInlineEditor;
use super::wrap_box::WrapBox;
use super::{scrolled, set_class, Ctx};
use crate::app::Msg;
use crate::model::db::TypeEntry;
use crate::model::query::{QueryChipStates, QueryFunc};
#[cfg(test)]
pub use crate::model::side_mode::ClickMods;
use crate::model::stage::StageShelf;
use crate::model::tags::{can_replace_tag, is_meta_wildcard_tag};
#[cfg(test)]
pub use crate::model::ui_prefs::ClickMode;
use crate::model::ui_prefs::ClickModePrefs;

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

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideTab {
    Tags,
    Types,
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
    System,
    Bottom,
    SystemOpened,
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

fn load_at_bottom(page: &gtk::ScrolledWindow, ctx: &Ctx, list: TagList) {
    let tx = ctx.tx.clone();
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
    pub stage: gtk::Box,
    ctx: Ctx,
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
    attached_collapse: Rc<AttachedCollapseState>,
    attached_tick_pending: Rc<Cell<bool>>,
    attached: WrapBox,
    attached_chips: RefCell<Vec<ChipEntry>>,
    attached_keys: Rc<RefCell<Vec<TypedTag>>>,
    create_attach: AddButton,
    attached_type_chips: RefCell<Vec<TypeChipEntry>>,
    attached_type_keys: RefCell<Vec<TagType>>,
    finder: Finder,
    floating_editor_slot: gtk::Box,
    editing: Rc<RefCell<Option<TagInlineEditor>>>,
    create_tag: AddButton,
    create_type: AddButton,
    tags: Listing,
    system: Listing,
    system_section: gtk::Expander,
    shown_attached: RefCell<ShownAttached>,
    last_inspector: RefCell<(usize, Vec<(TypedTag, usize)>)>,
    epoch: Cell<u64>,
    tags_scroll: gtk::ScrolledWindow,
    tags_width: Rc<Cell<i32>>,
    query_chips: Rc<RefCell<QueryChipStates>>,
    tag_ctrl: Rc<TagSelectionController>,
    type_ctrl: Rc<TypeSelectionController>,
    stage_pane: Rc<StagePane>,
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

    pub fn bind_stage_container(&self, container: &impl IsA<gtk::Widget>) {
        self.stage_pane.bind_container(container);
    }

    #[cfg(test)]
    pub(crate) fn is_stage_expanded(&self) -> bool {
        self.stage_pane.is_expanded()
    }

    #[cfg(test)]
    pub fn tab(&self) -> SideTab {
        if self.modes.is_type_mode() {
            SideTab::Types
        } else {
            SideTab::Tags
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

    pub fn show_stage(&self, shelf: &StageShelf, trash_mode: bool) {
        set_class(&self.trash, "trash-active", trash_mode);
        self.stage_pane.show(shelf);
    }

    pub fn apply_finder_filter(&self, query: &str) {
        self.finder.set_filter(query);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_types_tab(&self) {
        self.modes.type_toggle().set_active(true);
        self.refresh_inspector_view();
    }

    #[cfg(test)]
    pub(crate) fn show_tags_tab(&self) {
        self.modes.type_toggle().set_active(false);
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
        self.tags
            .chips
            .borrow()
            .iter()
            .chain(self.system.chips.borrow().iter())
            .map(|entry| entry.tag.clone())
            .collect()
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
        if self.tab() != SideTab::Tags {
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
