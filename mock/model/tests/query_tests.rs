use crate::model::query::*;
use crate::model::tags;
use ttfm::types::TagType;
use ttfm::QueryNode;

#[test]
fn invalid_blocks_lists_only_broken_operands() {
    let tokens = strings(&["(", "a:x", "&", "b:\"y", ")"]);
    assert_eq!(invalid_blocks(&tokens), [3]);
}

#[test]
fn valid_query_has_no_invalid_blocks() {
    let tokens = strings(&["(", "a:x", "|", "b:y", ")"]);
    assert!(invalid_blocks(&tokens).is_empty());
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn block_parts_expose_type_and_label_text() {
    assert!(block_has_parts("status:todo"));
    assert!(block_has_parts("*:*"));
    assert!(!block_has_parts("plain"));
    assert!(!block_has_parts("func(a:b)"));
    assert_eq!(part_text("status:todo", BlockPart::Type), "status");
    assert_eq!(part_text("status:todo", BlockPart::Label), "todo");
    assert_eq!(part_text("plain", BlockPart::Whole), "plain");
}

#[test]
fn candidate_query_targets_the_clicked_part() {
    let token = "status:todo";
    assert_eq!(part_candidate_query(token, BlockPart::Type, ""), "");
    assert_eq!(part_candidate_query(token, BlockPart::Type, "pro"), "pro");
    assert_eq!(part_candidate_query(token, BlockPart::Label, ""), "status:");
    assert_eq!(
        part_candidate_query(token, BlockPart::Label, "re"),
        "status:re"
    );
    assert_eq!(part_candidate_query("x", BlockPart::Whole, "y"), "y");
}

#[test]
fn replacing_a_part_keeps_the_other_part() {
    let token = "status:todo";
    assert_eq!(
        replace_block_part(token, BlockPart::Type, "project"),
        "project:todo"
    );
    assert_eq!(
        replace_block_part(token, BlockPart::Label, "status:review"),
        "status:review"
    );
    assert_eq!(
        replace_block_part(token, BlockPart::Label, "done"),
        "status:done"
    );
    assert_eq!(replace_block_part("x", BlockPart::Whole, "y"), "y");
}

#[test]
fn query_without_spaces_stays_one_tag() {
    assert_eq!(blocks("extension:rs|txt"), strings(&["extension:rs|txt"]));
}

#[test]
fn parenthesized_query_keeps_paren_blocks() {
    let text = "(a:1 | b:2) & c:3";
    assert_eq!(
        blocks(text),
        strings(&["(", "a:1", "|", "b:2", ")", "&", "c:3"])
    );
    assert!(is_blockable(text));
    assert_eq!(join_blocks(&blocks(text)), text);
    assert!(!QueryBar::new(text).shows_raw());
}

#[test]
fn function_parens_stay_in_their_block() {
    assert_eq!(
        blocks("(count(size:))"),
        strings(&["(", "count(", "size:", ")", ")"])
    );
    assert_eq!(join_blocks(&blocks("(count(size:))")), "(count(size:))");
    assert_eq!(blocks("(foo(size:))"), strings(&["(", "foo(size:)", ")"]));
}

#[test]
fn multi_token_comparison_forces_text_mode() {
    assert!(!is_blockable("size: := 100"));
    assert!(QueryBar::new("size: := 100").shows_raw());
}

#[test]
fn invalid_query_stays_in_requested_mode() {
    assert!(!QueryBar::new("(a:1 | b:2").shows_raw());
}

#[test]
fn wrap_selected_consecutive_blocks_in_parens() {
    let tokens = blocks("a:1 & b:2 | c:3");
    let wrapped = wrap_blocks(&tokens, 2, 4).unwrap();
    assert_eq!(join_blocks(&wrapped), "a:1 & (b:2 | c:3)");
}

#[test]
fn wrap_refuses_unbalanced_or_operator_edge_ranges() {
    let tokens = blocks("(a:1 | b:2) & c:3");
    let refuse = |start, end| wrap_blocks(&tokens, start, end).is_none();
    assert!(refuse(1, 1));
    assert!(refuse(1, 6));
    assert!(refuse(2, 3));
    assert!(refuse(0, 4));
    assert!(!refuse(0, 6));
}

#[test]
fn shift_click_extends_block_range() {
    let mut bar = QueryBar::new("a:1 & b:2 & c:3");
    bar.select_block(4, true);
    assert_eq!(bar.selected_blocks(), Some((4, 4)));
    assert_eq!(bar.wrapped(), None);
    bar.select_block(2, true);
    assert_eq!(bar.selected_blocks(), Some((2, 4)));
    assert_eq!(bar.wrapped().as_deref(), Some("a:1 & (b:2 & c:3)"));
    bar.select_block(0, false);
    assert_eq!(bar.selected_blocks(), Some((0, 0)));
}

#[test]
fn delete_paren_removes_its_partner() {
    let mut tokens = blocks("(a:1 | b:2) & c:3");
    delete_block(&mut tokens, 4);
    assert_eq!(join_blocks(&tokens), "a:1 | b:2 & c:3");
}

#[test]
fn delete_operand_keeps_the_query_valid() {
    let mut first = blocks("a:1 - b:2");
    delete_block(&mut first, 0);
    assert_eq!(join_blocks(&first), "*:* - b:2");

    let mut middle = blocks("a:1 | b:2 & c:3");
    delete_block(&mut middle, 2);
    assert_eq!(join_blocks(&middle), "a:1 | c:3");

    let mut lone = blocks("(a:1 | b:2) & c:3");
    delete_block(&mut lone, 3);
    assert_eq!(join_blocks(&lone), "a:1 & c:3");

    let mut last = blocks("project:selector");
    delete_block(&mut last, 0);
    assert_eq!(join_blocks(&last), "*:*");
}

#[test]
fn flat_query_exposes_blocks() {
    assert_eq!(
        blocks("parentdir:\"/a b\" & status:in-progress - status:done"),
        strings(&[
            "parentdir:\"/a b\"",
            "&",
            "status:in-progress",
            "-",
            "status:done"
        ])
    );
}

#[test]
fn validate_uses_the_ttfm_grammar() {
    assert!(validate("project:selector").is_ok());
    assert!(validate("status:todo |").is_err());
    assert!(validate("| status:todo").is_err());
    assert!(validate("a:1 | | b:2").is_err());
    assert!(validate("project:\"unclosed").is_err());
    assert!(validate("   ").is_err());
}

#[test]
fn forbidden_type_is_rejected_by_standard_registry() {
    assert!(!tags::is_editable(&TagType::from("size")));
    assert!(!tags::is_editable(&TagType::from("hash")));
    assert!(tags::is_editable(&TagType::from("project")));
    assert!(tags::definable_tag("size:10").is_err());
    assert!(tags::definable_tag("project:*").is_err());
    assert!(tags::definable_tag("invalid").is_err());
    assert!(tags::definable_tag(":label").is_err());
    assert!(tags::definable_tag("project:foo bar").is_err());
    assert!(tags::definable_tag("project:\u{3000}x").is_err());
    assert_eq!(
        tags::definable_tag("Status:done").unwrap().to_string(),
        "status:done"
    );
}

#[test]
fn editability_and_untaggability_follow_edit_strategy() {
    for name in ["project", "name", "rank", "path", "itemdata", "filelink"] {
        let kind = TagType::from(name);
        assert!(tags::is_editable(&kind), "{name} must be editable");
        assert!(tags::can_untag(&kind), "{name} must be untaggable");
    }
    for name in [
        "parentdir",
        "filename",
        "stem",
        "extension",
        "mtime",
        "itemfile_type",
    ] {
        let kind = TagType::from(name);
        assert!(tags::is_editable(&kind), "{name} must be editable");
        assert!(!tags::can_untag(&kind), "{name} must not be untaggable");
    }
    for name in ["item_id", "itemfile"] {
        let kind = TagType::from(name);
        assert!(!tags::is_editable(&kind), "{name} must not be editable");
        assert!(tags::can_untag(&kind), "{name} must be untaggable");
    }
    for name in [
        "item_kind",
        "definition",
        "origin",
        "size",
        "hash",
        "file_id",
        "is_dir",
    ] {
        let kind = TagType::from(name);
        assert!(!tags::is_editable(&kind), "{name} must not be editable");
        assert!(!tags::can_untag(&kind), "{name} must not be untaggable");
    }
}

#[test]
fn library_deletability_allows_only_custom_concrete_tags_and_types() {
    for name in ["project", "status", "mood"] {
        let kind = TagType::from(name);
        assert!(tags::can_delete_library_type(&kind), "{name}");
    }
    for name in [
        "name", "rank", "path", "size", "item_id", "filename", "tag", "type",
    ] {
        let kind = TagType::from(name);
        assert!(!tags::can_delete_library_type(&kind), "{name}");
    }
    let concrete = tags::parse_tag("project:selector").unwrap();
    assert!(tags::can_delete_library_tag(&concrete));
    for raw in [
        "name:foo",
        "rank:0",
        "size:10",
        "item_id:1",
        "tag:*",
        "type:*",
        "project:*",
        "project:a?",
    ] {
        let tag = tags::parse_tag(raw).unwrap();
        assert!(!tags::can_delete_library_tag(&tag), "{raw}");
    }
}

#[test]
fn item_all_tags_includes_fixed_and_intrinsic_without_duplicates() {
    use ttfm::types::{FileSize, FileTimestamp, ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    let mut item = Item::new_empty(ItemId::Stored(42), ItemKind::File);
    item.rank = 3;
    item.intrinsic.size = Some(FileSize(256));
    item.intrinsic.mtime = Some(FileTimestamp(1_700_000_000));
    item.intrinsic.hash = Some("abc123".to_string());
    item.tags
        .push(tags::parse_tag("project:selector").unwrap(), Origin::User);
    item.tags
        .push(TypedTag::new(SType::ItemKind, "file"), Origin::Builtin);

    let all = tags::item_all_tags(&item);
    let texts: Vec<String> = all.iter().map(|t| t.to_string()).collect();
    for expected in [
        "project:selector",
        "item_id:User(42)",
        "item_kind:file",
        "origin:user",
        "rank:3",
        "size:256",
        "mtime:1700000000",
        "hash:abc123",
    ] {
        assert_eq!(
            texts.iter().filter(|s| s.as_str() == expected).count(),
            1,
            "expected exactly one {expected} in {texts:?}"
        );
    }
}

#[test]
fn operator_candidates_come_from_ttfm() {
    let candidates = operators();
    assert!(candidates.contains(&"|".to_string()));
    assert!(candidates.contains(&"&".to_string()));
}

#[test]
fn commit_on_star_query_joins_with_pipe() {
    assert_eq!(join_and("*:*", &strings(&["b:1", "c:2"])), "b:1 | c:2");
}

#[test]
fn commit_wraps_chain_in_parens() {
    assert_eq!(
        join_and("a:1", &strings(&["b:1", "c:2"])),
        "a:1 & (b:1 | c:2)"
    );
    assert_eq!(join_and("a:1", &strings(&["b:1"])), "a:1 & b:1");
}

#[test]
fn commit_wraps_query_with_top_level_or() {
    assert_eq!(
        join_and("x:1 | y:2", &strings(&["b:1", "c:2"])),
        "(x:1 | y:2) & (b:1 | c:2)"
    );
    assert_eq!(
        join_and("(x:1 | y:2) & z:3", &strings(&["b:1"])),
        "(x:1 | y:2) & z:3 & b:1"
    );
}

#[test]
fn commit_wraps_query_with_top_level_difference() {
    assert_eq!(
        join_and("a:1 - d:4", &strings(&["b:1"])),
        "(a:1 - d:4) & b:1"
    );
}

#[test]
fn join_with_and_matches_join_and() {
    assert_eq!(join_with("x:1 | y:2", "&", "b:1"), "(x:1 | y:2) & b:1");
    assert_eq!(join_with("*:*", "&", "b:1"), "b:1");
    assert_eq!(join_with("a:1", "&", "b:1 | c:2"), "a:1 & (b:1 | c:2)");
    assert_eq!(join_with("*:*", "&", "b:1 | c:2"), "b:1 | c:2");
}

#[test]
fn join_with_or_and_difference_extend_the_whole_query() {
    assert_eq!(join_with("a:1 & c:3", "|", "b:1"), "a:1 & c:3 | b:1");
    assert_eq!(join_with("a:1 | c:3", "-", "b:1"), "a:1 | c:3 - b:1");
    assert_eq!(join_with("a:1 - c:3", "|", "b:1"), "a:1 - c:3 | b:1");
}

#[test]
fn join_with_overwrites_the_star_query_whatever_the_operator() {
    assert_eq!(join_with("*:*", "-", "b:1"), "b:1");
    assert_eq!(join_with("*:*", "|", "b:1"), "b:1");
    assert_eq!(join_with("", "-", "b:1"), "b:1");
}

#[test]
fn submitting_nothing_returns_to_the_star_query() {
    let mut bar = QueryBar::new("a:1");
    assert!(bar.submit("  ").unwrap());
    assert_eq!(bar.committed, "*:*");
    assert!(bar.is_blank());
}

#[test]
fn only_the_star_query_is_blank() {
    assert!(QueryBar::new("*:*").is_blank());
    assert!(!QueryBar::new("a:1").is_blank());
    assert!(!QueryBar::new("*:* - a:1").is_blank());
    let mut bar = QueryBar::new("*:*");
    assert!(!bar.submit("a:1 |").unwrap());
    assert!(!bar.is_blank());
}

#[test]
fn joined_difference_applies_to_the_whole_left_side() {
    let text = join_with("a:1 | c:3", "-", "b:1");
    let node = validate(&text).unwrap();
    assert!(!matches!(node, QueryNode::Or(_)), "{node:?}");
    let text = join_with("a:1 - c:3", "|", "b:1");
    assert!(matches!(validate(&text).unwrap(), QueryNode::Or(_)));
}

#[test]
fn committed_query_parses_with_expected_precedence() {
    let text = join_and("x:1 | y:2", &strings(&["b:1", "c:2"]));
    let QueryNode::And(children) = validate(&text).unwrap() else {
        panic!("expected a top-level And");
    };
    assert!(children.iter().all(|c| matches!(c, QueryNode::Or(_))));
}

#[test]
fn history_skips_duplicates_and_appends_without_truncating() {
    let mut bar = QueryBar::new("*:*");
    assert!(bar.submit("a:1").unwrap());
    assert!(bar.submit(" a:1 ").unwrap());
    assert!(bar.select_history(1).unwrap());
    assert_eq!(bar.committed, "*:*");
    assert!(bar.select_history(0).unwrap());
    assert_eq!(bar.committed, "a:1");
    assert!(bar.select_history(1).unwrap());
    assert!(bar.submit("b:2").unwrap());
    assert!(bar.select_history(0).unwrap());
    assert_eq!(bar.committed, "b:2");
    assert!(bar.select_history(1).unwrap());
    assert_eq!(bar.committed, "a:1");
    assert!(bar.select_history(2).unwrap());
    assert_eq!(bar.committed, "*:*");
    assert!(!bar.select_history(3).unwrap());

    assert!(bar.submit("*:*").unwrap());
    assert!(bar.select_history(0).unwrap());
    assert_eq!(bar.committed, "*:*");
    assert!(bar.select_history(1).unwrap());
    assert_eq!(bar.committed, "b:2");
    assert!(bar.select_history(2).unwrap());
    assert_eq!(bar.committed, "a:1");
    assert!(!bar.select_history(3).unwrap());
}

#[test]
fn syntax_error_keeps_the_committed_query() {
    let mut bar = QueryBar::new("a:1");
    assert!(!bar.submit("a:1 |").unwrap());
    assert_eq!(
        (bar.committed.as_str(), bar.draft.as_str()),
        ("a:1", "a:1 |")
    );
    assert!(bar.error.is_some());
    assert_eq!(bar.appended(&strings(&["b:2"])), "(a:1 |) & b:2");
}

#[test]
fn editing_blocks_normalizes_the_query() {
    let bar = QueryBar::new("a:1 & b:2");
    assert_eq!(bar.edited(|tokens| tokens[1] = "|".into()), "a:1 | b:2");
    assert_eq!(bar.edited(|tokens| delete_block(tokens, 0)), "b:2");
}

#[test]
fn join_all_and_joins_multiple_operands_with_ampersand() {
    assert_eq!(join_all_and("*:*", &[]), "*:*");
    assert_eq!(join_all_and("*:*", &strings(&["a:1", "b:2"])), "a:1 & b:2");
    assert_eq!(
        join_all_and("c:3", &strings(&["a:1", "b:2"])),
        "c:3 & a:1 & b:2"
    );
    assert_eq!(
        join_all_and("c:3 | d:4", &strings(&["a:1", "b:2"])),
        "(c:3 | d:4) & a:1 & b:2"
    );
    let bar = QueryBar::new("c:3");
    assert_eq!(
        bar.appended_all(&strings(&["a:1", "b:2"])),
        "c:3 & a:1 & b:2"
    );
}

#[test]
fn projection_or_nest_classification_matches_ttql_rules() {
    assert!(is_projection_or_nest_expr("project:"));
    assert!(is_projection_or_nest_expr("project: &: size:"));
    assert!(is_projection_or_nest_expr("project: & status:todo"));
    assert!(is_projection_or_nest_expr("project: | status:"));
    assert!(is_projection_or_nest_expr("project: - status:todo"));
    assert!(!is_projection_or_nest_expr("status:todo"));
    assert!(!is_projection_or_nest_expr("sum(size:)"));
    assert!(!is_projection_or_nest_expr("project: | status:todo"));
    assert!(!is_projection_or_nest_expr("*:*"));
}

#[test]
fn join_diff_uses_minus_colon_only_when_both_sides_are_projection_or_nest() {
    assert_eq!(join_diff("a:1", "b:2"), "a:1 - b:2");
    assert_eq!(
        join_diff("project:", "status:todo"),
        "project: - status:todo"
    );
    assert_eq!(join_diff("project:", "status:"), "project: -: status:");
    assert_eq!(
        join_diff("project: &: size:", "status:"),
        "project: &: size: -: status:"
    );
    assert_eq!(join_diff("*:*", "status:done"), "*:* - status:done");
    assert_eq!(join_diff("", "status:done"), "*:* - status:done");
    assert_eq!(join_diff("a:1 | b:2", "c:3"), "a:1 | b:2 - c:3");
}

#[test]
fn join_nest_prepends_or_inserts_after_last_nest_operator() {
    assert_eq!(join_nest("*:*", "project:"), "project:");
    assert_eq!(join_nest("", "project:"), "project:");
    assert_eq!(join_nest("size:", "project:"), "project: &: size:");
    assert_eq!(
        join_nest("sum(size:)", "project:"),
        "project: &: sum(size:)"
    );
    assert_eq!(
        join_nest("extension:rs | extension:toml", "project:"),
        "project: &: (extension:rs | extension:toml)"
    );
    assert_eq!(
        join_nest("project: &: sum(size:)", "extension:"),
        "project: &: extension: &: sum(size:)"
    );
    assert_eq!(
        join_nest("project: &: extension: &: sum(size:)", "author:"),
        "project: &: extension: &: author: &: sum(size:)"
    );
}

#[test]
fn query_func_helpers_and_block_tokenization_preserve_structure() {
    assert_eq!(QueryFunc::ALL.len(), 8);
    assert_eq!(QueryFunc::Id.next(), QueryFunc::Count);
    assert_eq!(QueryFunc::Paren.next(), QueryFunc::Id);
    assert!(QueryFunc::Sum.requires_type());
    assert!(QueryFunc::Avg.requires_type());
    assert!(QueryFunc::Max.requires_type());
    assert!(QueryFunc::Min.requires_type());
    assert!(!QueryFunc::Id.requires_type());
    assert!(!QueryFunc::Count.requires_type());
    assert!(!QueryFunc::Eval.requires_type());
    assert!(!QueryFunc::Paren.requires_type());

    assert_eq!(QueryFunc::Sum.apply("size:"), "sum(size:)");
    assert_eq!(QueryFunc::Count.button_label(), "n");
    assert_eq!(QueryFunc::Count.menu_label(), "n (count)");
    assert_eq!(QueryFunc::Count.display_chip("size:"), "n(size:)");
    assert_eq!(QueryFunc::Count.open_token(), Some("count("));
    assert_eq!(QueryFunc::Sum.display_chip("size:"), "Σ(size:)");
    assert_eq!(QueryFunc::Avg.display_chip("size:"), "μ(size:)");
    assert_eq!(QueryFunc::Max.button_label(), "⤒");
    assert_eq!(QueryFunc::Max.menu_label(), "⤒ (max)");
    assert_eq!(QueryFunc::Max.display_chip("size:"), "⤒(size:)");
    assert_eq!(QueryFunc::Max.open_token(), Some("max("));
    assert_eq!(QueryFunc::Min.button_label(), "⤓");
    assert_eq!(QueryFunc::Min.menu_label(), "⤓ (min)");
    assert_eq!(QueryFunc::Min.display_chip("size:"), "⤓(size:)");
    assert_eq!(QueryFunc::Min.open_token(), Some("min("));
    assert_eq!(QueryFunc::Eval.apply("milestone:m1"), "q(milestone:m1)");
    assert_eq!(QueryFunc::Paren.apply("a:1"), "(a:1)");

    assert_eq!(QueryFunc::from_open_token("count("), Some(QueryFunc::Count));
    assert_eq!(QueryFunc::from_open_token("sum("), Some(QueryFunc::Sum));
    assert_eq!(QueryFunc::from_open_token("avg("), Some(QueryFunc::Avg));
    assert_eq!(QueryFunc::from_open_token("max("), Some(QueryFunc::Max));
    assert_eq!(QueryFunc::from_open_token("min("), Some(QueryFunc::Min));
    assert_eq!(QueryFunc::from_open_token("q("), Some(QueryFunc::Eval));
    assert_eq!(QueryFunc::from_open_token("("), Some(QueryFunc::Paren));
    assert_eq!(QueryFunc::from_open_token("foo("), None);

    assert_eq!(QueryFunc::Count.block_open_display(), "n(");
    assert_eq!(QueryFunc::Sum.block_open_display(), "Σ(");
    assert_eq!(QueryFunc::Avg.block_open_display(), "μ(");
    assert_eq!(QueryFunc::Max.block_open_display(), "⤒(");
    assert_eq!(QueryFunc::Min.block_open_display(), "⤓(");
    assert_eq!(QueryFunc::Eval.block_open_display(), "q(");
    assert_eq!(QueryFunc::Paren.block_open_display(), "(");

    assert_eq!(blocks("sum(size:)"), strings(&["sum(", "size:", ")"]));
    assert_eq!(join_blocks(&blocks("sum(size:)")), "sum(size:)");
    assert!(is_blockable("sum(size:)"));

    assert_eq!(
        blocks("avg(A:B | A:C)"),
        strings(&["avg(", "A:B", "|", "A:C", ")"])
    );
    assert_eq!(join_blocks(&blocks("avg(A:B | A:C)")), "avg(A:B | A:C)");
    assert!(is_blockable("avg(A:B | A:C)"));

    assert_eq!(
        blocks("avg(sum(A:B))"),
        strings(&["avg(", "sum(", "A:B", ")", ")"])
    );
    assert_eq!(join_blocks(&blocks("avg(sum(A:B))")), "avg(sum(A:B))");
    assert!(is_blockable("avg(sum(A:B))"));
    assert!(is_blockable("count()"));

    let mut single_fn = blocks("sum(size:)");
    normalize_blocks(&mut single_fn);
    assert_eq!(join_blocks(&single_fn), "sum(size:)");

    let mut del_open = blocks("sum(size:)");
    delete_block(&mut del_open, 0);
    assert_eq!(join_blocks(&del_open), "size:");

    let mut del_close = blocks("avg(A:B | A:C)");
    delete_block(&mut del_close, 4);
    assert_eq!(join_blocks(&del_close), "A:B | A:C");

    let mut del_count = blocks("count()");
    normalize_blocks(&mut del_count);
    assert_eq!(join_blocks(&del_count), "count()");
}

#[test]
fn apply_func_to_block_wraps_operands_parens_and_functions() {
    assert_eq!(
        apply_func_to_block(&blocks("A:B"), 0, QueryFunc::Sum).as_deref(),
        Some("sum(A:B)")
    );
    assert_eq!(
        apply_func_to_block(&blocks("A:B"), 0, QueryFunc::Paren).as_deref(),
        Some("(A:B)")
    );
    assert_eq!(
        apply_func_to_block(&blocks("(A:B | A:C)"), 0, QueryFunc::Avg)
            .as_deref(),
        Some("avg(A:B | A:C)")
    );
    assert_eq!(
        apply_func_to_block(&blocks("(A:B | A:C)"), 4, QueryFunc::Avg)
            .as_deref(),
        Some("avg(A:B | A:C)")
    );
    assert_eq!(
        apply_func_to_block(&blocks("(A:B | A:C)"), 0, QueryFunc::Paren)
            .as_deref(),
        Some("((A:B | A:C))")
    );
    assert_eq!(
        apply_func_to_block(&blocks("sum(A:B)"), 0, QueryFunc::Avg).as_deref(),
        Some("avg(sum(A:B))")
    );
    assert_eq!(
        apply_func_to_block(&blocks("sum(A:B)"), 2, QueryFunc::Avg).as_deref(),
        Some("avg(sum(A:B))")
    );
    assert_eq!(
        apply_func_to_block(&blocks("sum(A:B)"), 0, QueryFunc::Paren)
            .as_deref(),
        Some("(sum(A:B))")
    );
    assert_eq!(
        apply_func_to_block(&blocks("A:B & C:D"), 1, QueryFunc::Sum),
        None
    );
    assert_eq!(apply_func_to_block(&blocks("A:B"), 0, QueryFunc::Id), None);
}

#[test]
fn undo_and_redo_step_history_and_keep_scroll_in_view() {
    let mut bar = QueryBar::new(STAR_QUERY);
    for n in 1..=22 {
        assert!(bar.submit(&format!("tag:{n}")).unwrap());
    }
    assert_eq!(bar.committed, "tag:22");
    assert_eq!(bar.selected_age(), 0);

    // Undo through the whole history slice and past its visible window.
    for expected_age in 1..=22 {
        assert!(bar.undo_history().unwrap());
        assert_eq!(bar.selected_age(), expected_age);
        let slice = bar.history_slice();
        assert!(
            slice.entries.iter().any(|e| e.current),
            "selected row must stay visible at age {expected_age}"
        );
        assert!(
            expected_age >= slice.scroll_age
                && expected_age < slice.scroll_age + HISTORY_MAX_ROWS
        );
    }
    assert!(!bar.undo_history().unwrap());
    assert_eq!(bar.selected_age(), 22);

    // Redo back down to newest and bring scroll_age back with it.
    for expected_age in (0..22).rev() {
        assert!(bar.redo_history().unwrap());
        assert_eq!(bar.selected_age(), expected_age);
        let slice = bar.history_slice();
        assert!(
            slice.entries.iter().any(|e| e.current),
            "selected row must stay visible at age {expected_age}"
        );
        assert!(
            expected_age >= slice.scroll_age
                && expected_age < slice.scroll_age + HISTORY_MAX_ROWS
        );
    }
    assert!(!bar.redo_history().unwrap());
    assert_eq!(bar.committed, "tag:22");
}
