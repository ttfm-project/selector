mod create;
mod edit;
mod editor;
mod focus;
mod left_pane;
mod query;
mod routing;
mod startup;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::{ComponentParts, ComponentSender, RelmApp, SimpleComponent};
use ttfm::types::ItemId;
use ttfm::{Item, TagType, TypedTag};

pub(crate) use self::edit::{
    delete_preview_banner_icon, delete_preview_banner_texts, DeletePreview,
};
#[cfg(test)]
pub(crate) use self::edit::{delete_preview_query, DeleteTargetKind};
#[cfg(test)]
pub(crate) use self::focus::{
    configure_status_label, copy_image_to_clipboard, copy_text_to_clipboard,
    inspector_targets_for, resolve_focused_items, set_status_note,
};
pub(crate) use self::routing::{
    blocked_by_delete_preview, blocked_by_focus, should_auto_clear_finder,
};
#[cfg(test)]
pub(crate) use self::routing::{
    editor_key_action, focus_key_action, is_click_inside_preview_area,
    key_action, EditorKeyAction, KeyAction,
};
use self::routing::{layout, route_keys, route_outside_side_clicks};
use self::startup::{startup, Startup};
use crate::model::db::Db;
use crate::model::drafts::DraftStore;
use crate::model::favorites::FavoritesStore;
use crate::model::new_item::CreateChoice;
use crate::model::open_apps::{OpenAppPref, ResolvedOpenApp};
use crate::model::pane_layout::{PaneArea, PaneSplit};
use crate::model::preview::{
    focus_nav_for, step_focus_id, FocusPreviewMode, PreviewKind,
};
use crate::model::query::{
    analyze_query_chips, ChipQueryRole, QueryBar, QueryFunc, STAR_QUERY,
};
use crate::model::rank_adjust::{decay_rank_boosts, now_unix_secs};
pub use crate::model::stage::{StageClickOutcome, StageId, StageShelf, Staged};
use crate::model::tags::{definable_tag, definable_type, tag_text};
use crate::model::ui_prefs::{ClickMode, ClickModePrefs, UiPrefsStore};
use crate::model::view_prefs::{
    CardSize, DefaultItemKind, ItemIconMode, ThumbDisplayMode, ThumbItemKind,
};
use crate::ui::bar::Bar;
use crate::ui::dialogs::Settings;
use crate::ui::dnd::{Origin as DndOrigin, Payload, Zone};
use crate::ui::items::Items;
use crate::ui::left_pane::LeftPane;
use crate::ui::overlay::{Modal, Panel};
use crate::ui::side::{Side, SideAddKind, TagList};
use crate::ui::{style, Ctx};

pub type Outcome = Result<(), String>;

const HISTORY_TAIL: usize = 32;

#[derive(Clone, Debug)]
pub enum LeftPaneMsg {
    SelectHistory(usize),
    ScrollHistory(isize, usize),
    ToggleFavorite(String),
    RegisterFavorite(String, Option<usize>),
    RemoveFavorite(usize),
    PinFavorite(usize, Option<usize>),
    UnpinFavorite(usize),
    RenameFavorite(usize, String),
    StartRenameFavorite(usize),
    SetQueryIcon(String, Option<String>),
    SetQuerySymbol(String, String),
    OpenIconPicker(usize),
    OpenHistoryIconPicker(String),
    SelectPinSet(usize),
    StepPinSet(isize),
    CreatePinSet,
    StartRenamePinSet,
    RenamePinSet(usize, String),
    OpenPinSetIconPicker,
    SetPinSetIcon(usize, Option<String>),
    SetPinSetSymbol(usize, String),
    DeletePinSet(usize),
    StartEditHome,
    SetHome(String),
    TogglePaneFocus(PaneArea),
    SetLeftPaneSplit(PaneSplit),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChipTarget {
    Tags(Vec<TypedTag>),
    Types(Vec<TagType>),
}

impl ChipTarget {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Tags(tags) => tags.is_empty(),
            Self::Types(types) => types.is_empty(),
        }
    }

    pub fn operands(&self) -> Vec<String> {
        match self {
            Self::Tags(tags) => tags.iter().map(tag_text).collect(),
            Self::Types(types) => {
                types.iter().map(|t| format!("{t}:")).collect()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SingleChip {
    Tag(TypedTag),
    Type(TagType),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryApplyMode {
    Replace,
    And,
    Or,
    Diff,
    Nest,
}

#[derive(Clone, Debug)]
pub enum Msg {
    SetQuery(String),
    AppendQuery(String, String),
    ReplaceBlock(usize, String),
    DeleteBlock(usize),
    SelectBlock(usize, bool),
    WrapBlocks,
    ToggleRawMode,
    UpdateDraft(String),
    CommitDraft,
    LeftPane(LeftPaneMsg),
    ToggleView,
    SetViewMenuCollapsed(bool),
    SetGridCardSize(CardSize),
    SetListCardSize(CardSize),
    SetItemIconMode(ItemIconMode),
    SetDefaultItemIcon(DefaultItemKind, Option<String>),
    SetDefaultItemSymbol(DefaultItemKind, String),
    SetThumbDisplayMode(ThumbItemKind, ThumbDisplayMode),
    SetThumbTextFontSize(u16),
    SetListColumns(Vec<String>),
    SetListColumnWidth(String, Option<i32>),
    ResetListColumnWidths,
    Reload,
    NextPage,
    ClickItem {
        id: ItemId,
        ctrl: bool,
        shift: bool,
    },
    ClickBackground,
    SelectionChanged,
    SelectAll,
    OpenFocused,
    DeleteFocused,
    ConfirmDeletePreview,
    CancelDeletePreview,
    ToggleTrash,
    Enter,
    Escape,
    CreateTag(TypedTag),
    StartEditTag {
        tag: TypedTag,
        origin: DndOrigin,
    },
    EditSelectedTag,
    CommitEditTag {
        old: TypedTag,
        new: TypedTag,
        origin: DndOrigin,
    },
    TagEditError(String),
    MoreTags(TagList),
    SideAdd(SideAddKind, String),
    TagSelectionChanged(Vec<TypedTag>),
    TypeSelectionChanged(Vec<TagType>),
    PromoteStage(StageId),
    StageTempItems(Vec<ItemId>),
    StageTempTags(Vec<TypedTag>),
    StageTempTypes(Vec<TagType>),
    ApplyChipQuery {
        mode: QueryApplyMode,
        target: ChipTarget,
    },
    ApplyFuncQuery {
        mode: ClickMode,
        operands: Vec<String>,
    },
    UpdateClickModePrefs(ClickModePrefs),
    RemoveChipQuery {
        role: ChipQueryRole,
        func: Option<QueryFunc>,
        chip: SingleChip,
    },
    ClearSideQuery,
    StagedClicked(StageId),
    StageAddToSelection(StageId),
    FocusItems(Vec<ItemId>),
    FocusTag(TypedTag),
    FocusType(TagType),
    CopyText(String),
    CopySelection,
    UndoQuery,
    RedoQuery,
    ToggleStagePin(StageId),
    DemoteStage(StageId),
    RemoveCutType(u64),
    ClearUnpinnedFinder,
    ToggleFocusedStagePin,
    SetFocusPreviewMode(PreviewKind, FocusPreviewMode),
    SetFocusTextFontSize(u16),
    StartInlineEdit,
    SaveInlineEdit,
    OpenFocusedWith(ResolvedOpenApp),
    RenameFocusedItem(String),
    SetOpenAppOverride {
        key: String,
        pref: Option<OpenAppPref>,
    },
    StepFocus(isize),
    Dropped(Payload, Zone),
    FilesDropped(Vec<PathBuf>),
    OpenSettings,
    OpenFirstRun,
    OpenCreateMenu {
        x: f64,
        y: f64,
    },
    CreateNewItem(CreateChoice),
    Refresh,
}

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

pub struct App {
    pub(crate) db: Rc<Db>,
    pub(crate) window: gtk::ApplicationWindow,
    pub(crate) bar: Bar,
    pub(crate) list: Items,
    pub(crate) side: Side,
    pub(crate) left_pane: LeftPane,
    pub(crate) modal: Modal,
    pub(crate) panel: Panel,
    pub(crate) tx: relm4::Sender<Msg>,
    status: gtk::Label,
    pub(crate) query: QueryBar,
    pub(crate) items: Vec<Item>,
    has_more: bool,
    loaded_query: Option<LoadedQuery>,
    pub(crate) focus: Vec<ItemId>,
    focus_items: Vec<Item>,
    selected_tags: Vec<TypedTag>,
    list_view: bool,
    pub(crate) staged: StageShelf,
    pub(crate) favorites: FavoritesStore,
    ui_prefs: UiPrefsStore,
    drafts: DraftStore,
    missing: Option<TypedTag>,
    tags_epoch: u64,
    settings: Settings,
    delete_preview: Option<DeletePreview>,
    all_selection: AllSelection,
    mode: AppMode,
    #[cfg(test)]
    templates_dir_override: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AllSelection {
    pub(crate) active: bool,
    pub(crate) total: usize,
    pub(crate) excluded: HashSet<ItemId>,
}

impl AllSelection {
    pub(crate) fn activate(&mut self, total: usize) {
        self.active = total > 0;
        self.total = total;
        self.excluded.clear();
    }

    pub(crate) fn clear(&mut self) {
        self.active = false;
        self.total = 0;
        self.excluded.clear();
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

impl App {
    fn handle(&mut self, msg: Msg) -> Outcome {
        if blocked_by_delete_preview(&msg, self.delete_preview.is_some())
            || blocked_by_focus(&msg, self.has_focus())
        {
            return Ok(());
        }
        if should_auto_clear_finder(&msg) {
            self.side.clear_finder_if_unpinned();
        }
        match msg {
            Msg::SetQuery(text) => {
                self.demote_focused_stage_if_pinned();
                self.set_query(&text)
            }
            Msg::AppendQuery(operator, operand) => {
                self.demote_focused_stage_if_pinned();
                let next = self.query.joined(&operator, &operand);
                self.set_query(&next)
            }
            Msg::ReplaceBlock(index, value) => {
                let next = self.query.edited(|tokens| {
                    if let Some(token) = tokens.get_mut(index) {
                        *token = value;
                    }
                });
                self.set_query(&next)
            }
            Msg::DeleteBlock(index) => self.delete_block(index),
            Msg::SelectBlock(index, extend) => {
                self.query.select_block(index, extend);
                Ok(())
            }
            Msg::WrapBlocks => match self.query.wrapped() {
                Some(next) => self.set_query(&next),
                None => Err("連続する複数のブロックを選択してください".into()),
            },
            Msg::ToggleRawMode => {
                self.query.raw_mode = !self.query.raw_mode;
                Ok(())
            }
            Msg::UpdateDraft(text) => {
                self.query.set_draft(&text);
                Ok(())
            }
            Msg::CommitDraft => self.commit_draft(),
            Msg::LeftPane(msg) => self.handle_left_pane(msg),
            Msg::ToggleView => {
                self.list_view = !self.list_view;
                self.ui_prefs.set_list_view(self.list_view)
            }
            Msg::SetViewMenuCollapsed(collapsed) => {
                self.ui_prefs.set_view_menu_collapsed(collapsed)
            }
            Msg::SetGridCardSize(size) => {
                self.ui_prefs.set_grid_card_size(size)
            }
            Msg::SetListCardSize(size) => {
                self.ui_prefs.set_list_card_size(size)
            }
            Msg::SetItemIconMode(mode) => {
                self.ui_prefs.set_item_icon_mode(mode)
            }
            Msg::SetDefaultItemIcon(kind, icon) => {
                self.ui_prefs.set_default_item_theme_icon(kind, icon)
            }
            Msg::SetDefaultItemSymbol(kind, raw) => {
                self.ui_prefs.set_default_item_symbol(kind, &raw)
            }
            Msg::SetThumbDisplayMode(kind, mode) => {
                self.ui_prefs.set_thumb_display_mode(kind, mode)
            }
            Msg::SetThumbTextFontSize(size) => {
                self.ui_prefs.set_thumb_text_font_size(size)
            }
            Msg::SetListColumns(cols) => self.ui_prefs.set_list_columns(cols),
            Msg::SetListColumnWidth(id, width) => {
                self.ui_prefs.set_list_column_width(&id, width)
            }
            Msg::ResetListColumnWidths => {
                self.ui_prefs.reset_list_column_widths()
            }
            Msg::Reload => self.handle_reload(),
            Msg::NextPage => self.next_page(),
            Msg::ClickItem { id, ctrl, shift } => {
                self.click_item(id, ctrl, shift);
                Ok(())
            }
            Msg::ClickBackground => {
                self.leave();
                Ok(())
            }
            Msg::Escape => self.handle_escape(),
            Msg::SelectAll => self.select_all_items(),
            Msg::SelectionChanged => {
                let selected = self.list.selected();
                self.all_selection.sync_loaded(&self.items, &selected);
                let pairs: Vec<(ItemId, String)> = selected
                    .into_iter()
                    .map(|id| (id, self.item_title_by_id(id)))
                    .collect();
                self.staged.sync_selected_items(pairs);
                Ok(())
            }
            Msg::Enter if !self.has_focus() => {
                let ids = self.resolve_selected_item_ids()?;
                self.focus_on(ids);
                Ok(())
            }
            Msg::Enter | Msg::OpenFocused => self.open_focused(),
            Msg::DeleteFocused => self.delete(&self.focus.clone()),
            Msg::ConfirmDeletePreview => self.confirm_delete_preview(),
            Msg::CancelDeletePreview => self.cancel_delete_preview(),
            Msg::ToggleTrash => {
                if self.delete_preview.is_some() {
                    return self.cancel_delete_preview();
                }
                self.enter_item_delete_mode()
            }
            Msg::CreateTag(tag) => self.create_tag(tag),
            Msg::StartEditTag { tag, origin } => {
                self.side.start_inline_edit(&tag, origin);
                Ok(())
            }
            Msg::EditSelectedTag => {
                self.side.start_edit_selected_tag();
                Ok(())
            }
            Msg::CommitEditTag { old, new, origin } => {
                self.replace_tag(old, new, origin)
            }
            Msg::TagEditError(err) => Err(err),
            Msg::MoreTags(list) => {
                self.side.load_more(list);
                Ok(())
            }
            Msg::SideAdd(kind, text) => {
                match kind {
                    SideAddKind::Attach => {
                        let tag = definable_tag(&text)?;
                        self.attach(&self.inspector_targets(), tag)?;
                    }
                    SideAddKind::CreateTag => {
                        self.create_tag(definable_tag(&text)?)?;
                    }
                    SideAddKind::CreateType => {
                        self.create_type(definable_type(&text)?)?;
                    }
                }
                self.side.clear_finder();
                Ok(())
            }
            Msg::TagSelectionChanged(tags) => {
                self.selected_tags = tags.clone();
                self.staged.sync_selected_tags(tags);
                Ok(())
            }
            Msg::TypeSelectionChanged(types) => {
                self.staged.sync_selected_types(types);
                Ok(())
            }
            Msg::PromoteStage(id) => {
                self.staged.promote_by_id(id);
                Ok(())
            }
            Msg::StageTempItems(ids) => {
                let pairs: Vec<(ItemId, String)> = ids
                    .into_iter()
                    .map(|id| (id, self.item_title_by_id(id)))
                    .collect();
                self.staged.record_temp(Staged::Items(pairs));
                Ok(())
            }
            Msg::StageTempTags(tags) => {
                self.staged.record_temp(Staged::Tags(tags));
                Ok(())
            }
            Msg::StageTempTypes(types) => {
                self.staged.record_temp(Staged::Types(types));
                Ok(())
            }
            Msg::ApplyChipQuery { mode, target } => {
                self.apply_chip_query(mode, target)
            }
            Msg::ApplyFuncQuery { mode, operands } => {
                self.apply_func_query(mode, &operands)
            }
            Msg::UpdateClickModePrefs(prefs) => {
                self.ui_prefs.set_click_mode(prefs.clone())?;
                self.side.apply_click_mode_prefs(prefs);
                Ok(())
            }
            Msg::RemoveChipQuery { role, func, chip } => {
                self.remove_chip_query(role, func, chip)
            }
            Msg::ClearSideQuery => self.clear_side_query(),
            Msg::StagedClicked(index) => self.staged_clicked(index),
            Msg::StageAddToSelection(index) => {
                self.stage_add_to_selection(index)
            }
            Msg::FocusItems(ids) => {
                self.focus_on(ids);
                Ok(())
            }
            Msg::FocusTag(tag) => {
                self.focus_tag(&tag);
                Ok(())
            }
            Msg::FocusType(tag_type) => {
                self.focus_type(&tag_type);
                Ok(())
            }
            Msg::CopyText(text) => {
                self.copy_text(&text);
                Ok(())
            }
            Msg::CopySelection => {
                self.copy_selection();
                Ok(())
            }
            Msg::UndoQuery => self.undo_history(),
            Msg::RedoQuery => self.redo_history(),
            Msg::ToggleStagePin(id) => {
                self.toggle_stage_pin(id);
                Ok(())
            }
            Msg::DemoteStage(id) => {
                self.staged.demote_by_id(id);
                Ok(())
            }
            Msg::RemoveCutType(id) => {
                self.side.remove_cut_type(id);
                Ok(())
            }
            Msg::ClearUnpinnedFinder => {
                self.side.clear_finder_if_unpinned();
                Ok(())
            }
            Msg::ToggleFocusedStagePin => {
                self.preserve_draft_across_mode_switch();
                self.toggle_focused_stage_pin();
                Ok(())
            }
            Msg::SetFocusPreviewMode(kind, mode) => {
                self.preserve_draft_across_mode_switch();
                self.ui_prefs.set_focus_preview_mode(kind, mode)
            }
            Msg::SetFocusTextFontSize(size) => {
                self.ui_prefs.set_focus_text_font_size(size)
            }
            Msg::StartInlineEdit => self.start_inline_edit(),
            Msg::SaveInlineEdit => self.save_inline_edit(),
            Msg::OpenFocusedWith(target) => self.open_focused_with(target),
            Msg::RenameFocusedItem(name) => self.rename_focused_item(name),
            Msg::SetOpenAppOverride { key, pref } => {
                self.set_open_app_override(key, pref)
            }
            Msg::StepFocus(delta) => self.handle_step_focus(delta),
            Msg::Dropped(payload, zone) => self.dropped(payload, zone),
            Msg::FilesDropped(paths) => self.files_dropped(paths),
            Msg::OpenSettings => self.open_settings(),
            Msg::OpenFirstRun => self.open_first_run(),
            Msg::OpenCreateMenu { x, y } => self.open_create_menu(x, y),
            Msg::CreateNewItem(choice) => self.create_new_item(choice),
            Msg::Refresh => Ok(()),
        }
    }

    fn handle_escape(&mut self) -> Outcome {
        if self.delete_preview.is_some() {
            if self.has_focus() {
                self.clear_focus();
                return Ok(());
            }
            if self.effective_selected_count() > 0 {
                self.all_selection.clear();
                self.list.clear_selection();
                return Ok(());
            }
            if self.side.clear_finder_if_unpinned() {
                return Ok(());
            }
            return self.cancel_delete_preview();
        }
        let has_sel =
            self.side.has_tag_selection() || self.side.has_type_selection();
        if !self.has_focus() && has_sel {
            self.selected_tags.clear();
            self.staged.sync_selected_tags(Vec::new());
            self.staged.sync_selected_types(Vec::new());
            self.set_query(STAR_QUERY)
        } else if !self.has_focus()
            && self.effective_selected_count() == 0
            && self.side.clear_finder_if_unpinned()
        {
            Ok(())
        } else {
            self.leave();
            Ok(())
        }
    }

    fn handle_step_focus(&mut self, delta: isize) -> Outcome {
        let focused = self.focused_items();
        if delta > 0 && self.has_more {
            let at_end = focus_nav_for(&self.items, &focused, true)
                .is_some_and(|nav| nav.index + 1 >= nav.total);
            if at_end {
                self.next_page()?;
            }
        }
        let next = step_focus_id(&self.items, &focused, delta, self.has_more);
        if let Some(id) = next {
            self.focus_on(vec![id]);
        }
        Ok(())
    }

    fn sync_mode_flags(&self, has_focus: bool, in_preview: bool) {
        self.mode.focus.set(has_focus);
        self.mode.delete_preview.set(in_preview);
        crate::ui::dnd::set_focus_active(has_focus);
        crate::ui::dnd::set_drag_blocked(in_preview);
        self.bar.set_locked(has_focus || in_preview);
    }

    fn refresh(&mut self) {
        let has_focus = self.has_focus();
        let in_preview = self.delete_preview.is_some();
        self.sync_mode_flags(has_focus, in_preview);
        let selected_count = self.effective_selected_count();
        if let Some(preview) = &self.delete_preview {
            if let Some(query) = &preview.preview_query {
                self.bar.show(&QueryBar::new(query));
            } else {
                self.bar.show(&self.query);
            }
            let icon = delete_preview_banner_icon(&preview.target);
            let (btn_text, detail, can_confirm) = delete_preview_banner_texts(
                &preview.target,
                preview.summary,
                selected_count,
            );
            self.list.show_delete_preview(Some((
                icon,
                &btn_text,
                &detail,
                can_confirm,
            )));
        } else {
            self.bar.show(&self.query);
            self.list.show_delete_preview(None);
        }
        let focused = self.focused_items();
        let stage_pin = self.focused_stage_pin(&focused);
        self.list
            .set_focus_preview_modes(&self.ui_prefs.data.focus_preview_modes);
        self.list.set_focus_preview_enabled(
            &self.ui_prefs.data.focus_preview_enabled,
        );
        self.list
            .set_focus_text_font_size(self.ui_prefs.data.focus_text_font_size);
        self.list
            .set_open_app_overrides(&self.ui_prefs.data.open_apps);
        self.list
            .set_view_menu_collapsed(self.ui_prefs.data.view_menu_collapsed);
        self.list.set_grid_size(self.ui_prefs.data.grid_card_size);
        self.list.set_list_size(self.ui_prefs.data.list_card_size);
        self.list
            .set_icon_mode(self.ui_prefs.data.item_icon_mode.clone());
        self.list
            .set_default_item_icons(&self.ui_prefs.data.default_item_icons);
        self.list
            .set_thumb_display_modes(&self.ui_prefs.data.thumb_display_modes);
        self.list
            .set_thumb_text_font_size(self.ui_prefs.data.thumb_text_font_size);
        self.list.set_list_columns(&self.ui_prefs.data.list_columns);
        self.list
            .set_list_column_widths(&self.ui_prefs.data.list_column_widths);
        self.list.set_favorites(&self.favorites);
        self.list.set_focus_nav(focus_nav_for(
            &self.items,
            &focused,
            self.has_more,
        ));
        self.list.show(
            self.list_view,
            in_preview,
            &focused,
            stage_pin,
            self.missing.clone(),
        );
        let was_focused = self.side.is_focused();
        if has_focus && !was_focused {
            self.selected_tags.clear();
        }
        let query_chips = analyze_query_chips(self.active_query());
        self.side.set_focused(has_focus);
        self.side.set_preview_readonly(in_preview);
        self.side.sync_query_chips(&query_chips);
        if !has_focus && !in_preview {
            self.selected_tags = query_chips.or_tags;
            if was_focused {
                self.sync_staged_or_chips();
            }
        }
        let targets = self.inspector_targets();
        let tags = self.target_tags(&targets);
        self.side
            .show_inspector(targets.len(), tags, self.tags_epoch);
        self.side.show_stage(&self.staged, in_preview);
        self.left_pane.show(&self.favorites, &self.query);
    }
}

impl SimpleComponent for App {
    type Input = Msg;
    type Output = ();
    type Init = ();
    type Root = gtk::ApplicationWindow;
    type Widgets = ();

    fn init_root() -> Self::Root {
        let window = gtk::ApplicationWindow::new(&relm4::main_application());
        window.set_title(Some("TTFM Selector (Mock)"));
        window.set_default_size(1200, 780);
        window
    }

    fn init(
        _init: Self::Init,
        window: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        style::load_css();
        crate::ui::install_default_icon_theme();
        let db = Db::with_samples().expect("the sample data must be creatable");
        let tx = sender.input_sender().clone();
        let status = gtk::Label::new(Some("準備完了"));
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let ctx = Ctx {
            tx: tx.clone(),
            db: Rc::new(db),
            panel: panel.clone(),
        };
        let (list, side, bar) =
            (Items::new(&ctx), Side::new(&ctx), Bar::new(&ctx));
        let left_pane = LeftPane::new(&ctx);
        window.set_titlebar(Some(&bar.header));
        let content = layout(&list, &side, &left_pane, &status);
        overlay.set_child(Some(&content));
        window.set_child(Some(&overlay));
        let modal = Modal::new(&overlay, &bar.controls);
        let mode = AppMode::default();
        route_keys(&window, &ctx, &modal, &mode.focus);
        side.bind_modifier_keys(&window);
        list.bind_modifier_keys(&window);
        route_outside_side_clicks(
            &window,
            &list.root,
            &side.inspector,
            &ctx,
            &mode.delete_preview,
        );
        let Startup {
            favorites,
            query,
            ui_prefs,
            drafts,
            problems,
        } = startup();
        let settings = Settings {
            show_left_pane_headers: ui_prefs.data.show_headers,
            keep_zero_rank_stage: ui_prefs.data.keep_zero_rank_stage,
            focus_preview_enabled: ui_prefs.data.focus_preview_enabled.clone(),
            ..Default::default()
        };
        left_pane.set_show_headers(ui_prefs.data.show_headers);
        left_pane.set_split(ui_prefs.data.split);
        side.apply_click_mode_prefs(ui_prefs.data.click_mode.clone());
        list.set_view_menu_collapsed(ui_prefs.data.view_menu_collapsed);
        list.set_grid_size(ui_prefs.data.grid_card_size);
        list.set_list_size(ui_prefs.data.list_card_size);
        list.set_icon_mode(ui_prefs.data.item_icon_mode.clone());
        list.set_default_item_icons(&ui_prefs.data.default_item_icons);
        list.set_thumb_display_modes(&ui_prefs.data.thumb_display_modes);
        list.set_thumb_text_font_size(ui_prefs.data.thumb_text_font_size);
        list.set_list_columns(&ui_prefs.data.list_columns);
        list.set_list_column_widths(&ui_prefs.data.list_column_widths);
        list.set_open_app_overrides(&ui_prefs.data.open_apps);
        list.set_favorites(&favorites);
        let flush_draft = list.draft_flusher();
        let modal_close = modal.clone();
        window.connect_close_request(move |_| {
            modal_close.cancel();
            flush_draft();
            gtk::glib::Propagation::Proceed
        });
        let initial_list_view = ui_prefs.data.list_view;
        let mut staged = StageShelf::default();
        staged.set_keep_zero_rank(ui_prefs.data.keep_zero_rank_stage);
        let mut model = App {
            db: ctx.db,
            window,
            bar,
            list,
            side,
            left_pane,
            modal,
            panel,
            tx,
            status,
            query,
            items: Vec::new(),
            has_more: false,
            loaded_query: None,
            focus: Vec::new(),
            focus_items: Vec::new(),
            selected_tags: Vec::new(),
            list_view: initial_list_view,
            staged,
            favorites,
            ui_prefs,
            drafts,
            missing: None,
            tags_epoch: 0,
            settings,
            delete_preview: None,
            all_selection: AllSelection::default(),
            mode,
            #[cfg(test)]
            templates_dir_override: None,
        };
        if let Err(err) = decay_rank_boosts(&model.db, now_unix_secs()) {
            model.note(err);
        }
        if let Err(message) = model.reload() {
            model.note(message);
        }
        if !problems.is_empty() {
            model.note(problems.join(" / "));
        }
        model.refresh();
        ComponentParts { model, widgets: () }
    }

    fn update(&mut self, msg: Self::Input, _sender: ComponentSender<Self>) {
        if matches!(msg, Msg::NextPage) && !self.has_more {
            return;
        }
        if let Err(message) = self.handle(msg) {
            self.note(message);
            self.window.error_bell();
        }
        self.refresh();
    }
}

pub fn run() {
    let app = RelmApp::new("io.github.coponhub.selector.mock")
        .with_args(vec!["mock".to_string()]);
    app.run::<App>(());
}
