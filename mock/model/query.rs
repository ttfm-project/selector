use ttfm::autocomplete::{
    fetch_operator_candidates, parse_ttql_context, tokenize_query, TtqlRole,
};
use ttfm::query::parse_nowarn;
use ttfm::QueryNode;

use super::history::HistoryStore;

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
        bar.record(home)?;
        Ok(bar)
    }

    fn record(&mut self, text: &str) -> Result<(), String> {
        self.history.append(text)?;
        self.history.ensure_loaded(HISTORY_MAX_ROWS)?;
        self.selected_age = 0;
        self.scroll_age = 0;
        Ok(())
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
        self.record(text)?;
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

    pub fn appended(&self, operands: &[String]) -> String {
        join_and(self.base(), operands)
    }

    pub fn is_blank(&self) -> bool {
        self.base().trim() == STAR_QUERY
    }

    pub fn joined(&self, operator: &str, operand: &str) -> String {
        join_with(self.base(), operator, operand)
    }
}

pub fn normalized(text: &str) -> &str {
    match text.trim() {
        "" => STAR_QUERY,
        trimmed => trimmed,
    }
}

pub fn operators() -> Vec<String> {
    fetch_operator_candidates(&parse_ttql_context("a:1 ", TtqlRole::Search))
}

pub fn validate(text: &str) -> Result<QueryNode, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("空クエリは使用できません (*:* を使用)".to_string());
    }
    parse_nowarn(trimmed).map_err(|error| error.to_string())
}

pub fn partial_type(text: &str) -> Option<&str> {
    let text = text.trim();
    match text.split_once(':') {
        Some((_, label)) if !label.is_empty() => None,
        Some((name, _)) => Some(name),
        None => Some(text),
    }
}

pub fn is_operator(token: &str) -> bool {
    matches!(token, "&" | "|" | "-" | "-:" | "&:")
}

pub fn is_paren(token: &str) -> bool {
    matches!(token, "(" | ")")
}

fn is_operand(token: &str) -> bool {
    !is_operator(token) && !is_paren(token)
}

fn surplus_closing_parens(token: &str) -> usize {
    let mut depth = 0usize;
    let mut surplus = 0usize;
    let mut quote = None;
    let mut escaped = false;
    for c in token.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, c) {
            (_, '\\') => escaped = true,
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') if depth > 0 => depth -= 1,
            (None, ')') => surplus += 1,
            (None, _) => {}
        }
    }
    surplus
}

fn split_parens(token: &str, output: &mut Vec<String>) {
    let mut rest = token;
    while let Some(tail) = rest.strip_prefix('(') {
        output.push("(".to_string());
        rest = tail;
    }
    let closing = surplus_closing_parens(rest);
    let body_len = rest.len() - closing;
    if body_len > 0 {
        output.push(rest[..body_len].to_string());
    }
    for _ in 0..closing {
        output.push(")".to_string());
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockPart {
    Type,
    Label,
    Whole,
}

fn split_block(token: &str) -> Option<(&str, &str)> {
    let (type_part, label) = token.split_once(':')?;
    let is_plain_type =
        !type_part.is_empty() && !type_part.contains(['(', ')', '"', ' ']);
    is_plain_type.then_some((type_part, label))
}

pub fn block_has_parts(token: &str) -> bool {
    split_block(token).is_some()
}

pub fn part_text(token: &str, part: BlockPart) -> &str {
    match (part, split_block(token)) {
        (BlockPart::Type, Some((type_part, _))) => type_part,
        (BlockPart::Label, Some((_, label))) => label,
        _ => token,
    }
}

pub fn part_candidate_query(
    token: &str,
    part: BlockPart,
    typed: &str,
) -> String {
    match (part, split_block(token)) {
        (BlockPart::Label, Some((type_part, _))) => {
            format!("{type_part}:{typed}")
        }
        _ => typed.to_string(),
    }
}

pub fn replace_block_part(token: &str, part: BlockPart, value: &str) -> String {
    match (part, split_block(token)) {
        (BlockPart::Type, Some((_, label))) => {
            format!("{}:{label}", value.trim_end_matches(':'))
        }
        (BlockPart::Label, Some((type_part, _))) => {
            let prefix = format!("{type_part}:");
            let label = value.strip_prefix(&prefix).unwrap_or(value);
            format!("{prefix}{label}")
        }
        _ => value.to_string(),
    }
}

pub fn blocks(text: &str) -> Vec<String> {
    let mut output = Vec::new();
    for token in tokenize_query(text) {
        split_parens(token, &mut output);
    }
    output
}

pub fn join_blocks(tokens: &[String]) -> String {
    if tokens.is_empty() {
        return STAR_QUERY.to_string();
    }
    let mut text = String::new();
    for (index, token) in tokens.iter().enumerate() {
        let tight = index == 0 || tokens[index - 1] == "(" || token == ")";
        if !tight {
            text.push(' ');
        }
        text.push_str(token);
    }
    text
}

pub fn is_blockable(text: &str) -> bool {
    validate(text).is_ok()
        && blocks(text).iter().all(|token| {
            is_operator(token) || is_paren(token) || validate(token).is_ok()
        })
}

pub fn invalid_blocks(tokens: &[String]) -> Vec<usize> {
    tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| is_operand(token) && validate(token).is_err())
        .map(|(index, _)| index)
        .collect()
}

fn has_top_level_or_difference(query: &str) -> bool {
    let mut depth = 0i32;
    for token in blocks(query) {
        match token.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            "|" | "-" | "-:" if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

pub fn join_and(query: &str, chain: &[String]) -> String {
    let right = chain.join(" | ");
    let trimmed = query.trim();
    if trimmed.is_empty() || trimmed == STAR_QUERY {
        return right;
    }
    let left = if has_top_level_or_difference(trimmed) {
        format!("({trimmed})")
    } else {
        trimmed.to_string()
    };
    if chain.len() > 1 {
        return format!("{left} & ({right})");
    }
    format!("{left} & {right}")
}

pub fn join_with(query: &str, operator: &str, operand: &str) -> String {
    let left = query.trim();
    if operator == "&" || left.is_empty() || left == STAR_QUERY {
        return join_and(query, &[operand.to_string()]);
    }
    format!("{left} {operator} {operand}")
}

fn partner_of(tokens: &[String], index: usize) -> Option<usize> {
    let mut depth = 0i32;
    if tokens[index] == "(" {
        for (i, token) in tokens.iter().enumerate().skip(index) {
            depth += paren_delta(token);
            if depth == 0 {
                return Some(i);
            }
        }
        return None;
    }
    for i in (0..=index).rev() {
        depth += paren_delta(&tokens[i]);
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

fn paren_delta(token: &str) -> i32 {
    match token {
        "(" => 1,
        ")" => -1,
        _ => 0,
    }
}

pub fn wrap_blocks(
    tokens: &[String],
    start: usize,
    end: usize,
) -> Option<Vec<String>> {
    if start >= end || end >= tokens.len() {
        return None;
    }
    let first = tokens[start].as_str();
    let last = tokens[end].as_str();
    if is_operator(first) || first == ")" || is_operator(last) || last == "(" {
        return None;
    }
    if first == "(" && partner_of(tokens, start) == Some(end) {
        return None;
    }
    let mut depth = 0i32;
    for token in &tokens[start..=end] {
        depth += paren_delta(token);
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 {
        return None;
    }
    let mut wrapped = tokens.to_vec();
    wrapped.insert(end + 1, ")".to_string());
    wrapped.insert(start, "(".to_string());
    Some(wrapped)
}

fn normalize_once(tokens: &mut Vec<String>) -> bool {
    for index in 0..tokens.len() {
        let token = tokens[index].as_str();
        let previous = index.checked_sub(1).map(|i| tokens[i].as_str());
        let next = tokens.get(index + 1).map(String::as_str);
        let dangling_operator = is_operator(token)
            && (matches!(previous, None | Some("("))
                || matches!(next, None | Some(")"))
                || next.is_some_and(is_operator));
        if dangling_operator {
            tokens.remove(index);
            return true;
        }
        if token == "(" && next == Some(")") {
            tokens.drain(index..=index + 1);
            return true;
        }
        let single_operand = token == "("
            && next.is_some_and(is_operand)
            && tokens.get(index + 2).map(String::as_str) == Some(")");
        if single_operand {
            tokens.remove(index + 2);
            tokens.remove(index);
            return true;
        }
    }
    false
}

fn insert_implicit_and(tokens: &mut Vec<String>) {
    let mut index = 0;
    while index + 1 < tokens.len() {
        let closes = is_operand(&tokens[index]) || tokens[index] == ")";
        let opens = is_operand(&tokens[index + 1]) || tokens[index + 1] == "(";
        if closes && opens {
            tokens.insert(index + 1, "&".to_string());
            index += 1;
        }
        index += 1;
    }
}

pub fn normalize_blocks(tokens: &mut Vec<String>) {
    while normalize_once(tokens) {}
    insert_implicit_and(tokens);
    if tokens.is_empty() {
        tokens.push(STAR_QUERY.to_string());
    }
}

fn delete_operand(tokens: &mut Vec<String>, index: usize) {
    let previous = index.checked_sub(1).map(|i| tokens[i].clone());
    let next = tokens.get(index + 1).cloned();
    let previous = previous.as_deref();
    let next = next.as_deref();
    let starts_group = matches!(previous, None | Some("("));
    if starts_group && matches!(next, Some("-" | "-:")) {
        tokens[index] = STAR_QUERY.to_string();
        return;
    }
    if (starts_group || previous == Some("|")) && next == Some("&") {
        tokens.drain(index..=index + 1);
        return;
    }
    if previous.is_some_and(is_operator) {
        tokens.drain(index - 1..=index);
        return;
    }
    tokens.remove(index);
    if tokens.get(index).is_some_and(|t| is_operator(t)) {
        tokens.remove(index);
    }
}

pub fn delete_block(tokens: &mut Vec<String>, index: usize) {
    if index >= tokens.len() {
        return;
    }
    if is_paren(&tokens[index]) {
        let partner = partner_of(tokens, index);
        tokens.remove(index);
        if let Some(other) = partner {
            tokens.remove(if other > index { other - 1 } else { other });
        }
    } else if is_operator(&tokens[index]) {
        tokens.remove(index);
    } else {
        delete_operand(tokens, index);
    }
    normalize_blocks(tokens);
}
