mod chips;
mod tokens;

use super::history::HistoryStore;

pub use self::chips::{
    analyze_query_chips, remove_and_tag, remove_and_type, remove_diff_tag,
    remove_diff_type, remove_func_tag, remove_func_type, remove_nest_type,
    remove_or_tag, remove_or_type, ChipQueryRole, QueryChipStates,
};
pub use self::tokens::{
    apply_func_to_block, block_has_parts, blocks, delete_block, invalid_blocks,
    is_blockable, is_func_open, is_operator, is_paren, join_all_and,
    join_all_diff, join_all_nest, join_all_or, join_blocks, join_chain_with,
    join_operands_with, join_with, normalize_blocks, normalize_pasted_query,
    normalized, operators, part_candidate_query, part_text, partial_type,
    replace_block_part, validate, wrap_blocks, BlockPart, QueryFunc,
};
#[cfg(test)]
#[allow(unused_imports)]
pub use self::tokens::{
    is_open_paren, is_projection_or_nest_expr, join_and, join_diff, join_nest,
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
