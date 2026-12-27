//! Application layer orchestrating Relm4 messages, domain state, and UI.
//!
//! Submodules:
//! - `msg`: message enums (`Msg`, `LeftPaneMsg`, query-chip targets)
//! - `state`: shared UI/selection state (`AppMode`, `LoadedQuery`, `AllSelection`)
//! - `drops`: drag-and-drop execution and drop-planning helpers
//! - `create` / `edit` / `editor` / `focus` / `left_pane` / `query` / `refresh` / `routing` / `startup`

mod create;
pub(crate) mod drops;
mod edit;
mod editor;
mod focus;
mod left_pane;
mod msg;
mod query;
mod refresh;
mod routing;
mod startup;
mod state;
#[cfg(test)]
mod tests;

#[cfg(test)]
use std::path::PathBuf;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::{ComponentParts, ComponentSender, RelmApp, SimpleComponent};
use ttfm::types::ItemId;
use ttfm::{Item, TypedTag};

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
pub use self::msg::{ChipTarget, LeftPaneMsg, Msg, QueryApplyMode, SingleChip};
pub(crate) use self::routing::{
    blocked_by_delete_preview, blocked_by_focus, should_auto_clear_finder,
};
#[cfg(test)]
pub(crate) use self::routing::{
    editor_key_action, focus_key_action, key_action, EditorKeyAction, KeyAction,
};
use self::routing::{layout, route_keys, route_outside_side_clicks};
use self::startup::{startup, Startup};
pub use self::state::Outcome;
pub(crate) use self::state::{AllSelection, AppMode, LoadedQuery};
use crate::model::db::Db;
use crate::model::drafts::DraftStore;
use crate::model::favorites::FavoritesStore;
use crate::model::preview::{focus_nav_for, step_focus_id};
use crate::model::query::{QueryBar, STAR_QUERY};
use crate::model::rank_adjust::{decay_rank_boosts, now_unix_secs};
pub use crate::model::stage::{StageClickOutcome, StageId, StageShelf, Staged};
use crate::model::tags::{definable_tag, definable_type};
use crate::model::ui_prefs::UiPrefsStore;
use crate::ui::bar::Bar;
use crate::ui::dialogs::Settings;
use crate::ui::items::Items;
use crate::ui::left_pane::LeftPane;
use crate::ui::overlay::{Modal, Panel};
use crate::ui::side::{Side, SideAddKind};
use crate::ui::{style, Ctx};

const HISTORY_TAIL: usize = 32;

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
    pub(crate) all_selection: AllSelection,
    mode: AppMode,
    #[cfg(test)]
    templates_dir_override: Option<PathBuf>,
}

impl App {
    pub(crate) fn handle(&mut self, msg: Msg) -> Outcome {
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
                let next = !self.list_view;
                self.ui_prefs.set_list_view(next)?;
                self.list_view = next;
                Ok(())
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
            Msg::ClearAllSelection => {
                self.all_selection.clear();
                Ok(())
            }
            Msg::SelectionChanged => {
                let selected = self.list.selected();
                self.all_selection.sync_loaded(&self.items, &selected);
                let pairs = if self
                    .all_selection
                    .is_valid_for(self.active_query(), self.db.epoch())
                {
                    self.all_selection.resolved_items().unwrap_or_else(|| {
                        let ids = self
                            .resolve_selected_item_ids()
                            .unwrap_or(selected);
                        self.item_titles_by_ids(&ids)
                    })
                } else {
                    self.item_titles_by_ids(&selected)
                };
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
                let pairs = if self
                    .all_selection
                    .is_valid_for(self.active_query(), self.db.epoch())
                    && ids == self.list.selected()
                {
                    self.all_selection.resolved_items().unwrap_or_else(|| {
                        let resolved =
                            self.resolve_selected_item_ids().unwrap_or(ids);
                        self.item_titles_by_ids(&resolved)
                    })
                } else {
                    self.item_titles_by_ids(&ids)
                };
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
            Msg::RenameFocusedItem(id, name) => {
                self.rename_focused_item(id, name)
            }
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
                self.clear_selection();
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
}

impl App {
    #[cfg(test)]
    pub(crate) fn new_for_test(db: Rc<Db>, home: &std::path::Path) -> Self {
        let window = gtk::ApplicationWindow::builder().build();
        let (tx, _rx) = relm4::channel::<Msg>();
        let started = startup::startup_in(Ok(home.to_path_buf()));
        let mut model = Self::build_app(db, window, tx, started, false);
        model.reload().expect("test app reload must succeed");
        model.refresh();
        model
    }

    fn build_app(
        db: Rc<Db>,
        window: gtk::ApplicationWindow,
        tx: relm4::Sender<Msg>,
        started: Startup,
        with_titlebar: bool,
    ) -> Self {
        let status = gtk::Label::new(Some("準備完了"));
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let ctx = Ctx {
            tx: tx.clone(),
            db,
            panel: panel.clone(),
        };
        let (list, side, bar) =
            (Items::new(&ctx), Side::new(&ctx), Bar::new(&ctx));
        let left_pane = LeftPane::new(&ctx);
        if with_titlebar {
            window.set_titlebar(Some(&bar.header));
        }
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
            &modal,
            &mode.delete_preview,
        );
        let Startup {
            favorites,
            query,
            ui_prefs,
            drafts,
            problems,
        } = started;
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
        let panel_close = panel.downgrade();
        let modal_close = modal.downgrade();
        window.connect_close_request(move |_| {
            if let Some(panel) = panel_close.upgrade() {
                panel.close();
            }
            modal_close.cancel();
            flush_draft();
            gtk::glib::Propagation::Proceed
        });
        let initial_list_view = ui_prefs.data.list_view;
        let mut staged = StageShelf::default();
        staged.set_keep_zero_rank(ui_prefs.data.keep_zero_rank_stage);
        let model = App {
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
        if !problems.is_empty() {
            model.note(problems.join(" / "));
        }
        model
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
        let db = Rc::new(
            Db::with_samples().expect("the sample data must be creatable"),
        );
        let tx = sender.input_sender().clone();
        let started = startup();
        let startup_problems = started.problems.clone();
        let mut model = Self::build_app(db, window, tx, started, true);
        if let Err(err) = decay_rank_boosts(&model.db, now_unix_secs()) {
            model.note(err);
        }
        if let Err(message) = model.reload() {
            model.note(message);
        }
        if !startup_problems.is_empty() {
            model.note(startup_problems.join(" / "));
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
