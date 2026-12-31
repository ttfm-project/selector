use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use crate::app::Msg;
use crate::domain::QueryCompleter;
pub mod adder;
pub mod block;
mod chips;
mod tokens;

use crate::navigation::history::HistoryStore;

pub use self::chips::{
    analyze_query_chips, remove_and_tag, remove_and_type, remove_diff_tag,
    remove_diff_type, remove_func_tag, remove_func_type, remove_nest_type,
    remove_or_tag, remove_or_type, ChipQueryRole, QueryChipStates,
};
pub use self::tokens::{
    apply_func_to_block, block_has_parts, blocks, delete_block,
    insert_operands_at, invalid_blocks, is_blockable, is_operator, is_paren,
    join_all_and, join_all_diff, join_all_nest, join_all_or, join_blocks,
    join_chain_with, join_operands_with, join_with, normalize_blocks,
    normalize_pasted_query, normalized, operators, parse_query_tree,
    part_candidate_query, part_text, partial_type, replace_block_part,
    split_comparison_label, validate, wrap_blocks, BlockPart, QueryElem,
    QueryFunc,
};
#[cfg(test)]
#[allow(unused_imports)]
pub use self::tokens::{
    is_func_open, is_open_paren, is_projection_or_nest_expr, join_and,
    join_diff, join_nest,
};

pub const STAR_QUERY: &str = "*:*";
pub const HISTORY_MAX_ROWS: usize = 19;
pub const HISTORY_SLICE_SPAN: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub age: usize,
    pub text: String,
    pub query: String,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySlice {
    pub base_age: usize,
    pub scroll_age: usize,
    pub total_loaded: usize,
    pub has_older: bool,
    pub entries: Vec<HistoryEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryBar {
    pub committed: String,
    pub draft: String,
    pub error: Option<String>,
    pub raw_mode: bool,
    history: HistoryStore,
    history_warning: Option<String>,
    selected_age: usize,
    scroll_age: usize,
    anchor: Option<usize>,
    cursor: Option<usize>,
}

impl QueryBar {
    pub fn new(initial: &str) -> Self {
        Self {
            committed: initial.to_string(),
            draft: initial.to_string(),
            error: None,
            raw_mode: false,
            history: HistoryStore::in_memory(initial),
            history_warning: None,
            selected_age: 0,
            scroll_age: 0,
            anchor: None,
            cursor: None,
        }
    }

    pub fn with_history(
        history: HistoryStore,
        home: &str,
    ) -> Result<Self, String> {
        let home = normalized(home);
        validate(home)
            .map_err(|error| format!("ホームのクエリが不正です: {error}"))?;
        let mut bar = Self::new(home);
        bar.history = history;
        bar.record(home);
        Ok(bar)
    }

    pub fn take_history_warning(&mut self) -> Option<String> {
        self.history_warning.take()
    }

    fn record(&mut self, text: &str) {
        self.history_warning = None;
        if let Err(err) = self.history.append(text) {
            self.history_warning = Some(err);
        }
        if let Err(err) = self.history.ensure_loaded(HISTORY_MAX_ROWS) {
            if self.history_warning.is_none() {
                self.history_warning = Some(err);
            }
        }
        self.selected_age = 0;
        self.scroll_age = 0;
    }

    pub fn set_draft(&mut self, text: &str) {
        self.draft = text.to_string();
        self.error = None;
    }

    pub fn blocks(&self) -> Vec<String> {
        blocks(&self.draft)
    }

    pub fn shows_raw(&self) -> bool {
        let needs_raw =
            validate(&self.draft).is_ok() && !is_blockable(&self.draft);
        self.raw_mode || needs_raw
    }

    pub fn base(&self) -> &str {
        if self.error.is_some() {
            &self.draft
        } else {
            &self.committed
        }
    }

    fn show(&mut self, text: &str) {
        self.committed = text.to_string();
        self.draft = text.to_string();
        self.error = None;
        self.anchor = None;
        self.cursor = None;
    }

    pub fn submit(&mut self, text: &str) -> Result<bool, String> {
        let text = normalized(text);
        if let Err(message) = validate(text) {
            self.draft = text.to_string();
            self.error = Some(message);
            return Ok(false);
        }
        self.record(text);
        self.show(text);
        Ok(true)
    }

    pub fn select_history(&mut self, age: usize) -> Result<bool, String> {
        self.history.ensure_loaded(age + 1)?;
        let Some(text) = self.history.from_newest(age).map(str::to_string)
        else {
            return Ok(false);
        };
        self.selected_age = age;
        self.show(normalized(&text));
        Ok(true)
    }

    /// Step to the next older history entry and keep it in view.
    pub fn undo_history(&mut self) -> Result<bool, String> {
        let Some(next) = self.selected_age.checked_add(1) else {
            return Ok(false);
        };
        if !self.select_history(next)? {
            return Ok(false);
        }
        self.keep_selected_in_scroll();
        Ok(true)
    }

    /// Step to the next newer history entry and keep it in view.
    pub fn redo_history(&mut self) -> Result<bool, String> {
        let Some(prev) = self.selected_age.checked_sub(1) else {
            return Ok(false);
        };
        if !self.select_history(prev)? {
            return Ok(false);
        }
        self.keep_selected_in_scroll();
        Ok(true)
    }

    fn keep_selected_in_scroll(&mut self) {
        if self.selected_age < self.scroll_age {
            self.scroll_age = self.selected_age;
        } else if self.selected_age >= self.scroll_age + HISTORY_MAX_ROWS {
            self.scroll_age = self.selected_age + 1 - HISTORY_MAX_ROWS;
        }
    }

    #[cfg(test)]
    pub fn selected_age(&self) -> usize {
        self.selected_age
    }

    pub fn scroll_history(
        &mut self,
        delta: isize,
        visible_rows: usize,
    ) -> Result<(), String> {
        let loaded = self.history.entries().len();
        let current = self.scroll_age.min(loaded.saturating_sub(visible_rows));
        let target = current.saturating_add_signed(delta);
        self.history.ensure_loaded(target + visible_rows)?;
        let max_scroll =
            self.history.entries().len().saturating_sub(visible_rows);
        self.scroll_age = target.min(max_scroll);
        Ok(())
    }

    pub fn history_slice(&self) -> HistorySlice {
        let total_loaded = self.history.entries().len();
        let has_older = self.history.has_older();
        let base_age = self.scroll_age.saturating_sub(HISTORY_SLICE_SPAN);
        let end = (self.scroll_age + HISTORY_SLICE_SPAN).min(total_loaded);
        let entries = (base_age..end)
            .filter_map(|age| {
                let query = self.history.from_newest(age)?.to_string();
                let current = age == self.selected_age;
                let text = if current {
                    self.draft.clone()
                } else {
                    query.clone()
                };
                Some(HistoryEntry {
                    age,
                    text,
                    query,
                    current,
                })
            })
            .collect();
        HistorySlice {
            base_age,
            scroll_age: self.scroll_age,
            total_loaded,
            has_older,
            entries,
        }
    }

    pub fn select_block(&mut self, index: usize, extend: bool) {
        if extend && self.anchor.is_some() {
            self.cursor = Some(index);
        } else {
            self.anchor = Some(index);
            self.cursor = None;
        }
    }

    pub fn selected_blocks(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        let cursor = self.cursor.unwrap_or(anchor);
        Some((anchor.min(cursor), anchor.max(cursor)))
    }

    pub fn wrapped(&self) -> Option<String> {
        let (start, end) = self.selected_blocks()?;
        wrap_blocks(&self.blocks(), start, end).map(|t| join_blocks(&t))
    }

    pub fn edited(&self, apply: impl FnOnce(&mut Vec<String>)) -> String {
        let mut tokens = self.blocks();
        apply(&mut tokens);
        normalize_blocks(&mut tokens);
        join_blocks(&tokens)
    }

    #[cfg(test)]
    pub fn appended(&self, operands: &[String]) -> String {
        join_and(self.base(), operands)
    }

    pub fn appended_with(&self, operator: &str, operands: &[String]) -> String {
        join_operands_with(self.base(), operator, operands)
    }

    pub fn appended_chain_with(
        &self,
        operator: &str,
        operands: &[String],
    ) -> String {
        join_chain_with(self.base(), operator, operands)
    }

    pub fn appended_all(&self, operands: &[String]) -> String {
        join_all_and(self.base(), operands)
    }

    pub fn appended_or(&self, operands: &[String]) -> String {
        join_all_or(self.base(), operands)
    }

    pub fn appended_diff(&self, operands: &[String]) -> String {
        join_all_diff(self.base(), operands)
    }

    pub fn prepended_nest(&self, operands: &[String]) -> String {
        join_all_nest(self.base(), operands)
    }

    pub fn is_blank(&self) -> bool {
        self.base().trim() == STAR_QUERY
    }

    pub fn joined(&self, operator: &str, operand: &str) -> String {
        join_with(self.base(), operator, operand)
    }
}

// --- bar ---

use self::adder::{Adder, Mode};
use self::block::{build_query_tree, BlockView, BracketHandle};
use crate::domain::identicon::{plan_label_compaction, CompactSlot};
use crate::kit::dnd::{self, Zone};
use crate::kit::overlay::WeakPanel;
use crate::kit::window::{
    keep_window_handle_off_bar, pack_window_buttons, WINDOW_DRAG_MARGIN,
};
use crate::kit::{
    button, clear, focused_within, icon_button, scrolled, set_class, Tx,
    UiShell,
};

pub struct Bar {
    pub header: gtk::HeaderBar,
    pub controls: gtk::Box,
    shell: UiShell,
    completer: Rc<dyn QueryCompleter>,
    frame: gtk::Box,
    blocks: gtk::Box,
    blank: Rc<Blank>,
    blocks_page: gtk::ScrolledWindow,
    raw: gtk::Entry,
    mode: gtk::Button,
    wrap: gtk::Button,
    error: gtk::Button,
    tokens: RefCell<Vec<String>>,
    block_views: Rc<RefCell<Vec<BlockView>>>,
    bracket_handles: Rc<RefCell<Vec<BracketHandle>>>,
    gap_widgets: Rc<RefCell<Vec<gtk::Widget>>>,
    last_blocks_budget: Rc<Cell<i32>>,
    syncing: Rc<Cell<bool>>,
    pending_drafts: Rc<RefCell<VecDeque<String>>>,
    shown_draft: RefCell<String>,
}

struct Blank {
    label: gtk::Label,
    adder: Adder,
    panel: WeakPanel,
    blank: Rc<Cell<bool>>,
    editing: Rc<Cell<bool>>,
}

impl Blank {
    fn sync(&self) {
        let blank = self.blank.get();
        let busy = self.panel.upgrade().is_some_and(|p| p.is_open())
            || !self.adder.is_empty();
        let editing = self.editing.get() && blank && busy;
        self.editing.set(editing);
        self.label.set_visible(blank && !editing);
        self.adder.root.set_visible(!blank || editing);
        self.adder.set_joinable(!blank);
    }

    fn begin(&self) {
        if !self.blank.get() || self.editing.get() || !self.label.is_mapped() {
            return;
        }
        self.editing.set(true);
        self.label.set_visible(false);
        self.adder.root.set_visible(true);
        let adder = self.adder.clone();
        glib::idle_add_local_once(move || adder.offer_types());
    }
}

const ADD: Mode = Mode {
    tip: "条件を追加 (Type / 値をクリック)",
    join: "&",
    done: |join, operand| Msg::AppendQuery(join.to_string(), operand),
    candidates: |completer, query| completer.operand_candidates(query),
    compares: true,
};

pub(super) fn mode_icon(raw: bool) -> &'static str {
    if raw {
        "view-app-grid-symbolic"
    } else {
        "input-keyboard-symbolic"
    }
}

fn settings_button(shell: &UiShell) -> gtk::Button {
    let menu = gtk::Button::from_icon_name("emblem-system-symbolic");
    menu.set_tooltip_text(Some("メニュー・設定"));
    let shell = shell.clone();
    menu.connect_clicked(move |menu| {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let entries = [
            ("設定 (Preferences)", Msg::OpenSettings),
            ("初回セットアップ", Msg::OpenFirstRun),
        ];
        for (label, msg) in entries {
            content.append(&shell.panel.button(label, &shell.tx, msg));
        }
        shell.panel.toggle(menu, &content);
    });
    menu
}

fn submit_raw(tx: &Tx, raw: &gtk::Entry) {
    tx.emit(Msg::SetQuery(raw.text().to_string()));
}

fn draft_raw(
    tx: &Tx,
    syncing: &Cell<bool>,
    pending: &RefCell<VecDeque<String>>,
    raw: &gtk::Entry,
) {
    if syncing.get() {
        return;
    }
    let text = raw.text().to_string();
    pending.borrow_mut().push_back(text.clone());
    tx.emit(Msg::UpdateDraft(text));
}

pub(super) fn insert_pasted_query(raw: &gtk::Entry, pasted: &str) {
    let text = normalize_pasted_query(pasted);
    if let Some((start, end)) = raw.selection_bounds() {
        raw.delete_text(start, end);
    }
    let mut pos = raw.position();
    raw.insert_text(&text, &mut pos);
    raw.set_position(pos);
}

fn wire_raw_paste(raw: &gtk::Entry) {
    let Some(delegate) = raw.delegate() else {
        return;
    };
    let entry_weak = raw.downgrade();
    delegate.connect_local("paste-clipboard", false, move |values| {
        let Some(entry) = entry_weak.upgrade() else {
            return None;
        };
        if let Ok(obj) = values[0].get::<glib::Object>() {
            obj.stop_signal_emission_by_name("paste-clipboard");
        }
        let clipboard = WidgetExt::display(&entry).clipboard();
        let entry_async = entry.clone();
        clipboard.read_text_async(None::<&gtk::gio::Cancellable>, move |res| {
            // Non-text or empty clipboard payloads are intentionally ignored.
            if let Ok(Some(text)) = res {
                insert_pasted_query(&entry_async, &text);
            }
        });
        None
    });
}

fn raw_entry(
    tx: &Tx,
    syncing: &Rc<Cell<bool>>,
    pending: &Rc<RefCell<VecDeque<String>>>,
) -> gtk::Entry {
    let raw = gtk::Entry::new();
    raw.set_has_frame(false);
    raw.set_hexpand(true);
    raw.set_placeholder_text(Some(STAR_QUERY));
    wire_raw_paste(&raw);
    let submit = tx.clone();
    raw.connect_activate(move |raw| submit_raw(&submit, raw));
    let (typed, quiet, queued) = (tx.clone(), syncing.clone(), pending.clone());
    raw.connect_changed(move |raw| draft_raw(&typed, &quiet, &queued, raw));
    let focus = gtk::EventControllerFocus::new();
    let left = tx.clone();
    focus.connect_leave(move |_| left.emit(Msg::CommitDraft));
    raw.add_controller(focus);
    raw
}

fn external_draft_change(
    shown_draft: &RefCell<String>,
    pending: &RefCell<VecDeque<String>>,
    next: &str,
) -> bool {
    let unchanged = *shown_draft.borrow() == next;
    shown_draft.replace(next.to_string());
    if unchanged {
        return false;
    }
    let mut queue = pending.borrow_mut();
    if queue.front().is_some_and(|draft| draft == next) {
        queue.pop_front();
        return false;
    }
    queue.clear();
    true
}

fn sync_block_compaction(
    blocks_page: &gtk::ScrolledWindow,
    adder_root: &gtk::Box,
    views: &[BlockView],
    last_budget: &Cell<i32>,
    force: bool,
) {
    let avail = blocks_page.width();
    if avail <= 0 {
        return;
    }
    let adder_w = if adder_root.is_visible() {
        adder_root.measure(gtk::Orientation::Horizontal, -1).1 + 4
    } else {
        0
    };
    let budget = (avail - adder_w).max(1);
    if !force && budget == last_budget.get() {
        return;
    }
    last_budget.set(budget);
    let slots: Vec<CompactSlot> = views.iter().map(BlockView::slot).collect();
    for (view, compact) in
        views.iter().zip(plan_label_compaction(&slots, 4, budget))
    {
        view.set_compacted(compact);
    }
}

fn for_resize(
    hadj: &gtk::Adjustment,
    blocks_page: &gtk::ScrolledWindow,
    adder: &gtk::Box,
    views: &Rc<RefCell<Vec<BlockView>>>,
    budget: &Rc<Cell<i32>>,
) {
    let (p1, a1, v1, b1) = (
        blocks_page.downgrade(),
        adder.downgrade(),
        Rc::downgrade(views),
        Rc::downgrade(budget),
    );
    hadj.connect_changed(move |_| {
        if let (Some(p), Some(a), Some(v), Some(b)) =
            (p1.upgrade(), a1.upgrade(), v1.upgrade(), b1.upgrade())
        {
            sync_block_compaction(&p, &a, &v.borrow(), &b, false);
        }
    });
    let (p2, a2, v2, b2) = (
        blocks_page.downgrade(),
        adder.downgrade(),
        Rc::downgrade(views),
        Rc::downgrade(budget),
    );
    hadj.connect_notify_local(Some("page-size"), move |_, _| {
        if let (Some(p), Some(a), Some(v), Some(b)) =
            (p2.upgrade(), a2.upgrade(), v2.upgrade(), b2.upgrade())
        {
            sync_block_compaction(&p, &a, &v.borrow(), &b, false);
        }
    });
}

fn dismiss_panel_on_press(header: &gtk::HeaderBar, shell: &UiShell) {
    let press = gtk::GestureClick::new();
    press.set_button(0);
    press.set_propagation_phase(gtk::PropagationPhase::Capture);
    let panel = shell.panel.clone();
    press.connect_pressed(move |_, _, _, _| panel.dismiss());
    header.add_controller(press);
}

impl Bar {
    pub fn new(shell: &UiShell, completer: Rc<dyn QueryCompleter>) -> Self {
        let tx = &shell.tx;
        let header = gtk::HeaderBar::new();
        header.set_decoration_layout(Some(":close"));
        dismiss_panel_on_press(&header, shell);
        pack_window_buttons(&header);

        let frame = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        frame.set_size_request(200, 38);
        frame.set_hexpand(true);
        frame.set_margin_end(WINDOW_DRAG_MARGIN);
        frame.add_css_class("ttql-input-box");
        keep_window_handle_off_bar(&header, &frame);
        dnd::drop_target(&frame, tx, || Zone::Query);

        let mode = icon_button(
            mode_icon(false),
            "ブロック表示 / テキスト入力 切替",
            tx,
            Msg::ToggleRawMode,
        );
        mode.set_valign(gtk::Align::Center);
        mode.set_margin_end(6);

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_valign(gtk::Align::Center);
        let blocks = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let blank = gtk::Label::new(Some(STAR_QUERY));
        blank.add_css_class("query-blank");
        blank.set_tooltip_text(Some("条件なし (クリックして条件を追加)"));
        row.append(&blank);
        row.append(&blocks);
        let adder = Adder::new(shell, completer.clone(), ADD);
        row.append(&adder.root);
        let blank = Rc::new(Blank {
            label: blank,
            adder,
            panel: shell.panel.downgrade(),
            blank: Rc::default(),
            editing: Rc::default(),
        });
        let state = Rc::downgrade(&blank);
        shell.panel.on_close(move || {
            if let Some(state) = state.upgrade() {
                state.sync();
            }
        });
        let click = gtk::GestureClick::new();
        let state = Rc::downgrade(&blank);
        click.connect_released(move |_, _, _, _| {
            if let Some(state) = state.upgrade() {
                state.begin();
            }
        });
        frame.add_controller(click);
        let adder_ref = blank.adder.root.clone();
        let block_views: Rc<RefCell<Vec<BlockView>>> = Rc::default();
        let bracket_handles: Rc<RefCell<Vec<BracketHandle>>> = Rc::default();
        let gap_widgets: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
        let last_blocks_budget = Rc::new(Cell::new(0));
        let b_drag = Rc::downgrade(&bracket_handles);
        let g_drag = Rc::downgrade(&gap_widgets);
        dnd::on_active_drag_changed(move |payload| {
            let (Some(brackets), Some(gaps)) =
                (b_drag.upgrade(), g_drag.upgrade())
            else {
                return false;
            };
            let expand = payload.is_some_and(|p| {
                dnd::can_accept_drop(p, &Zone::Query, dnd::is_focus_active())
            });
            for h in brackets.borrow().iter() {
                h.set_expanded(expand);
            }
            for g in gaps.borrow().iter() {
                g.set_visible(expand);
            }
            true
        });
        let blocks_page = scrolled(&row, true);
        let hadj = blocks_page.hadjustment();
        for_resize(
            &hadj,
            &blocks_page,
            &adder_ref,
            &block_views,
            &last_blocks_budget,
        );
        frame.append(&blocks_page);

        let syncing = Rc::new(Cell::new(false));
        let pending_drafts = Rc::new(RefCell::new(VecDeque::new()));
        let raw = raw_entry(tx, &syncing, &pending_drafts);
        frame.append(&raw);

        let wrap = button("( )", tx, Msg::WrapBlocks);
        wrap.add_css_class("paren-chip");
        wrap.set_tooltip_text(Some("選択した連続ブロックを括弧で囲む"));
        frame.append(&wrap);

        let error = gtk::Button::from_icon_name("dialog-warning-symbolic");
        let panel = shell.panel.clone();
        error.connect_clicked(move |error| {
            let text = error.tooltip_text().unwrap_or_default();
            panel.toggle(error, &gtk::Label::new(Some(&text)));
        });
        frame.append(&error);

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        actions.set_valign(gtk::Align::Center);
        actions.append(&settings_button(shell));

        let title = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        title.set_hexpand(true);
        title.append(&mode);
        title.append(&frame);
        title.append(&actions);
        header.set_title_widget(Some(&title));

        Self {
            header,
            controls: title,
            shell: shell.clone(),
            completer,
            frame,
            blocks,
            blank,
            blocks_page,
            raw,
            mode,
            wrap,
            error,
            tokens: RefCell::default(),
            block_views,
            bracket_handles,
            gap_widgets,
            last_blocks_budget,
            syncing,
            pending_drafts,
            shown_draft: RefCell::default(),
        }
    }

    fn show_blocks(&self, query: &QueryBar) {
        let blank = query.is_blank();
        self.blank.blank.set(blank);
        self.blank.sync();
        self.blocks.set_visible(!blank);
        let tokens = query.blocks();
        let rebuilt = *self.tokens.borrow() != tokens;
        if rebuilt {
            self.shell.panel.close_inside(&self.frame);
            clear(&self.blocks);
            let built = build_query_tree(
                &self.blocks,
                &self.shell,
                &self.completer,
                &tokens,
            );
            let drag_expand = dnd::active_drag().is_some_and(|p| {
                dnd::can_accept_drop(&p, &Zone::Query, dnd::is_focus_active())
            });
            for h in &built.brackets {
                h.set_expanded(drag_expand);
            }
            for g in &built.gap_widgets {
                g.set_visible(drag_expand);
            }
            self.block_views.replace(built.views);
            self.bracket_handles.replace(built.brackets);
            self.gap_widgets.replace(built.gap_widgets);
        }
        let invalid = match query.error {
            Some(_) => invalid_blocks(&tokens),
            None => Vec::new(),
        };
        let selected = query.selected_blocks();
        for view in self.block_views.borrow().iter() {
            let is_selected = selected.is_some_and(|(start, end)| {
                view.token_indices()
                    .iter()
                    .any(|idx| (start..=end).contains(idx))
            });
            let is_invalid =
                view.token_indices().iter().any(|idx| invalid.contains(idx));
            set_class(&view.root, "block-selected", is_selected);
            set_class(&view.root, "tag-chip-error", is_invalid);
            view.set_selected(is_selected);
            view.set_error(is_invalid);
        }
        self.tokens.replace(tokens);
        if rebuilt {
            let views = self.block_views.borrow();
            sync_block_compaction(
                &self.blocks_page,
                &self.blank.adder.root,
                &views,
                &self.last_blocks_budget,
                true,
            );
            let (page, adder, views_ref, budget_ref) = (
                self.blocks_page.clone(),
                self.blank.adder.root.clone(),
                self.block_views.clone(),
                self.last_blocks_budget.clone(),
            );
            glib::idle_add_local_once(move || {
                sync_block_compaction(
                    &page,
                    &adder,
                    &views_ref.borrow(),
                    &budget_ref,
                    true,
                );
            });
        }
    }

    pub fn drop_join_operator(&self) -> &'static str {
        if !self.blocks_page.is_visible() || self.blank.blank.get() {
            return "&";
        }
        self.blank.adder.selected_join()
    }

    pub fn reset_join_operator(&self) {
        self.blank.adder.reset_join();
    }

    pub fn set_locked(&self, locked: bool) {
        if locked {
            if focused_within(&self.frame) {
                if let Some(window) =
                    self.frame.root().and_downcast::<gtk::Window>()
                {
                    GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
                }
            }
            self.shell.panel.close_inside(&self.frame);
        }
        self.frame.set_sensitive(!locked);
        self.mode.set_sensitive(!locked);
    }

    pub fn show(&self, query: &QueryBar) {
        self.show_blocks(query);
        let focused = focused_within(&self.raw);
        let raw = query.shows_raw() || focused;
        self.blocks_page.set_visible(!raw);
        self.raw.set_visible(raw);
        self.wrap.set_visible(!raw);
        self.wrap.set_sensitive(query.wrapped().is_some());
        self.mode.set_icon_name(mode_icon(raw));
        let draft = match query.draft.trim() {
            STAR_QUERY => "",
            text => text,
        };
        let external = external_draft_change(
            &self.shown_draft,
            &self.pending_drafts,
            &query.draft,
        );
        self.syncing.set(true);
        if (!focused || external) && self.raw.text() != draft {
            self.raw.set_text(draft);
        }
        self.syncing.set(false);
        self.error.set_visible(query.error.is_some());
        self.error.set_tooltip_text(query.error.as_deref());
        set_class(&self.frame, "ttql-bar-error", query.error.is_some());
    }
}

#[cfg(test)]
mod tests;
