use ttfm::autocomplete::{
    fetch_operator_candidates, parse_ttql_context, tokenize_query, TtqlRole,
};
use ttfm::query::{
    parse_nowarn, BasicOp, ComparisonNode, ComparisonOp, Operand,
};
use ttfm::{QueryNode, TagType, TypedTag};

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

    pub fn appended(&self, operands: &[String]) -> String {
        join_and(self.base(), operands)
    }

    pub fn appended_all(&self, operands: &[String]) -> String {
        join_all_and(self.base(), operands)
    }

    pub fn appended_or(&self, operands: &[String]) -> String {
        join_all_or(self.base(), operands)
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
    if chain.len() > 1 || has_top_level_or_difference(&right) {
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

pub fn join_all_and(query: &str, operands: &[String]) -> String {
    let trimmed = normalized(query);
    operands.iter().fold(trimmed.to_string(), |acc, operand| {
        join_and(&acc, std::slice::from_ref(operand))
    })
}

pub fn join_all_or(query: &str, operands: &[String]) -> String {
    let base = normalized(query);
    if operands.is_empty() {
        return base.to_string();
    }
    let right = operands.join(" | ");
    if base.is_empty() || base == STAR_QUERY {
        return right;
    }
    format!("{base} | {right}")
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipQueryRole {
    Or,
    And,
    Not,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QueryChipStates {
    pub active: bool,
    pub or_tags: Vec<TypedTag>,
    pub and_tags: Vec<TypedTag>,
    pub not_tags: Vec<TypedTag>,
    pub or_types: Vec<TagType>,
    pub and_types: Vec<TagType>,
    pub not_types: Vec<TagType>,
}

impl QueryChipStates {
    pub fn has_non_or(&self) -> bool {
        !self.and_tags.is_empty()
            || !self.not_tags.is_empty()
            || !self.and_types.is_empty()
            || !self.not_types.is_empty()
    }
    pub fn tag_role(&self, tag: &TypedTag) -> Option<ChipQueryRole> {
        if self.or_tags.contains(tag) {
            Some(ChipQueryRole::Or)
        } else if self.and_tags.contains(tag) {
            Some(ChipQueryRole::And)
        } else if self.not_tags.contains(tag) {
            Some(ChipQueryRole::Not)
        } else {
            None
        }
    }

    pub fn type_role(&self, tag_type: &TagType) -> Option<ChipQueryRole> {
        if self.or_types.contains(tag_type) {
            Some(ChipQueryRole::Or)
        } else if self.and_types.contains(tag_type) {
            Some(ChipQueryRole::And)
        } else if self.not_types.contains(tag_type) {
            Some(ChipQueryRole::Not)
        } else {
            None
        }
    }

    fn push_tag(&mut self, tag: TypedTag, role: ChipQueryRole) {
        let target = match role {
            ChipQueryRole::Or => &mut self.or_tags,
            ChipQueryRole::And => &mut self.and_tags,
            ChipQueryRole::Not => &mut self.not_tags,
        };
        push_unique(target, tag);
    }

    fn push_type(&mut self, tag_type: TagType, role: ChipQueryRole) {
        let target = match role {
            ChipQueryRole::Or => &mut self.or_types,
            ChipQueryRole::And => &mut self.and_types,
            ChipQueryRole::Not => &mut self.not_types,
        };
        push_unique(target, tag_type);
    }
}

fn push_unique<T: PartialEq>(list: &mut Vec<T>, item: T) {
    if !list.contains(&item) {
        list.push(item);
    }
}

pub fn analyze_query_chips(text: &str) -> QueryChipStates {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == STAR_QUERY {
        return QueryChipStates::default();
    }
    let Ok(node) = parse_nowarn(trimmed) else {
        return QueryChipStates::default();
    };
    let mut states = QueryChipStates {
        active: true,
        ..Default::default()
    };
    collect_query_chips(&node, ChipQueryRole::Or, &mut states);
    states
}

enum ParsedChip {
    Tag(TypedTag),
    Type(TagType),
}

fn parsed_chip_from_node(node: &QueryNode) -> Option<ParsedChip> {
    match node {
        QueryNode::TypedTag(tag) => {
            if tag.tag_type().as_str() == "*" {
                return None;
            }
            if tag.label.as_str() == "*" {
                Some(ParsedChip::Type(tag.tag_type()))
            } else {
                Some(ParsedChip::Tag(tag.clone()))
            }
        }
        QueryNode::ColumnMatch { tag, label } => {
            if label.as_str() == "*" {
                Some(ParsedChip::Type(TagType::from(*tag)))
            } else {
                Some(ParsedChip::Tag(TypedTag::retag(*tag, label)))
            }
        }
        QueryNode::Nest(nest) if nest.left.is_none() => {
            let Operand::TypeRef(tag_type) = &nest.right else {
                return None;
            };
            (tag_type.as_str() != "*")
                .then(|| ParsedChip::Type(tag_type.clone()))
        }
        _ => None,
    }
}

fn collect_or_token_indices(
    tokens: &[String],
    mut start: usize,
    mut end: usize,
    out: &mut Vec<usize>,
) {
    while start + 1 < end && tokens[start] == "(" {
        if partner_of(tokens, start) != Some(end - 1) {
            break;
        }
        start += 1;
        end -= 1;
    }
    if start >= end {
        return;
    }
    let mut depth = 0i32;
    let mut seps = Vec::new();
    let mut has_and = false;
    for (idx, token) in tokens.iter().enumerate().take(end).skip(start) {
        depth += paren_delta(token);
        if depth != 0 {
            continue;
        }
        match token.as_str() {
            "|" | "-" | "-:" => seps.push((idx, token.as_str())),
            "&" | "&:" => has_and = true,
            _ => {}
        }
    }
    if !seps.is_empty() {
        collect_or_token_indices(tokens, start, seps[0].0, out);
        for pair_idx in 0..seps.len() {
            let (op_idx, op) = seps[pair_idx];
            let seg_end = seps.get(pair_idx + 1).map_or(end, |(next, _)| *next);
            if op == "|" {
                collect_or_token_indices(tokens, op_idx + 1, seg_end, out);
            }
        }
        return;
    }
    if has_and {
        return;
    }
    if start + 1 == end {
        out.push(start);
    }
}

fn remove_or_matching(query: &str, matches: impl Fn(&str) -> bool) -> String {
    let mut tokens = blocks(query);
    loop {
        let mut indices = Vec::new();
        collect_or_token_indices(&tokens, 0, tokens.len(), &mut indices);
        let Some(hit) =
            indices.into_iter().rev().find(|&idx| matches(&tokens[idx]))
        else {
            break;
        };
        let before = tokens.clone();
        delete_block(&mut tokens, hit);
        if tokens == before {
            break;
        }
    }
    join_blocks(&tokens)
}

pub fn remove_or_tag(query: &str, target: &TypedTag) -> String {
    remove_or_matching(query, |token| {
        let Ok(node) = parse_nowarn(token) else {
            return false;
        };
        matches!(parsed_chip_from_node(&node), Some(ParsedChip::Tag(tag)) if &tag == target)
    })
}

pub fn remove_or_type(query: &str, target: &TagType) -> String {
    remove_or_matching(query, |token| {
        let Ok(node) = parse_nowarn(token) else {
            return false;
        };
        matches!(parsed_chip_from_node(&node), Some(ParsedChip::Type(ty)) if &ty == target)
    })
}

fn collect_query_chips(
    node: &QueryNode,
    role: ChipQueryRole,
    out: &mut QueryChipStates,
) {
    match node {
        QueryNode::Or(children) => {
            for child in children {
                collect_query_chips(child, role, out);
            }
        }
        QueryNode::And(children) => {
            let child_role = match role {
                ChipQueryRole::Not => ChipQueryRole::Not,
                ChipQueryRole::Or | ChipQueryRole::And => ChipQueryRole::And,
            };
            for child in children {
                collect_query_chips(child, child_role, out);
            }
        }
        QueryNode::Difference(left, right) => {
            collect_query_chips(left, role, out);
            collect_query_chips(right, ChipQueryRole::Not, out);
        }
        QueryNode::Comparison(comparison) => {
            collect_ne_comparison(comparison, out);
        }
        other => match parsed_chip_from_node(other) {
            Some(ParsedChip::Tag(tag)) => out.push_tag(tag, role),
            Some(ParsedChip::Type(ty)) => out.push_type(ty, role),
            None => {}
        },
    }
}

fn collect_ne_comparison(
    comparison: &ComparisonNode,
    out: &mut QueryChipStates,
) {
    let Operand::TypeRef(tag_type) = &comparison.first else {
        return;
    };
    if tag_type.as_str() == "*" {
        return;
    }
    let [(op, Operand::Literal(label))] = comparison.rest.as_slice() else {
        return;
    };
    let (ComparisonOp::Scalar(basic) | ComparisonOp::Label(basic)) = op;
    if *basic != BasicOp::Ne {
        return;
    }
    if label.as_str() == "*" {
        out.push_type(tag_type.clone(), ChipQueryRole::Not);
    } else {
        let tag = TypedTag::new(tag_type.clone(), label.as_str().as_str());
        out.push_tag(tag, ChipQueryRole::Not);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        analyze_query_chips, join_all_or, remove_or_tag, remove_or_type,
        ChipQueryRole, STAR_QUERY,
    };
    use crate::model::tags::parse_tag;
    use ttfm::TagType;

    #[test]
    fn analyze_query_chips_classifies_or_and_not_tags_and_types() {
        let a = parse_tag("project:selector").unwrap();
        let b = parse_tag("status:todo").unwrap();
        let c = parse_tag("status:done").unwrap();
        let t_proj = TagType::from("project");
        let t_status = TagType::from("status");

        assert_eq!(analyze_query_chips(STAR_QUERY), Default::default());
        assert_eq!(analyze_query_chips(""), Default::default());
        assert_eq!(analyze_query_chips("project: |"), Default::default());

        let single = analyze_query_chips("project:selector");
        assert_eq!(single.or_tags, vec![a.clone()]);
        assert_eq!(single.tag_role(&a), Some(ChipQueryRole::Or));
        assert_eq!(single.tag_role(&b), None);

        let or_q = analyze_query_chips("project:selector | status:todo");
        assert_eq!(or_q.or_tags, vec![a.clone(), b.clone()]);
        assert!(or_q.and_tags.is_empty());

        let and_q = analyze_query_chips("project:selector & status:todo");
        assert!(and_q.or_tags.is_empty());
        assert_eq!(and_q.and_tags, vec![a.clone(), b.clone()]);

        let diff_q = analyze_query_chips(
            "(project:selector | status:todo) - status:done",
        );
        assert_eq!(diff_q.or_tags, vec![a.clone(), b.clone()]);
        assert_eq!(diff_q.not_tags, vec![c.clone()]);

        let ne_q = analyze_query_chips("status: :^= todo");
        assert_eq!(ne_q.not_tags, vec![b.clone()]);
        assert_eq!(ne_q.tag_role(&b), Some(ChipQueryRole::Not));

        let proj_colon = analyze_query_chips("project:");
        assert_eq!(proj_colon.or_types, vec![t_proj.clone()]);
        let proj_star = analyze_query_chips("project:*");
        assert_eq!(proj_star.or_types, vec![t_proj.clone()]);

        let type_or = analyze_query_chips("project: | status:");
        assert_eq!(type_or.or_types, vec![t_proj.clone(), t_status.clone()]);

        let mixed = analyze_query_chips("project: & status:todo");
        assert_eq!(mixed.and_types, vec![t_proj.clone()]);
        assert_eq!(mixed.and_tags, vec![b.clone()]);

        let type_diff = analyze_query_chips("project:* - status:*");
        assert_eq!(type_diff.or_types, vec![t_proj.clone()]);
        assert_eq!(type_diff.not_types, vec![t_status]);

        let and_diff = analyze_query_chips(
            "(project:selector & status:todo) - status:done",
        );
        assert!(and_diff.or_tags.is_empty());
        assert_eq!(and_diff.and_tags, vec![a.clone(), b]);
        assert_eq!(and_diff.not_tags, vec![c]);

        let priority = analyze_query_chips(
            "(project:selector | status:todo) - project:selector",
        );
        assert_eq!(priority.tag_role(&a), Some(ChipQueryRole::Or));
    }

    #[test]
    fn query_chip_states_tracks_active_and_non_or() {
        assert!(!analyze_query_chips(STAR_QUERY).active);
        assert!(!analyze_query_chips("").active);
        assert!(!analyze_query_chips("project: |").active);

        let only_or = analyze_query_chips("project:selector | status:todo");
        assert!(only_or.active);
        assert!(!only_or.has_non_or());

        let with_and = analyze_query_chips("project:selector & status:todo");
        assert!(with_and.active);
        assert!(with_and.has_non_or());

        let with_not = analyze_query_chips("project:selector - status:todo");
        assert!(with_not.active);
        assert!(with_not.has_non_or());
    }

    #[test]
    fn join_all_or_appends_pipe_branches() {
        let one = vec!["a:1".to_string()];
        let two = vec!["b:2".to_string(), "c:3".to_string()];
        assert_eq!(join_all_or(STAR_QUERY, &one), "a:1");
        assert_eq!(join_all_or("", &one), "a:1");
        assert_eq!(join_all_or("a:1", &[]), "a:1");
        assert_eq!(join_all_or("a:1", &two), "a:1 | b:2 | c:3");
        assert_eq!(
            join_all_or("a:1 & b:2", &[String::from("c:3")]),
            "a:1 & b:2 | c:3"
        );
    }

    #[test]
    fn remove_or_tag_removes_only_top_level_or_branches() {
        let a = parse_tag("a:1").unwrap();
        let c = parse_tag("c:3").unwrap();

        assert_eq!(remove_or_tag("a:1", &a), STAR_QUERY);
        assert_eq!(remove_or_tag("a:1 | b:2", &a), "b:2");
        assert_eq!(remove_or_tag("a:1 & b:2 | c:3", &c), "a:1 & b:2");
        assert_eq!(
            remove_or_tag("a:1 & b:2 | c:3 | d:4", &c),
            "a:1 & b:2 | d:4"
        );
        assert_eq!(remove_or_tag("a:1 & b:2", &a), "a:1 & b:2");
        assert_eq!(remove_or_tag("(a:1 | b:2) & c:3", &a), "(a:1 | b:2) & c:3");
        assert_eq!(remove_or_tag("(a:1 | b:2) - c:3", &a), "b:2 - c:3");
        assert_eq!(remove_or_tag("a:1 - b:2", &a), "*:* - b:2");
        assert_eq!(remove_or_tag("(a:1 | b:2) - a:1", &a), "b:2 - a:1");
        assert_eq!(remove_or_tag("a:1 - b:2 | c:3", &c), "a:1 - b:2");
        assert_eq!(remove_or_tag("a:1 | b:2 | a:1", &a), "b:2");
    }

    #[test]
    fn remove_or_type_removes_only_top_level_or_types() {
        let proj = TagType::from("project");
        let prio = TagType::from("priority");

        assert_eq!(remove_or_type("project:", &proj), STAR_QUERY);
        assert_eq!(remove_or_type("project: | status:", &proj), "status:");
        assert_eq!(
            remove_or_type("project: & status:todo | priority:", &prio),
            "project: & status:todo"
        );
        assert_eq!(
            remove_or_type("project:* - status:*", &proj),
            "*:* - status:*"
        );
    }
}
