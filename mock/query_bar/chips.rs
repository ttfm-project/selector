use ttfm::query::{
    parse_nowarn, AggregationNode, ArithmeticAggOp, BasicOp, ComparisonNode,
    ComparisonOp, Operand,
};
use ttfm::{QueryNode, TagType, TypedTag};

use super::tokens::{
    blocks, delete_operand, is_open_paren, join_blocks, normalize_blocks,
    paren_delta, partner_of, QueryFunc,
};
use super::STAR_QUERY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipQueryRole {
    Or,
    And,
    Not,
    Nest,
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
    pub nest_types: Vec<TagType>,
    pub func_tags: Vec<(QueryFunc, TypedTag, ChipQueryRole)>,
    pub func_types: Vec<(QueryFunc, TagType, ChipQueryRole)>,
}

fn pick_role_priority<T: PartialEq>(
    entries: &[(QueryFunc, T, ChipQueryRole)],
    func: QueryFunc,
    key: &T,
) -> Option<ChipQueryRole> {
    let mut best: Option<ChipQueryRole> = None;
    for (entry_func, entry_key, role) in entries {
        if *entry_func != func || entry_key != key {
            continue;
        }
        best = match (best, role) {
            (Some(ChipQueryRole::Or), _) | (_, ChipQueryRole::Or) => {
                Some(ChipQueryRole::Or)
            }
            (Some(ChipQueryRole::And), _) | (_, ChipQueryRole::And) => {
                Some(ChipQueryRole::And)
            }
            (Some(ChipQueryRole::Not), _) | (_, ChipQueryRole::Not) => {
                Some(ChipQueryRole::Not)
            }
            (_, ChipQueryRole::Nest) => Some(ChipQueryRole::Nest),
        };
    }
    best
}

impl QueryChipStates {
    pub fn has_non_or(&self) -> bool {
        !self.and_tags.is_empty()
            || !self.not_tags.is_empty()
            || !self.and_types.is_empty()
            || !self.not_types.is_empty()
            || !self.nest_types.is_empty()
            || !self.func_tags.is_empty()
            || !self.func_types.is_empty()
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
        } else if self.nest_types.contains(tag_type) {
            Some(ChipQueryRole::Nest)
        } else {
            None
        }
    }

    pub fn tag_role_for(
        &self,
        func: QueryFunc,
        tag: &TypedTag,
    ) -> Option<ChipQueryRole> {
        if func == QueryFunc::Id {
            self.tag_role(tag)
        } else {
            pick_role_priority(&self.func_tags, func, tag)
        }
    }

    pub fn type_role_for(
        &self,
        func: QueryFunc,
        tag_type: &TagType,
    ) -> Option<ChipQueryRole> {
        if func == QueryFunc::Id {
            self.type_role(tag_type)
        } else {
            pick_role_priority(&self.func_types, func, tag_type)
        }
    }

    fn push_tag(&mut self, tag: TypedTag, role: ChipQueryRole) {
        let target = match role {
            ChipQueryRole::Or => &mut self.or_tags,
            ChipQueryRole::And => &mut self.and_tags,
            ChipQueryRole::Not => &mut self.not_tags,
            ChipQueryRole::Nest => return,
        };
        push_unique(target, tag);
    }

    fn push_type(&mut self, tag_type: TagType, role: ChipQueryRole) {
        let target = match role {
            ChipQueryRole::Or => &mut self.or_types,
            ChipQueryRole::And => &mut self.and_types,
            ChipQueryRole::Not => &mut self.not_types,
            ChipQueryRole::Nest => &mut self.nest_types,
        };
        push_unique(target, tag_type);
    }

    fn push_func_tag(
        &mut self,
        func: QueryFunc,
        tag: TypedTag,
        role: ChipQueryRole,
    ) {
        if role == ChipQueryRole::Nest {
            return;
        }
        push_unique(&mut self.func_tags, (func, tag, role));
    }

    fn push_func_type(
        &mut self,
        func: QueryFunc,
        tag_type: TagType,
        role: ChipQueryRole,
    ) {
        push_unique(&mut self.func_types, (func, tag_type, role));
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

fn agg_query_func(agg: &AggregationNode) -> (QueryFunc, &QueryNode) {
    match agg {
        AggregationNode::Count(inner) => (QueryFunc::Count, inner),
        AggregationNode::Arithmetic { op, inner } => {
            let func = match op {
                ArithmeticAggOp::Sum => QueryFunc::Sum,
                ArithmeticAggOp::Avg => QueryFunc::Avg,
                ArithmeticAggOp::Max => QueryFunc::Max,
                ArithmeticAggOp::Min => QueryFunc::Min,
            };
            (func, inner)
        }
    }
}

fn collect_wrapped_node(
    func: QueryFunc,
    inner: &QueryNode,
    role: ChipQueryRole,
    out: &mut QueryChipStates,
) {
    match parsed_chip_from_node(inner) {
        Some(ParsedChip::Tag(tag)) => out.push_func_tag(func, tag, role),
        Some(ParsedChip::Type(ty)) => out.push_func_type(func, ty, role),
        None => {}
    }
}

fn collect_nest_operand(
    operand: &Operand,
    role: ChipQueryRole,
    out: &mut QueryChipStates,
) {
    match operand {
        Operand::TypeRef(tag_type) if tag_type.as_str() != "*" => {
            out.push_type(tag_type.clone(), role);
        }
        Operand::Aggregation(agg) => {
            let (func, inner) = agg_query_func(agg);
            collect_wrapped_node(func, inner, role, out);
        }
        Operand::Query(inner) => {
            collect_query_chips(inner, role, out);
        }
        _ => {}
    }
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
                ChipQueryRole::Nest => ChipQueryRole::Nest,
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
        QueryNode::Nest(nest) if nest.left.is_some() => {
            if let Some(left) = nest.left.as_deref() {
                collect_query_chips(left, ChipQueryRole::Nest, out);
            }
            collect_nest_operand(&nest.right, role, out);
        }
        QueryNode::Aggregation(agg) => {
            let (func, inner) = agg_query_func(agg);
            collect_wrapped_node(func, inner, role, out);
        }
        QueryNode::Eval(inner) => {
            collect_wrapped_node(QueryFunc::Eval, inner, role, out);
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

// --- mutate ---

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
