use relm4::gtk::gdk;
use std::path::PathBuf;

use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use crate::browser::prefs::{
    CardSize, DefaultItemKind, ItemIconMode, ThumbDisplayMode, ThumbItemKind,
};
use crate::domain::prefs::ClickMode;
use crate::domain::prefs::ClickModePrefs;
use crate::domain::tags::VolatileDefTarget;
use crate::focus::open_apps::{OpenAppPref, ResolvedOpenApp};
use crate::focus::preview::FocusPreviewMode;
use crate::inspector::{SideAddKind, TagList};
use crate::kit::dnd::{Origin as DndOrigin, Payload, Zone};
use crate::navigation::layout::{PaneArea, PaneSplit};
use crate::operations::new_item::CreateChoice;
use crate::query_bar::{ChipQueryRole, QueryFunc};
use crate::stage::StageId;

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
            Self::Tags(tags) => {
                tags.iter().map(crate::domain::tags::tag_text).collect()
            }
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
    ClearAllSelection,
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
        label_only: bool,
    },
    StartEditType(TagType),
    EditSelectedTag,
    CommitEditTag {
        old: TypedTag,
        new: TypedTag,
        origin: DndOrigin,
    },
    CommitEditType {
        old: TagType,
        new: TagType,
    },
    StartFocusTitleEdit,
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
    SetSideTypeOverrides(Vec<String>, Vec<String>),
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
    SetFocusPreviewMode(FocusPreviewMode),
    SetFocusTextFontSize(u16),
    SetFocusTagViewMode(crate::focus::tag_area::model::FocusTagViewMode),
    SetFocusTagCollapsed(bool),
    SetFocusTagWidth(Option<i32>),
    SetFocusStowedHeight(Option<i32>),
    StowFocusType(TagType),
    RestoreFocusType {
        tag_type: TagType,
        ordered_types: Vec<TagType>,
        insert_before: Option<usize>,
    },
    ReorderFocusTypeRanks {
        ordered_types: Vec<TagType>,
        moving_type: TagType,
        insert_before: usize,
    },
    AttachTagWithRank {
        tag: TypedTag,
        ordered_types: Vec<TagType>,
        insert_before: Option<usize>,
        stow: bool,
    },
    FocusTagStepSelection(isize),
    FocusTagMoveTypeStep {
        tag_type: TagType,
        in_stowed: bool,
        delta: isize,
    },
    DeleteSelectedFocusTag,
    StartInlineEdit,
    SaveInlineEdit,
    OpenFocusedWith(ResolvedOpenApp),
    RenameFocusedItem(ItemId, String),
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
    ClickEmptyCreateCard {
        x: f64,
        y: f64,
    },
    RegisterVolatileDef(VolatileDefTarget),
    CreateNewItem(CreateChoice),
    Refresh,
}

// --- routing & key decoders ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorKeyAction {
    Save,
    Redo,
    Escape,
}

#[derive(Clone, Debug)]
pub enum KeyAction {
    Emit(Msg),
}

/// Return whether handling `msg` represents an interaction outside the
/// right pane that should auto-clear an unpinned finder filter.
pub(crate) fn should_auto_clear_finder(msg: &Msg) -> bool {
    match msg {
        Msg::ClickItem { .. }
        | Msg::ClickBackground
        | Msg::SelectAll
        | Msg::Enter
        | Msg::OpenFocused
        | Msg::DeleteFocused
        | Msg::FocusItems(_)
        | Msg::ToggleView
        | Msg::SetViewMenuCollapsed(_)
        | Msg::SetGridCardSize(_)
        | Msg::SetListCardSize(_)
        | Msg::SetItemIconMode(_)
        | Msg::SetDefaultItemIcon(_, _)
        | Msg::SetDefaultItemSymbol(_, _)
        | Msg::SetThumbDisplayMode(_, _)
        | Msg::SetThumbTextFontSize(_)
        | Msg::SetListColumns(_)
        | Msg::SetListColumnWidth(_, _)
        | Msg::ResetListColumnWidths
        | Msg::ToggleTrash
        | Msg::FilesDropped(_)
        | Msg::StageTempItems(_)
        | Msg::StagedClicked(_)
        | Msg::StageAddToSelection(_)
        | Msg::ToggleStagePin(_)
        | Msg::ToggleFocusedStagePin
        | Msg::StepFocus(_)
        | Msg::DemoteStage(_)
        | Msg::ReplaceBlock(_, _)
        | Msg::DeleteBlock(_)
        | Msg::SelectBlock(_, _)
        | Msg::WrapBlocks
        | Msg::ToggleRawMode
        | Msg::UpdateDraft(_)
        | Msg::CommitDraft
        | Msg::UndoQuery
        | Msg::RedoQuery
        | Msg::LeftPane(_) => true,
        Msg::SetQuery(_)
        | Msg::AppendQuery(_, _)
        | Msg::Reload
        | Msg::NextPage
        | Msg::SelectionChanged
        | Msg::ClearAllSelection
        | Msg::ConfirmDeletePreview
        | Msg::CancelDeletePreview
        | Msg::Escape
        | Msg::CreateTag(_)
        | Msg::RegisterVolatileDef(_)
        | Msg::StartEditTag { .. }
        | Msg::StartEditType(_)
        | Msg::EditSelectedTag
        | Msg::CommitEditTag { .. }
        | Msg::CommitEditType { .. }
        | Msg::StartFocusTitleEdit
        | Msg::TagEditError(_)
        | Msg::MoreTags(_)
        | Msg::SideAdd(_, _)
        | Msg::TagSelectionChanged(_)
        | Msg::TypeSelectionChanged(_)
        | Msg::PromoteStage(_)
        | Msg::StageTempTags(_)
        | Msg::StageTempTypes(_)
        | Msg::ApplyChipQuery { .. }
        | Msg::ApplyFuncQuery { .. }
        | Msg::UpdateClickModePrefs(_)
        | Msg::SetSideTypeOverrides(_, _)
        | Msg::RemoveChipQuery { .. }
        | Msg::ClearSideQuery
        | Msg::FocusTag(_)
        | Msg::FocusType(_)
        | Msg::CopyText(_)
        | Msg::CopySelection
        | Msg::RemoveCutType(_)
        | Msg::ClearUnpinnedFinder
        | Msg::SetFocusPreviewMode(_)
        | Msg::SetFocusTextFontSize(_)
        | Msg::SetFocusTagViewMode(_)
        | Msg::SetFocusTagCollapsed(_)
        | Msg::SetFocusTagWidth(_)
        | Msg::SetFocusStowedHeight(_)
        | Msg::StowFocusType(_)
        | Msg::RestoreFocusType { .. }
        | Msg::ReorderFocusTypeRanks { .. }
        | Msg::AttachTagWithRank { .. }
        | Msg::FocusTagStepSelection(_)
        | Msg::FocusTagMoveTypeStep { .. }
        | Msg::DeleteSelectedFocusTag
        | Msg::StartInlineEdit
        | Msg::SaveInlineEdit
        | Msg::OpenFocusedWith(_)
        | Msg::RenameFocusedItem(_, _)
        | Msg::SetOpenAppOverride { .. }
        | Msg::Dropped(_, _)
        | Msg::OpenSettings
        | Msg::OpenFirstRun
        | Msg::OpenCreateMenu { .. }
        | Msg::ClickEmptyCreateCard { .. }
        | Msg::CreateNewItem(_)
        | Msg::Refresh => false,
    }
}

/// Return true when `msg` mutates state or queries during Delete Preview Mode.
pub(crate) fn blocked_by_delete_preview(msg: &Msg, in_preview: bool) -> bool {
    if !in_preview {
        return false;
    }
    match msg {
        Msg::ConfirmDeletePreview
        | Msg::CancelDeletePreview
        | Msg::ToggleTrash
        | Msg::Escape
        | Msg::ClickItem { .. }
        | Msg::ClickBackground
        | Msg::SelectionChanged
        | Msg::SelectAll
        | Msg::ClearAllSelection
        | Msg::FocusItems(_)
        | Msg::FocusTag(_)
        | Msg::FocusType(_)
        | Msg::Enter
        | Msg::OpenFocused
        | Msg::NextPage
        | Msg::Reload
        | Msg::ToggleView
        | Msg::SetViewMenuCollapsed(_)
        | Msg::SetGridCardSize(_)
        | Msg::SetListCardSize(_)
        | Msg::SetItemIconMode(_)
        | Msg::SetDefaultItemIcon(_, _)
        | Msg::SetDefaultItemSymbol(_, _)
        | Msg::SetThumbDisplayMode(_, _)
        | Msg::SetThumbTextFontSize(_)
        | Msg::SetListColumns(_)
        | Msg::SetListColumnWidth(_, _)
        | Msg::ResetListColumnWidths
        | Msg::MoreTags(_)
        | Msg::SetSideTypeOverrides(_, _)
        | Msg::CopyText(_)
        | Msg::CopySelection
        | Msg::SetFocusPreviewMode(_)
        | Msg::SetFocusTextFontSize(_)
        | Msg::SetFocusTagViewMode(_)
        | Msg::SetFocusTagCollapsed(_)
        | Msg::SetFocusTagWidth(_)
        | Msg::SetFocusStowedHeight(_)
        | Msg::FocusTagStepSelection(_)
        | Msg::OpenFocusedWith(_)
        | Msg::StepFocus(_)
        | Msg::ClearUnpinnedFinder
        | Msg::TagEditError(_)
        | Msg::Refresh => false,
        Msg::SetQuery(_)
        | Msg::AppendQuery(_, _)
        | Msg::ReplaceBlock(_, _)
        | Msg::DeleteBlock(_)
        | Msg::SelectBlock(_, _)
        | Msg::WrapBlocks
        | Msg::ToggleRawMode
        | Msg::UpdateDraft(_)
        | Msg::CommitDraft
        | Msg::DeleteFocused
        | Msg::CreateTag(_)
        | Msg::RegisterVolatileDef(_)
        | Msg::StartEditTag { .. }
        | Msg::StartEditType(_)
        | Msg::EditSelectedTag
        | Msg::CommitEditTag { .. }
        | Msg::CommitEditType { .. }
        | Msg::StartFocusTitleEdit
        | Msg::SideAdd(_, _)
        | Msg::TagSelectionChanged(_)
        | Msg::TypeSelectionChanged(_)
        | Msg::PromoteStage(_)
        | Msg::StageTempItems(_)
        | Msg::StageTempTags(_)
        | Msg::StageTempTypes(_)
        | Msg::ApplyChipQuery { .. }
        | Msg::ApplyFuncQuery { .. }
        | Msg::UpdateClickModePrefs(_)
        | Msg::RemoveChipQuery { .. }
        | Msg::ClearSideQuery
        | Msg::StagedClicked(_)
        | Msg::StageAddToSelection(_)
        | Msg::UndoQuery
        | Msg::RedoQuery
        | Msg::ToggleStagePin(_)
        | Msg::DemoteStage(_)
        | Msg::RemoveCutType(_)
        | Msg::ToggleFocusedStagePin
        | Msg::Dropped(_, _)
        | Msg::FilesDropped(_)
        | Msg::OpenSettings
        | Msg::OpenFirstRun
        | Msg::OpenCreateMenu { .. }
        | Msg::ClickEmptyCreateCard { .. }
        | Msg::CreateNewItem(_)
        | Msg::StowFocusType(_)
        | Msg::RestoreFocusType { .. }
        | Msg::ReorderFocusTypeRanks { .. }
        | Msg::AttachTagWithRank { .. }
        | Msg::FocusTagMoveTypeStep { .. }
        | Msg::DeleteSelectedFocusTag
        | Msg::StartInlineEdit
        | Msg::SaveInlineEdit
        | Msg::SetOpenAppOverride { .. }
        | Msg::RenameFocusedItem(_, _)
        | Msg::LeftPane(_) => true,
    }
}

/// Return true when `msg` targets query-bar structure locked during Focus Mode.
pub(crate) fn blocked_by_focus(msg: &Msg, has_focus: bool) -> bool {
    if !has_focus {
        return false;
    }
    match msg {
        Msg::ReplaceBlock(_, _)
        | Msg::DeleteBlock(_)
        | Msg::SelectBlock(_, _)
        | Msg::WrapBlocks
        | Msg::ToggleRawMode
        | Msg::UpdateDraft(_)
        | Msg::CommitDraft
        | Msg::Dropped(_, Zone::Query)
        | Msg::Dropped(_, Zone::QueryInsert(_))
        | Msg::Dropped(_, Zone::QueryBlock(_))
        | Msg::OpenCreateMenu { .. }
        | Msg::ClickEmptyCreateCard { .. }
        | Msg::CreateNewItem(_) => true,
        Msg::SetQuery(_)
        | Msg::AppendQuery(_, _)
        | Msg::ToggleView
        | Msg::SetViewMenuCollapsed(_)
        | Msg::SetGridCardSize(_)
        | Msg::SetListCardSize(_)
        | Msg::SetItemIconMode(_)
        | Msg::SetDefaultItemIcon(_, _)
        | Msg::SetDefaultItemSymbol(_, _)
        | Msg::SetThumbDisplayMode(_, _)
        | Msg::SetThumbTextFontSize(_)
        | Msg::SetListColumns(_)
        | Msg::SetListColumnWidth(_, _)
        | Msg::ResetListColumnWidths
        | Msg::Reload
        | Msg::NextPage
        | Msg::ClickItem { .. }
        | Msg::ClickBackground
        | Msg::SelectionChanged
        | Msg::SelectAll
        | Msg::ClearAllSelection
        | Msg::OpenFocused
        | Msg::DeleteFocused
        | Msg::ConfirmDeletePreview
        | Msg::CancelDeletePreview
        | Msg::ToggleTrash
        | Msg::Enter
        | Msg::Escape
        | Msg::CreateTag(_)
        | Msg::RegisterVolatileDef(_)
        | Msg::StartEditTag { .. }
        | Msg::StartEditType(_)
        | Msg::EditSelectedTag
        | Msg::CommitEditTag { .. }
        | Msg::CommitEditType { .. }
        | Msg::StartFocusTitleEdit
        | Msg::TagEditError(_)
        | Msg::MoreTags(_)
        | Msg::SideAdd(_, _)
        | Msg::TagSelectionChanged(_)
        | Msg::TypeSelectionChanged(_)
        | Msg::PromoteStage(_)
        | Msg::StageTempItems(_)
        | Msg::StageTempTags(_)
        | Msg::StageTempTypes(_)
        | Msg::ApplyChipQuery { .. }
        | Msg::ApplyFuncQuery { .. }
        | Msg::UpdateClickModePrefs(_)
        | Msg::SetSideTypeOverrides(_, _)
        | Msg::RemoveChipQuery { .. }
        | Msg::ClearSideQuery
        | Msg::StagedClicked(_)
        | Msg::StageAddToSelection(_)
        | Msg::FocusItems(_)
        | Msg::FocusTag(_)
        | Msg::FocusType(_)
        | Msg::CopyText(_)
        | Msg::CopySelection
        | Msg::UndoQuery
        | Msg::RedoQuery
        | Msg::ToggleStagePin(_)
        | Msg::DemoteStage(_)
        | Msg::RemoveCutType(_)
        | Msg::ClearUnpinnedFinder
        | Msg::ToggleFocusedStagePin
        | Msg::SetFocusPreviewMode(_)
        | Msg::SetFocusTextFontSize(_)
        | Msg::SetFocusTagViewMode(_)
        | Msg::SetFocusTagCollapsed(_)
        | Msg::SetFocusTagWidth(_)
        | Msg::SetFocusStowedHeight(_)
        | Msg::StowFocusType(_)
        | Msg::RestoreFocusType { .. }
        | Msg::ReorderFocusTypeRanks { .. }
        | Msg::AttachTagWithRank { .. }
        | Msg::FocusTagStepSelection(_)
        | Msg::FocusTagMoveTypeStep { .. }
        | Msg::DeleteSelectedFocusTag
        | Msg::StartInlineEdit
        | Msg::SaveInlineEdit
        | Msg::OpenFocusedWith(_)
        | Msg::RenameFocusedItem(_, _)
        | Msg::SetOpenAppOverride { .. }
        | Msg::StepFocus(_)
        | Msg::Dropped(_, _)
        | Msg::FilesDropped(_)
        | Msg::OpenSettings
        | Msg::OpenFirstRun
        | Msg::LeftPane(_)
        | Msg::Refresh => false,
    }
}

pub fn key_action(
    key: gdk::Key,
    state: gdk::ModifierType,
    typing: bool,
    overlaid: bool,
) -> Option<KeyAction> {
    if typing || overlaid {
        return None;
    }
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK)
        && !state.contains(gdk::ModifierType::ALT_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let no_mods = !state.intersects(
        gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::SHIFT_MASK
            | gdk::ModifierType::ALT_MASK,
    );
    match key {
        gdk::Key::Escape => Some(KeyAction::Emit(Msg::Escape)),
        gdk::Key::F2 if no_mods => Some(KeyAction::Emit(Msg::EditSelectedTag)),
        gdk::Key::Return | gdk::Key::KP_Enter => {
            Some(KeyAction::Emit(Msg::Enter))
        }
        gdk::Key::z | gdk::Key::Z if ctrl => {
            let msg = if shift {
                Msg::RedoQuery
            } else {
                Msg::UndoQuery
            };
            Some(KeyAction::Emit(msg))
        }
        gdk::Key::y | gdk::Key::Y if ctrl && !shift => {
            Some(KeyAction::Emit(Msg::RedoQuery))
        }
        gdk::Key::c | gdk::Key::C if ctrl && !shift => {
            Some(KeyAction::Emit(Msg::CopySelection))
        }
        gdk::Key::a | gdk::Key::A if ctrl && !shift => {
            Some(KeyAction::Emit(Msg::SelectAll))
        }
        _ => None,
    }
}

pub fn focus_key_action(
    key: gdk::Key,
    state: gdk::ModifierType,
    has_focus: bool,
    text_selected: bool,
    typing: bool,
    overlaid: bool,
) -> Option<KeyAction> {
    if typing || overlaid {
        return None;
    }
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK)
        && !state.contains(gdk::ModifierType::ALT_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    if text_selected
        && ctrl
        && !shift
        && matches!(key, gdk::Key::c | gdk::Key::C)
    {
        return None;
    }
    let mods = state
        & (gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::SHIFT_MASK
            | gdk::ModifierType::ALT_MASK);
    if has_focus && mods.is_empty() {
        match key {
            gdk::Key::Left => return Some(KeyAction::Emit(Msg::StepFocus(-1))),
            gdk::Key::Right => return Some(KeyAction::Emit(Msg::StepFocus(1))),
            gdk::Key::p | gdk::Key::P => {
                return Some(KeyAction::Emit(Msg::ToggleFocusedStagePin));
            }
            gdk::Key::Delete => {
                return Some(KeyAction::Emit(Msg::DeleteFocused));
            }
            _ => {}
        }
    }
    key_action(key, state, typing, overlaid)
}

pub fn editor_key_action(
    key: gdk::Key,
    state: gdk::ModifierType,
    overlaid: bool,
) -> Option<EditorKeyAction> {
    if overlaid {
        return None;
    }
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK)
        && !state.contains(gdk::ModifierType::ALT_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    match key {
        gdk::Key::Escape => Some(EditorKeyAction::Escape),
        gdk::Key::s | gdk::Key::S if ctrl && !shift => {
            Some(EditorKeyAction::Save)
        }
        gdk::Key::y | gdk::Key::Y if ctrl && !shift => {
            Some(EditorKeyAction::Redo)
        }
        _ => None,
    }
}
