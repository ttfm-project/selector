mod format;

use ttfm::autocomplete::{
    fetch_operator_candidates, parse_ttql_context, tokenize_query, TtqlRole,
};
use ttfm::query::parse_nowarn;
use ttfm::QueryNode;

pub use self::format::{
    apply_func_to_block, delete_block, join_all_and, join_all_diff,
    join_all_nest, join_all_or, join_chain_with, join_operands_with, join_with,
    normalize_blocks, normalize_pasted_query, wrap_blocks,
};
pub(super) use self::format::{delete_operand, paren_delta, partner_of};
#[cfg(test)]
pub use self::format::{
    is_projection_or_nest_expr, join_and, join_diff, join_nest,
};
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
