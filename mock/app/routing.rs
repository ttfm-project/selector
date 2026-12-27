use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::focus::configure_status_label;
use super::Msg;
use crate::ui::dnd::Zone;
use crate::ui::items::Items;
use crate::ui::left_pane::LeftPane;
use crate::ui::overlay::{Modal, Panel};
use crate::ui::side::Side;
use crate::ui::Ctx;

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

pub(super) fn layout(
    list: &Items,
    side: &Side,
    left_pane: &LeftPane,
    status: &gtk::Label,
) -> gtk::Box {
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.root.set_vexpand(true);
    center.append(&list.root);
    center.append(&side.stage);
    side.bind_stage_container(&center);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_position(860);
    paned.set_resize_end_child(false);
    paned.set_shrink_end_child(false);
    paned.set_start_child(Some(&center));
    paned.set_end_child(Some(&side.inspector));
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.append(&left_pane.root);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&paned);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&body);
    content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    configure_status_label(status);
    content.append(status);
    content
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
        | Msg::StartEditTag { .. }
        | Msg::EditSelectedTag
        | Msg::CommitEditTag { .. }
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
        | Msg::RemoveChipQuery { .. }
        | Msg::ClearSideQuery
        | Msg::FocusTag(_)
        | Msg::FocusType(_)
        | Msg::CopyText(_)
        | Msg::CopySelection
        | Msg::RemoveCutType(_)
        | Msg::ClearUnpinnedFinder
        | Msg::SetFocusPreviewMode(_, _)
        | Msg::SetFocusTextFontSize(_)
        | Msg::StartInlineEdit
        | Msg::SaveInlineEdit
        | Msg::OpenFocusedWith(_)
        | Msg::RenameFocusedItem(_, _)
        | Msg::SetOpenAppOverride { .. }
        | Msg::Dropped(_, _)
        | Msg::OpenSettings
        | Msg::OpenFirstRun
        | Msg::OpenCreateMenu { .. }
        | Msg::CreateNewItem(_)
        | Msg::Refresh => false,
    }
}

fn is_click_inside_box(
    picked: Option<&gtk::Widget>,
    container: &gtk::Box,
    panel: &Panel,
) -> bool {
    let Some(widget) = picked else {
        return false;
    };
    if *widget == *container.upcast_ref::<gtk::Widget>()
        || widget.is_ancestor(container)
    {
        return true;
    }
    panel.is_open()
        && panel.is_inside_card(widget)
        && panel.is_anchored_inside(container)
}

pub(crate) fn is_click_inside_side(
    picked: Option<&gtk::Widget>,
    inspector: &gtk::Box,
    panel: &Panel,
) -> bool {
    is_click_inside_box(picked, inspector, panel)
}

pub(crate) fn is_click_inside_preview_area(
    picked: Option<&gtk::Widget>,
    center: &gtk::Box,
    inspector: &gtk::Box,
    panel: &Panel,
) -> bool {
    is_click_inside_box(picked, center, panel)
        || is_click_inside_box(picked, inspector, panel)
}

pub(super) fn route_outside_side_clicks(
    window: &gtk::ApplicationWindow,
    center: &gtk::Box,
    inspector: &gtk::Box,
    ctx: &Ctx,
    modal: &Modal,
    preview_active: &Rc<Cell<bool>>,
) {
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (win, center, inspector, panel, tx, modal, preview) = (
        window.downgrade(),
        center.downgrade(),
        inspector.downgrade(),
        ctx.panel.downgrade(),
        ctx.tx.clone(),
        modal.downgrade(),
        preview_active.clone(),
    );
    click.connect_pressed(move |gesture, _, x, y| {
        let (
            Some(win),
            Some(center),
            Some(inspector),
            Some(panel),
            Some(modal),
        ) = (
            win.upgrade(),
            center.upgrade(),
            inspector.upgrade(),
            panel.upgrade(),
            modal.upgrade(),
        )
        else {
            return;
        };
        if modal.is_open() {
            return;
        }
        let picked = gesture
            .widget()
            .and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
        if preview.get()
            && !is_click_inside_preview_area(
                picked.as_ref(),
                &center,
                &inspector,
                &panel,
            )
        {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            tx.emit(Msg::CancelDeletePreview);
            return;
        }
        if !is_click_inside_side(picked.as_ref(), &inspector, &panel) {
            if crate::ui::focused_within(&inspector) {
                gtk::prelude::GtkWindowExt::set_focus(
                    &win,
                    None::<&gtk::Widget>,
                );
            }
            tx.emit(Msg::ClearUnpinnedFinder);
        }
    });
    window.add_controller(click);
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
        | Msg::CopyText(_)
        | Msg::CopySelection
        | Msg::SetFocusPreviewMode(_, _)
        | Msg::SetFocusTextFontSize(_)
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
        | Msg::StartEditTag { .. }
        | Msg::EditSelectedTag
        | Msg::CommitEditTag { .. }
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
        | Msg::CreateNewItem(_)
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
        | Msg::Dropped(_, Zone::QueryBlock(_))
        | Msg::OpenCreateMenu { .. }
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
        | Msg::StartEditTag { .. }
        | Msg::EditSelectedTag
        | Msg::CommitEditTag { .. }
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
        | Msg::SetFocusPreviewMode(_, _)
        | Msg::SetFocusTextFontSize(_)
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

pub(super) fn route_keys(
    window: &gtk::ApplicationWindow,
    ctx: &Ctx,
    modal: &Modal,
    focus_flag: &Rc<Cell<bool>>,
) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (panel, tx, modal, focus, focus_flag) = (
        ctx.panel.downgrade(),
        ctx.tx.clone(),
        modal.downgrade(),
        window.downgrade(),
        focus_flag.clone(),
    );
    keys.connect_key_pressed(move |_, key, _, state| {
        let (Some(panel), Some(modal), Some(focus)) =
            (panel.upgrade(), modal.upgrade(), focus.upgrade())
        else {
            return glib::Propagation::Proceed;
        };
        let widget = gtk::prelude::GtkWindowExt::focus(&focus);
        let typing = widget.as_ref().is_some_and(|w| w.is::<gtk::Text>());
        let editable_tv = widget
            .as_ref()
            .and_then(|w| w.downcast_ref::<gtk::TextView>())
            .filter(|tv| tv.is_editable());
        let text_selected = widget
            .as_ref()
            .and_then(|w| w.downcast_ref::<gtk::TextView>())
            .is_some_and(|tv| tv.buffer().has_selection());
        let overlaid = modal.is_open() || panel.is_open();
        match key {
            gdk::Key::Escape if modal.is_open() => {
                modal.cancel();
                return glib::Propagation::Stop;
            }
            gdk::Key::Escape if panel.cancel_inline_or_close() => {
                return glib::Propagation::Stop;
            }
            _ => {}
        }
        if let Some(tv) = editable_tv {
            return match editor_key_action(key, state, overlaid) {
                Some(EditorKeyAction::Save) => {
                    tx.emit(Msg::SaveInlineEdit);
                    glib::Propagation::Stop
                }
                Some(EditorKeyAction::Redo) => {
                    tv.buffer().redo();
                    glib::Propagation::Stop
                }
                Some(EditorKeyAction::Escape) => {
                    tx.emit(Msg::Escape);
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            };
        }
        match focus_key_action(
            key,
            state,
            focus_flag.get(),
            text_selected,
            typing,
            overlaid,
        ) {
            Some(KeyAction::Emit(msg)) => {
                tx.emit(msg);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    });
    window.add_controller(keys);
}
