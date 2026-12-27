use ttfm::query::parse_nowarn;
use ttfm::{TagType, TypedTag};

use super::super::tokens::{
    blocks, delete_operand, is_open_paren, join_blocks, normalize_blocks,
    paren_delta, partner_of,
};
use super::super::QueryFunc;
use super::{parsed_chip_from_node, ChipQueryRole, ParsedChip};

struct TopOps<'a> {
    seps: Vec<(usize, &'a str)>,
    ands: Vec<usize>,
    nests: Vec<usize>,
}

fn strip_outer_parens(
    tokens: &[String],
    mut start: usize,
    mut end: usize,
) -> (usize, usize) {
    while start + 1 < end && tokens[start] == "(" {
        if partner_of(tokens, start) != Some(end - 1) {
            break;
        }
        start += 1;
        end -= 1;
    }
    (start, end)
}

fn scan_top_ops(tokens: &[String], start: usize, end: usize) -> TopOps<'_> {
    let mut depth = 0i32;
    let mut ops = TopOps {
        seps: Vec::new(),
        ands: Vec::new(),
        nests: Vec::new(),
    };
    for (idx, token) in tokens.iter().enumerate().take(end).skip(start) {
        depth += paren_delta(token);
        if depth != 0 {
            continue;
        }
        match token.as_str() {
            "|" | "-" | "-:" => ops.seps.push((idx, token.as_str())),
            "&" => ops.ands.push(idx),
            "&:" => ops.nests.push(idx),
            _ => {}
        }
    }
    ops
}

fn visit_and_segments(
    start: usize,
    end: usize,
    op_indices: &[usize],
    mut visit: impl FnMut(usize, usize),
) {
    let mut seg_start = start;
    for &idx in op_indices {
        visit(seg_start, idx);
        seg_start = idx + 1;
    }
    visit(seg_start, end);
}

#[derive(Clone, Copy)]
enum SpanKind {
    Bare,
    Func,
}

fn push_leaf_span(
    kind: SpanKind,
    tokens: &[String],
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    match kind {
        SpanKind::Bare => {
            if start + 1 == end {
                out.push((start, start));
            }
        }
        SpanKind::Func => {
            if start + 2 < end
                && is_open_paren(&tokens[start])
                && partner_of(tokens, start) == Some(end - 1)
            {
                out.push((start, end - 1));
            }
        }
    }
}

fn collect_or_spans(
    kind: SpanKind,
    tokens: &[String],
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let (start, end) = strip_outer_parens(tokens, start, end);
    if start >= end {
        return;
    }
    let ops = scan_top_ops(tokens, start, end);
    if !ops.seps.is_empty() {
        collect_or_spans(kind, tokens, start, ops.seps[0].0, out);
        for (pair_idx, &(op_idx, op)) in ops.seps.iter().enumerate() {
            let seg_end =
                ops.seps.get(pair_idx + 1).map_or(end, |(next, _)| *next);
            if op == "|" {
                collect_or_spans(kind, tokens, op_idx + 1, seg_end, out);
            }
        }
        return;
    }
    if !ops.ands.is_empty() {
        return;
    }
    if let Some(&last) = ops.nests.last() {
        collect_or_spans(kind, tokens, last + 1, end, out);
        return;
    }
    push_leaf_span(kind, tokens, start, end, out);
}

fn collect_and_spans(
    kind: SpanKind,
    tokens: &[String],
    start: usize,
    end: usize,
    in_and: bool,
    out: &mut Vec<(usize, usize)>,
) {
    let (start, end) = strip_outer_parens(tokens, start, end);
    if start >= end {
        return;
    }
    let ops = scan_top_ops(tokens, start, end);
    if !ops.seps.is_empty() {
        collect_and_spans(kind, tokens, start, ops.seps[0].0, in_and, out);
        for (pair_idx, &(op_idx, op)) in ops.seps.iter().enumerate() {
            let seg_end =
                ops.seps.get(pair_idx + 1).map_or(end, |(next, _)| *next);
            if op == "|" {
                collect_and_spans(
                    kind,
                    tokens,
                    op_idx + 1,
                    seg_end,
                    in_and,
                    out,
                );
            }
        }
        return;
    }
    if !ops.ands.is_empty() {
        visit_and_segments(start, end, &ops.ands, |s, e| {
            collect_and_spans(kind, tokens, s, e, true, out);
        });
        return;
    }
    if let Some(&last) = ops.nests.last() {
        collect_and_spans(kind, tokens, last + 1, end, in_and, out);
        return;
    }
    if in_and {
        push_leaf_span(kind, tokens, start, end, out);
    }
}

fn collect_diff_rhs_spans(
    kind: SpanKind,
    tokens: &[String],
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let (start, end) = strip_outer_parens(tokens, start, end);
    if start >= end {
        return;
    }
    let ops = scan_top_ops(tokens, start, end);
    if !ops.seps.is_empty() {
        collect_diff_rhs_spans(kind, tokens, start, ops.seps[0].0, out);
        for (pair_idx, &(op_idx, _)) in ops.seps.iter().enumerate() {
            let seg_end =
                ops.seps.get(pair_idx + 1).map_or(end, |(next, _)| *next);
            collect_diff_rhs_spans(kind, tokens, op_idx + 1, seg_end, out);
        }
        return;
    }
    if !ops.ands.is_empty() {
        visit_and_segments(start, end, &ops.ands, |s, e| {
            collect_diff_rhs_spans(kind, tokens, s, e, out);
        });
        return;
    }
    if let Some(&last) = ops.nests.last() {
        collect_diff_rhs_spans(kind, tokens, last + 1, end, out);
        return;
    }
    push_leaf_span(kind, tokens, start, end, out);
}

fn collect_diff_spans(
    kind: SpanKind,
    tokens: &[String],
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let (start, end) = strip_outer_parens(tokens, start, end);
    if start >= end {
        return;
    }
    let ops = scan_top_ops(tokens, start, end);
    if !ops.seps.is_empty() {
        collect_diff_spans(kind, tokens, start, ops.seps[0].0, out);
        for (pair_idx, &(op_idx, op)) in ops.seps.iter().enumerate() {
            let seg_end =
                ops.seps.get(pair_idx + 1).map_or(end, |(next, _)| *next);
            if op == "|" {
                collect_diff_spans(kind, tokens, op_idx + 1, seg_end, out);
            } else {
                collect_diff_rhs_spans(kind, tokens, op_idx + 1, seg_end, out);
            }
        }
        return;
    }
    if !ops.ands.is_empty() {
        visit_and_segments(start, end, &ops.ands, |s, e| {
            collect_diff_spans(kind, tokens, s, e, out);
        });
        return;
    }
    if let Some(&last) = ops.nests.last() {
        collect_diff_spans(kind, tokens, last + 1, end, out);
    }
}

fn collect_nest_spans(
    kind: SpanKind,
    tokens: &[String],
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize)>,
) {
    let (start, end) = strip_outer_parens(tokens, start, end);
    if start >= end {
        return;
    }
    let ops = scan_top_ops(tokens, start, end);
    if !ops.seps.is_empty() {
        collect_nest_spans(kind, tokens, start, ops.seps[0].0, out);
        for (pair_idx, &(op_idx, op)) in ops.seps.iter().enumerate() {
            let seg_end =
                ops.seps.get(pair_idx + 1).map_or(end, |(next, _)| *next);
            if op == "|" {
                collect_nest_spans(kind, tokens, op_idx + 1, seg_end, out);
            }
        }
        return;
    }
    if !ops.ands.is_empty() {
        visit_and_segments(start, end, &ops.ands, |s, e| {
            collect_nest_spans(kind, tokens, s, e, out);
        });
        return;
    }
    if ops.nests.is_empty() {
        return;
    }
    let mut seg_start = start;
    for &nest_idx in &ops.nests {
        let (s, e) = strip_outer_parens(tokens, seg_start, nest_idx);
        push_leaf_span(kind, tokens, s, e, out);
        seg_start = nest_idx + 1;
    }
}

fn collect_role_spans(
    kind: SpanKind,
    tokens: &[String],
    role: ChipQueryRole,
    out: &mut Vec<(usize, usize)>,
) {
    match role {
        ChipQueryRole::Or => {
            collect_or_spans(kind, tokens, 0, tokens.len(), out)
        }
        ChipQueryRole::And => {
            collect_and_spans(kind, tokens, 0, tokens.len(), false, out);
        }
        ChipQueryRole::Not => {
            collect_diff_spans(kind, tokens, 0, tokens.len(), out);
        }
        ChipQueryRole::Nest => {
            collect_nest_spans(kind, tokens, 0, tokens.len(), out);
        }
    }
}

fn delete_span(tokens: &mut Vec<String>, start: usize, end: usize) {
    if start >= tokens.len() || end >= tokens.len() || end < start {
        return;
    }
    if end > start {
        tokens.drain(start + 1..=end);
    }
    delete_operand(tokens, start);
    normalize_blocks(tokens);
}

fn token_matches_tag(token: &str, target: &TypedTag) -> bool {
    let Ok(node) = parse_nowarn(token) else {
        return false;
    };
    matches!(
        parsed_chip_from_node(&node),
        Some(ParsedChip::Tag(tag)) if &tag == target
    )
}

fn token_matches_type(token: &str, target: &TagType) -> bool {
    let Ok(node) = parse_nowarn(token) else {
        return false;
    };
    matches!(
        parsed_chip_from_node(&node),
        Some(ParsedChip::Type(ty)) if &ty == target
    )
}

fn span_matches(
    tokens: &[String],
    start: usize,
    end: usize,
    func: QueryFunc,
    matches_inner: impl Fn(&str) -> bool,
) -> bool {
    match func.open_token() {
        None => start == end && matches_inner(&tokens[start]),
        Some(open) => {
            start + 2 == end
                && tokens[start] == open
                && tokens[end] == ")"
                && matches_inner(&tokens[start + 1])
        }
    }
}

fn remove_role_matching(
    query: &str,
    role: ChipQueryRole,
    func: QueryFunc,
    matches_inner: impl Fn(&str) -> bool,
) -> String {
    let kind = if func == QueryFunc::Id {
        SpanKind::Bare
    } else {
        SpanKind::Func
    };
    let mut tokens = blocks(query);
    loop {
        let mut spans = Vec::new();
        collect_role_spans(kind, &tokens, role, &mut spans);
        let hit = spans
            .into_iter()
            .rev()
            .find(|&(s, e)| span_matches(&tokens, s, e, func, &matches_inner));
        let Some((s, e)) = hit else {
            break;
        };
        let before = tokens.clone();
        delete_span(&mut tokens, s, e);
        if tokens == before {
            break;
        }
    }
    join_blocks(&tokens)
}

pub fn remove_or_tag(query: &str, target: &TypedTag) -> String {
    remove_role_matching(query, ChipQueryRole::Or, QueryFunc::Id, |token| {
        token_matches_tag(token, target)
    })
}

pub fn remove_or_type(query: &str, target: &TagType) -> String {
    remove_role_matching(query, ChipQueryRole::Or, QueryFunc::Id, |token| {
        token_matches_type(token, target)
    })
}

pub fn remove_and_tag(query: &str, target: &TypedTag) -> String {
    remove_role_matching(query, ChipQueryRole::And, QueryFunc::Id, |token| {
        token_matches_tag(token, target)
    })
}

pub fn remove_and_type(query: &str, target: &TagType) -> String {
    remove_role_matching(query, ChipQueryRole::And, QueryFunc::Id, |token| {
        token_matches_type(token, target)
    })
}

pub fn remove_diff_tag(query: &str, target: &TypedTag) -> String {
    remove_role_matching(query, ChipQueryRole::Not, QueryFunc::Id, |token| {
        token_matches_tag(token, target)
    })
}

pub fn remove_diff_type(query: &str, target: &TagType) -> String {
    remove_role_matching(query, ChipQueryRole::Not, QueryFunc::Id, |token| {
        token_matches_type(token, target)
    })
}

pub fn remove_nest_type(query: &str, target: &TagType) -> String {
    remove_role_matching(query, ChipQueryRole::Nest, QueryFunc::Id, |token| {
        token_matches_type(token, target)
    })
}

pub fn remove_func_tag(
    query: &str,
    role: ChipQueryRole,
    func: QueryFunc,
    target: &TypedTag,
) -> String {
    if func == QueryFunc::Id {
        return query.to_string();
    }
    remove_role_matching(query, role, func, |tok| {
        token_matches_tag(tok, target)
    })
}

pub fn remove_func_type(
    query: &str,
    role: ChipQueryRole,
    func: QueryFunc,
    target: &TagType,
) -> String {
    if func == QueryFunc::Id {
        return query.to_string();
    }
    remove_role_matching(query, role, func, |tok| {
        token_matches_type(tok, target)
    })
}
