use ttfm::query::parse_nowarn;
use ttfm::QueryNode;

use super::super::STAR_QUERY;
use super::{
    blocks, is_func_open, is_open_paren, is_operand, is_operator, is_paren,
    join_blocks, normalized, validate, QueryFunc,
};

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

pub(in crate::model::query) fn partner_of(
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

pub(in crate::model::query) fn paren_delta(token: &str) -> i32 {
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

pub(in crate::model::query) fn delete_operand(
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
    use super::super::blocks;
    use super::{
        join_and, join_chain_with, join_operands_with, normalize_pasted_query,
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
