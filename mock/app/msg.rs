use std::path::PathBuf;

use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use crate::model::new_item::CreateChoice;
use crate::model::open_apps::{OpenAppPref, ResolvedOpenApp};
use crate::model::pane_layout::{PaneArea, PaneSplit};
use crate::model::preview::{FocusPreviewMode, PreviewKind};
use crate::model::query::{ChipQueryRole, QueryFunc};
use crate::model::stage::StageId;
use crate::model::ui_prefs::ClickMode;
use crate::model::ui_prefs::ClickModePrefs;
use crate::model::view_prefs::{
    CardSize, DefaultItemKind, ItemIconMode, ThumbDisplayMode, ThumbItemKind,
};
use crate::ui::dnd::{Origin as DndOrigin, Payload, Zone};
use crate::ui::side::{SideAddKind, TagList};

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
                tags.iter().map(crate::model::tags::tag_text).collect()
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
    CreateNewItem(CreateChoice),
    Refresh,
}
