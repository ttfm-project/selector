use ttfm::autocomplete::{
    fetch_operator_candidates, parse_ttql_context, tokenize_query, TtqlRole,
};
use ttfm::query::{parse_nowarn, AggregationNode, Operand};
use ttfm::types::{SType, TagType};
use ttfm::QueryNode;

use super::STAR_QUERY;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueryFunc {
    #[default]
    Id,
    Count,
    Sum,
    Avg,
    Max,
    Min,
    Eval,
    Paren,
}

impl QueryFunc {
    pub const ALL: [Self; 8] = [
        Self::Id,
        Self::Count,
        Self::Sum,
        Self::Avg,
        Self::Max,
        Self::Min,
        Self::Eval,
        Self::Paren,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn requires_type(self) -> bool {
        matches!(self, Self::Sum | Self::Avg | Self::Max | Self::Min)
    }

    pub fn button_label(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Count => "n",
            Self::Sum => "Σ",
            Self::Avg => "μ",
            Self::Max => "⤒",
            Self::Min => "⤓",
            Self::Eval => "q",
            Self::Paren => "()",
        }
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            Self::Id => "id (無し)",
            Self::Count => "n (count)",
            Self::Sum => "Σ (sum)",
            Self::Avg => "μ (avg)",
            Self::Max => "⤒ (max)",
            Self::Min => "⤓ (min)",
            Self::Eval => "q (Eval)",
            Self::Paren => "() (括弧)",
        }
    }

    pub fn open_token(self) -> Option<&'static str> {
        match self {
            Self::Id => None,
            Self::Count => Some("count("),
            Self::Sum => Some("sum("),
            Self::Avg => Some("avg("),
            Self::Max => Some("max("),
            Self::Min => Some("min("),
            Self::Eval => Some("q("),
            Self::Paren => Some("("),
        }
    }

    pub fn from_open_token(token: &str) -> Option<Self> {
        match token {
            "count(" => Some(Self::Count),
            "sum(" => Some(Self::Sum),
            "avg(" => Some(Self::Avg),
            "max(" => Some(Self::Max),
            "min(" => Some(Self::Min),
            "q(" => Some(Self::Eval),
            "(" => Some(Self::Paren),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn block_open_display(self) -> &'static str {
        match self {
            Self::Id => "",
            Self::Count => "n(",
            Self::Sum => "Σ(",
            Self::Avg => "μ(",
            Self::Max => "⤒(",
            Self::Min => "⤓(",
            Self::Eval => "q(",
            Self::Paren => "(",
        }
    }

    pub fn apply(self, expr: &str) -> String {
        match self.open_token() {
            Some(open) => format!("{open}{expr})"),
            None => expr.to_string(),
        }
    }

    pub fn display_chip(self, base: &str) -> String {
        match self {
            Self::Id => base.to_string(),
            Self::Count => format!("n({base})"),
            Self::Sum => format!("Σ({base})"),
            Self::Avg => format!("μ({base})"),
            Self::Max => format!("⤒({base})"),
            Self::Min => format!("⤓({base})"),
            Self::Eval => format!("q({base})"),
            Self::Paren => format!("({base})"),
        }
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

fn validate_path_value(tag_type: &TagType, raw: &str) -> Result<(), String> {
    if !matches!(tag_type, TagType::Base(SType::Path | SType::Parentdir)) {
        return Ok(());
    }
    if raw.is_empty()
        || std::path::Path::new(raw).is_absolute()
        || raw.starts_with(['*', '?', '['])
    {
        return Ok(());
    }
    Err(
        "path / parentdir は / またはワイルドカード（* 等）で始めてください"
            .to_string(),
    )
}

fn validate_path_operand(operand: &Operand) -> Result<(), String> {
    match operand {
        Operand::Calculation(calc) => {
            validate_path_operand(&calc.left)?;
            validate_path_operand(&calc.right)
        }
        Operand::Aggregation(agg) => validate_path_agg(agg),
        Operand::Query(node) => validate_path_query_nodes(node),
        Operand::Literal(_)
        | Operand::TypeRef(_)
        | Operand::LabelGrouping { .. } => Ok(()),
    }
}

fn validate_path_agg(agg: &AggregationNode) -> Result<(), String> {
    match agg {
        AggregationNode::Count(node) => validate_path_query_nodes(node),
        AggregationNode::Arithmetic { inner, .. } => {
            validate_path_query_nodes(inner)
        }
    }
}

fn validate_path_query_nodes(node: &QueryNode) -> Result<(), String> {
    match node {
        QueryNode::TypedTag(tag) => {
            validate_path_value(&tag.tag_type(), &tag.label.as_str())
        }
        QueryNode::ColumnMatch { tag, label } => {
            validate_path_value(&TagType::Base(*tag), &label.as_str())
        }
        QueryNode::And(items)
        | QueryNode::Or(items)
        | QueryNode::ChainedComparison(items) => {
            for item in items {
                validate_path_query_nodes(item)?;
            }
            Ok(())
        }
        QueryNode::Difference(left, right) => {
            validate_path_query_nodes(left)?;
            validate_path_query_nodes(right)
        }
        QueryNode::Comparison(cmp) => {
            validate_path_operand(&cmp.first)?;
            for (_, op) in &cmp.rest {
                validate_path_operand(op)?;
            }
            Ok(())
        }
        QueryNode::Aggregation(agg) => validate_path_agg(agg),
        QueryNode::Nest(nest) => {
            if let Some(left) = &nest.left {
                validate_path_query_nodes(left)?;
            }
            validate_path_operand(&nest.right)
        }
        QueryNode::DateTimeRange { first, .. } => validate_path_operand(first),
        QueryNode::Eval(inner) => validate_path_query_nodes(inner),
        QueryNode::OriginRef(_) => Ok(()),
    }
}

pub fn validate(text: &str) -> Result<QueryNode, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("空クエリは使用できません (*:* を使用)".to_string());
    }
    let node = parse_nowarn(trimmed).map_err(|error| error.to_string())?;
    validate_path_query_nodes(&node)?;
    Ok(node)
}

pub fn partial_type(text: &str) -> Option<&str> {
    let text = text.trim();
    match text.split_once(':') {
        Some((_, label)) if !label.is_empty() => None,
        Some((name, _)) => Some(name),
        None => Some(text),
    }
}

const FUNC_OPENS: [&str; 6] = ["count(", "sum(", "avg(", "max(", "min(", "q("];

pub fn is_operator(token: &str) -> bool {
    matches!(token, "&" | "|" | "-" | "-:" | "&:")
}

pub fn is_func_open(token: &str) -> bool {
    FUNC_OPENS.contains(&token)
}

pub fn is_open_paren(token: &str) -> bool {
    token == "(" || is_func_open(token)
}

pub fn is_paren(token: &str) -> bool {
    is_open_paren(token) || token == ")"
}

fn is_operand(token: &str) -> bool {
    !is_operator(token) && !is_paren(token)
}

fn strip_open_prefix(rest: &str) -> Option<(&'static str, &str)> {
    if let Some(tail) = rest.strip_prefix('(') {
        return Some(("(", tail));
    }
    FUNC_OPENS
        .into_iter()
        .find_map(|open| rest.strip_prefix(open).map(|tail| (open, tail)))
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
    while let Some((open, tail)) = strip_open_prefix(rest) {
        output.push(open.to_string());
        rest = tail;
    }
    let trailing = rest
        .bytes()
        .rev()
        .take_while(|&b| b == b')')
        .count()
        .min(surplus_closing_parens(rest));
    let body_len = rest.len() - trailing;
    if body_len > 0 {
        output.push(rest[..body_len].to_string());
    }
    for _ in 0..trailing {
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
            let label = label
                .strip_prefix("!=")
                .map(|rest| format!("^{rest}"))
                .unwrap_or_else(|| label.to_string());
            format!("{prefix}{label}")
        }
        _ => value.to_string(),
    }
}

/// Split a raw TTQL label starting with a comparison operator into
/// `(display_op, value)`. Both `^` and `^=` display as `!=`.
pub fn split_comparison_label(raw_label: &str) -> Option<(&'static str, &str)> {
    const OPS: [(&str, &str); 6] = [
        (">=", ">="),
        ("<=", "<="),
        ("^=", "!="),
        (">", ">"),
        ("<", "<"),
        ("^", "!="),
    ];
    for (prefix, display) in OPS {
        if let Some(rest) = raw_label.strip_prefix(prefix) {
            return Some((display, rest));
        }
    }
    None
}

/// Convert a display comparison operator back to its TTQL token form.
#[allow(dead_code)]
pub fn ttql_op_from_display(display_op: &str) -> &'static str {
    match display_op {
        "!=" => "^",
        ">=" => ">=",
        "<=" => "<=",
        ">" => ">",
        "<" => "<",
        _ => "",
    }
}

/// Insert `operands` (joined by `op`) at `index` inside `tokens`.
pub fn insert_operands_at(
    tokens: &[String],
    index: usize,
    op: &str,
    operands: &[String],
) -> String {
    if operands.is_empty() {
        return join_blocks(tokens);
    }
    let eff_op = match op {
        "|" | "-" | "-:" | "&" => op,
        _ => "&",
    };
    let pos = index.min(tokens.len());
    let mut out = Vec::with_capacity(tokens.len() + operands.len() * 2 + 2);
    out.extend(tokens[..pos].iter().cloned());
    let need_before = out
        .last()
        .is_some_and(|prev| is_operand(prev) || prev == ")");
    if need_before {
        out.push(eff_op.to_string());
    }
    for (i, operand) in operands.iter().enumerate() {
        if i > 0 {
            out.push(eff_op.to_string());
        }
        out.push(operand.clone());
    }
    let need_after = tokens
        .get(pos)
        .is_some_and(|next| is_operand(next) || is_open_paren(next));
    if need_after {
        out.push(eff_op.to_string());
    }
    out.extend(tokens[pos..].iter().cloned());
    normalize_blocks(&mut out);
    join_blocks(&out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryElem {
    Group {
        open_idx: usize,
        close_idx: usize,
        func: QueryFunc,
        children: Vec<QueryElem>,
    },
    Chain {
        token_indices: Vec<usize>,
        ends_with_tag: bool,
    },
    Token {
        index: usize,
    },
    Operator {
        index: usize,
    },
}

fn is_plain_type_token(token: &str) -> bool {
    let Some(name) = token.strip_suffix(':') else {
        return false;
    };
    !name.is_empty() && !name.contains(['(', ')', '"', ' ', ':'])
}

fn parse_query_slice(
    tokens: &[String],
    start: usize,
    end: usize,
) -> Vec<QueryElem> {
    let mut out = Vec::new();
    let mut idx = start;
    while idx < end {
        let tok = tokens[idx].as_str();
        if is_open_paren(tok) {
            if let Some(close_idx) =
                partner_of(tokens, idx).filter(|&c| c < end && c > idx)
            {
                let func =
                    QueryFunc::from_open_token(tok).unwrap_or(QueryFunc::Paren);
                let children = parse_query_slice(tokens, idx + 1, close_idx);
                out.push(QueryElem::Group {
                    open_idx: idx,
                    close_idx,
                    func,
                    children,
                });
                idx = close_idx + 1;
                continue;
            }
        }
        if is_operator(tok) {
            out.push(QueryElem::Operator { index: idx });
            idx += 1;
            continue;
        }
        if is_plain_type_token(tok)
            && idx + 2 < end
            && tokens[idx + 1] == "&:"
            && is_operand(&tokens[idx + 2])
        {
            let mut chain_indices = vec![idx];
            let mut cursor = idx;
            while cursor + 2 < end
                && is_plain_type_token(&tokens[cursor])
                && tokens[cursor + 1] == "&:"
                && is_operand(&tokens[cursor + 2])
            {
                chain_indices.push(cursor + 2);
                cursor += 2;
            }
            let last_tok = tokens[cursor].as_str();
            let ends_with_tag = block_has_parts(last_tok)
                && !part_text(last_tok, BlockPart::Label).is_empty();
            out.push(QueryElem::Chain {
                token_indices: chain_indices,
                ends_with_tag,
            });
            idx = cursor + 1;
            continue;
        }
        out.push(QueryElem::Token { index: idx });
        idx += 1;
    }
    out
}

/// Parse query tokens into a tree of bracket groups, unified `&:` chains,
/// plain tokens, and operators. Unbalanced parens fall back to flat tokens.
pub fn parse_query_tree(tokens: &[String]) -> Vec<QueryElem> {
    parse_query_slice(tokens, 0, tokens.len())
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
        let prev_open = index > 0 && is_open_paren(&tokens[index - 1]);
        let tight = index == 0 || prev_open || token == ")";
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

// --- format ---

fn has_top_level_or_difference(query: &str) -> bool {
    let mut depth = 0i32;
    for token in blocks(query) {
        if is_open_paren(&token) {
            depth += 1;
        } else if token == ")" {
            depth -= 1;
        } else if depth == 0 && matches!(token.as_str(), "|" | "-" | "-:") {
            return true;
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

pub fn join_operands_with(
    query: &str,
    operator: &str,
    operands: &[String],
) -> String {
    let base = normalized(query);
    if operands.is_empty() {
        return base.to_string();
    }
    match operator {
        "|" => join_all_or(base, operands),
        "-" if base != STAR_QUERY => join_all_diff(base, operands),
        _ => join_all_and(base, operands),
    }
}

pub fn join_chain_with(
    query: &str,
    operator: &str,
    operands: &[String],
) -> String {
    let base = normalized(query);
    if operands.is_empty() {
        return base.to_string();
    }
    match operator {
        "|" => join_all_or(base, operands),
        "-" if base != STAR_QUERY => join_all_diff(base, operands),
        _ => join_and(base, operands),
    }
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

fn is_projection_or_nest_node(node: &QueryNode) -> bool {
    match node {
        QueryNode::Nest(_) => true,
        QueryNode::And(children) => {
            children.iter().any(is_projection_or_nest_node)
        }
        QueryNode::Or(children) => {
            !children.is_empty()
                && children.iter().all(is_projection_or_nest_node)
        }
        QueryNode::Difference(left, _) => is_projection_or_nest_node(left),
        _ => false,
    }
}

pub fn is_projection_or_nest_expr(expr: &str) -> bool {
    let trimmed = expr.trim();
    if trimmed.is_empty() || trimmed == STAR_QUERY {
        return false;
    }
    let Ok(node) = parse_nowarn(trimmed) else {
        return false;
    };
    is_projection_or_nest_node(&node)
}

pub fn join_diff(query: &str, operand: &str) -> String {
    let left = normalized(query);
    let right = operand.trim();
    let op = if is_projection_or_nest_expr(left)
        && is_projection_or_nest_expr(right)
    {
        "-:"
    } else {
        "-"
    };
    format!("{left} {op} {right}")
}

pub fn join_all_diff(query: &str, operands: &[String]) -> String {
    let base = normalized(query);
    if operands.is_empty() {
        return base.to_string();
    }
    operands
        .iter()
        .fold(base.to_string(), |acc, operand| join_diff(&acc, operand))
}

pub fn join_nest(query: &str, left_proj: &str) -> String {
    let right = query.trim();
    let left = left_proj.trim();
    if right.is_empty() || right == STAR_QUERY {
        return left.to_string();
    }
    let mut tokens = blocks(right);
    let mut depth = 0i32;
    let mut has_top_set_op = false;
    let mut last_nest = None;
    for (idx, token) in tokens.iter().enumerate() {
        depth += paren_delta(token);
        if depth != 0 {
            continue;
        }
        match token.as_str() {
            "&:" => last_nest = Some(idx),
            "&" | "|" | "-" | "-:" => has_top_set_op = true,
            _ => {}
        }
    }
    if has_top_set_op {
        return format!("{left} &: ({right})");
    }
    if let Some(idx) = last_nest {
        tokens.insert(idx + 1, left.to_string());
        tokens.insert(idx + 2, "&:".to_string());
        return join_blocks(&tokens);
    }
    format!("{left} &: {right}")
}

pub fn join_all_nest(query: &str, operands: &[String]) -> String {
    let base = normalized(query);
    operands
        .iter()
        .fold(base.to_string(), |acc, operand| join_nest(&acc, operand))
}

pub fn apply_func_to_block(
    tokens: &[String],
    index: usize,
    func: QueryFunc,
) -> Option<String> {
    let open_tok = func.open_token()?;
    let token = tokens.get(index)?.as_str();
    if is_operator(token) {
        return None;
    }
    let mut next = tokens.to_vec();
    if is_paren(token) {
        let partner = partner_of(tokens, index)?;
        let (open_idx, close_idx) = (index.min(partner), index.max(partner));
        if tokens[open_idx] == "(" && func != QueryFunc::Paren {
            next[open_idx] = open_tok.to_string();
        } else {
            next.insert(close_idx + 1, ")".to_string());
            next.insert(open_idx, open_tok.to_string());
        }
        return Some(join_blocks(&next));
    }
    next[index] = func.apply(token);
    Some(join_blocks(&next))
}

pub(in crate::query_bar) fn partner_of(
    tokens: &[String],
    index: usize,
) -> Option<usize> {
    let mut depth = 0i32;
    if is_open_paren(&tokens[index]) {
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

pub(in crate::query_bar) fn paren_delta(token: &str) -> i32 {
    if is_open_paren(token) {
        1
    } else if token == ")" {
        -1
    } else {
        0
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
        let prev_is_open = previous.is_some_and(is_open_paren);
        let dangling_operator = is_operator(token)
            && (previous.is_none()
                || prev_is_open
                || matches!(next, None | Some(")"))
                || next.is_some_and(is_operator));
        if dangling_operator {
            tokens.remove(index);
            return true;
        }
        let empty_non_count = (token == "("
            || (is_func_open(token) && token != "count("))
            && next == Some(")");
        if empty_non_count {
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
        let opens =
            is_operand(&tokens[index + 1]) || is_open_paren(&tokens[index + 1]);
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

pub(in crate::query_bar) fn delete_operand(
    tokens: &mut Vec<String>,
    index: usize,
) {
    let previous = index.checked_sub(1).map(|i| tokens[i].clone());
    let next = tokens.get(index + 1).cloned();
    let previous = previous.as_deref();
    let next = next.as_deref();
    let starts_group =
        previous.is_none() || previous.is_some_and(is_open_paren);
    if starts_group && matches!(next, Some("-" | "-:")) {
        tokens[index] = STAR_QUERY.to_string();
        return;
    }
    if (starts_group || previous == Some("|"))
        && matches!(next, Some("&" | "&:"))
    {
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

/// Join valid newline-separated TTQL expressions with ` | ` when pasted.
pub fn normalize_pasted_query(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() >= 2 && lines.iter().all(|line| validate(line).is_ok()) {
        return lines.join(" | ");
    }
    if lines.len() == 1
        && raw.contains(['\n', '\r'])
        && validate(lines[0]).is_ok()
    {
        return lines[0].to_string();
    }
    raw.to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        blocks, join_and, join_chain_with, join_operands_with,
        normalize_pasted_query,
    };

    #[test]
    fn join_and_respects_or_inside_func_parens() {
        assert_eq!(
            join_and("count(a:1 | b:2)", &[String::from("c:3")]),
            "count(a:1 | b:2) & c:3"
        );
    }

    #[test]
    fn join_operands_and_chain_respect_operator() {
        let s = |v: &str| v.to_string();
        let one = vec![s("b:2")];
        let two = vec![s("b:2"), s("c:3")];
        let empty: Vec<String> = Vec::new();

        assert_eq!(join_operands_with("a:1", "&", &empty), "a:1");
        assert_eq!(join_operands_with("a:1", "&", &one), "a:1 & b:2");
        assert_eq!(join_operands_with("a:1", "&", &two), "a:1 & b:2 & c:3");
        assert_eq!(join_operands_with("a:1", "|", &two), "a:1 | b:2 | c:3");
        assert_eq!(join_operands_with("a:1", "-", &two), "a:1 - b:2 - c:3");
        assert_eq!(join_operands_with("*:*", "-", &two), "b:2 & c:3");
        assert_eq!(
            join_operands_with("project:", "-", &[s("status:")]),
            "project: -: status:"
        );
        assert_eq!(join_operands_with("a:1", "?", &one), "a:1 & b:2");
        assert_eq!(
            join_operands_with("a:1 | d:4", "&", &one),
            "(a:1 | d:4) & b:2"
        );

        assert_eq!(join_chain_with("a:1", "&", &empty), "a:1");
        assert_eq!(join_chain_with("a:1", "&", &one), "a:1 & b:2");
        assert_eq!(join_chain_with("a:1", "&", &two), "a:1 & (b:2 | c:3)");
        assert_eq!(join_chain_with("a:1", "|", &two), "a:1 | b:2 | c:3");
        assert_eq!(join_chain_with("a:1", "-", &two), "a:1 - b:2 - c:3");
        assert_eq!(join_chain_with("*:*", "-", &two), "b:2 | c:3");
        assert_eq!(
            join_chain_with("a:1 | d:4", "&", &two),
            "(a:1 | d:4) & (b:2 | c:3)"
        );
        assert_eq!(join_chain_with("a:1", "?", &two), "a:1 & (b:2 | c:3)");
    }

    #[test]
    fn normalize_pasted_query_joins_valid_multiline_tags_with_pipe() {
        assert_eq!(normalize_pasted_query("status:todo"), "status:todo");
        assert_eq!(
            normalize_pasted_query("item_id:File(0)\n"),
            "item_id:File(0)"
        );
        assert_eq!(
            normalize_pasted_query("item_id:File(0)\nitem_id:File(1)"),
            "item_id:File(0) | item_id:File(1)"
        );
        assert_eq!(
            normalize_pasted_query(
                "  status:todo \r\n\r\n project:selector  \r\n"
            ),
            "status:todo | project:selector"
        );
        let invalid = "status:todo\n((broken";
        assert_eq!(normalize_pasted_query(invalid), invalid);
    }

    #[test]
    fn blocks_handles_mid_token_closing_paren_before_utf8() {
        assert_eq!(blocks("name:1)はじめに"), vec!["name:1)はじめに"]);
        assert_eq!(blocks("foo)bar"), vec!["foo)bar"]);
        assert_eq!(blocks("(a:1))"), vec!["(", "a:1", ")", ")"]);
        assert_eq!(blocks("a:\"x)y\")"), vec!["a:\"x)y\"", ")"]);
        assert_eq!(blocks("a:1)はじめに)"), vec!["a:1)はじめに", ")"]);
    }
}
