mod query_tests {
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
        assert_eq!(
            part_candidate_query(token, BlockPart::Label, ""),
            "status:"
        );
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
        for name in ["project", "name", "rank"] {
            let kind = TagType::from(name);
            assert!(tags::is_editable(&kind), "{name} must be editable");
            assert!(tags::can_untag(&kind), "{name} must be untaggable");
        }
        for name in [
            "path",
            "parentdir",
            "filename",
            "stem",
            "extension",
            "mtime",
        ] {
            let kind = TagType::from(name);
            assert!(tags::is_editable(&kind), "{name} must be editable");
            assert!(!tags::can_untag(&kind), "{name} must not be untaggable");
        }
        for name in [
            "item_id",
            "item_kind",
            "content",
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
            "name", "rank", "path", "size", "item_id", "filename", "tag",
            "type",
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
    fn join_diff_uses_minus_colon_only_when_both_sides_are_projection_or_nest()
    {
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

        assert_eq!(
            QueryFunc::from_open_token("count("),
            Some(QueryFunc::Count)
        );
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
            apply_func_to_block(&blocks("sum(A:B)"), 0, QueryFunc::Avg)
                .as_deref(),
            Some("avg(sum(A:B))")
        );
        assert_eq!(
            apply_func_to_block(&blocks("sum(A:B)"), 2, QueryFunc::Avg)
                .as_deref(),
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
}

mod drop_plan_tests {
    use crate::model::drop_plan::{drop_branches, merged, Branch};

    fn plan(query: &str) -> Vec<Branch> {
        drop_branches(query).unwrap()
    }

    #[test]
    fn unparsable_drop_query_reports_an_error() {
        assert!(drop_branches("(a:x").is_err());
    }

    fn texts(tags: &[ttfm::TypedTag]) -> Vec<String> {
        tags.iter().map(|t| t.to_string()).collect()
    }

    #[test]
    fn or_query_offers_each_branch() {
        let branches = plan("a:x & b:y | c:z");
        assert_eq!(branches.len(), 2);
        assert_eq!(texts(&branches[0].add), ["a:x", "b:y"]);
        assert_eq!(texts(&branches[1].add), ["c:z"]);
        assert_eq!(branches[0].label(), "a:x & b:y");
        assert_eq!(texts(&merged(&branches).add), ["a:x", "b:y", "c:z"]);
    }

    #[test]
    fn parentheses_multiply_out_into_branches() {
        let branches = plan("(a:x | b:y) & c:z");
        assert_eq!(texts(&branches[0].add), ["a:x", "c:z"]);
        assert_eq!(texts(&branches[1].add), ["b:y", "c:z"]);
    }

    #[test]
    fn difference_removes_the_right_side() {
        let [branch] = &plan("a:x - status:done")[..] else {
            panic!("expected one branch");
        };
        assert_eq!(texts(&branch.add), ["a:x"]);
        assert_eq!(texts(&branch.remove), ["status:done"]);
        assert_eq!(branch.label(), "a:x - status:done");
    }

    #[test]
    fn difference_applies_to_every_preceding_branch() {
        let branches = plan("a:x | b:y - e:z");
        assert!(branches.iter().all(|b| texts(&b.remove) == ["e:z"]));
    }

    #[test]
    fn query_without_exact_user_tags_is_a_no_op() {
        assert!(plan("*:*").is_empty());
        assert!(plan("project:*").is_empty());
        assert!(plan("size:>100").is_empty());
        assert!(plan("extension:rs").is_empty());
    }

    #[test]
    fn not_equal_comparison_removes_the_tag() {
        let [branch] = &plan("status: :^= done")[..] else {
            panic!("expected one branch");
        };
        assert!(branch.add.is_empty());
        assert_eq!(texts(&branch.remove), ["status:done"]);
    }

    #[test]
    fn not_equal_combines_with_and_branches() {
        let [branch] = &plan("a:x & status: :^= done")[..] else {
            panic!("expected one branch");
        };
        assert_eq!(texts(&branch.add), ["a:x"]);
        assert_eq!(texts(&branch.remove), ["status:done"]);
    }

    #[test]
    fn other_comparisons_stay_no_op() {
        assert!(plan("rank:>3").is_empty());
        assert!(plan("size: :^= 10").is_empty());
        assert!(plan("rank:>1 & rank:<3").is_empty());
    }
}

mod db_tests {
    use std::path::Path;
    use std::time::Instant;

    use anyhow::Result;
    use ttfm::edit::confirm::{
        ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
        ReplaceChoice, TargetConflict,
    };
    use ttfm::edit::{FsMove, QueryType};
    use ttfm::types::{ItemId, Label, Order, SType};
    use ttfm::{SearchOptions, TagType};

    use crate::model::db::{
        Db, Page, TagCursor, TagFilter, PAGE_SIZE, TAG_PAGE,
    };
    use crate::model::tags::{id_query, item_path, item_title, parse_tag};

    struct Answer(bool, usize);

    impl ConfirmPrompt for Answer {
        fn ask_confirmation(&mut self, _: &ConfirmSummary) -> Result<bool> {
            self.1 += 1;
            Ok(self.0)
        }

        fn ask_replace_resolution(
            &mut self,
            _: &ItemId,
            _: &TagType,
            candidates: &[Label],
        ) -> Result<ReplaceChoice> {
            Ok(ReplaceChoice {
                label: candidates[0].clone(),
                for_all: true,
            })
        }

        fn ask_conflict_resolution(
            &mut self,
            _: &ItemId,
            _: &Path,
            _: TargetConflict,
        ) -> Result<ConflictChoice> {
            Ok(ConflictChoice::Skip)
        }

        fn ask_hardlink_resolution(
            &mut self,
            _: &ItemId,
            _: &[FsMove],
        ) -> Result<HardlinkChoice> {
            Ok(HardlinkChoice::All)
        }

        fn ask_mkdir_confirmation(&mut self, _: &Path) -> Result<bool> {
            Ok(true)
        }
    }

    fn names(db: &Db, query: &str) -> Vec<String> {
        db.items(query).unwrap().iter().map(item_title).collect()
    }

    #[test]
    fn search_pages_through_the_sample_files() {
        let db = Db::with_samples().unwrap();
        let options = SearchOptions {
            n: Some(10),
            offset: Some(0),
            ..Default::default()
        };
        let page = db.search("item_kind:file", options).unwrap();
        assert_eq!(page.results.len(), 10);
        assert!(page.has_more);
        assert_eq!(names(&db, "status:todo"), ["main.rs"]);
    }

    #[test]
    fn edit_applies_only_after_confirmation() {
        let db = Db::with_samples().unwrap();
        let ids: Vec<ItemId> = db
            .items("name:README.md")
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let target = id_query(&ids);
        let tag = |answer: &mut Answer| {
            db.edit(&target, Some("project:new"), QueryType::Tag, answer)
                .unwrap()
                .updated
        };
        let mut no = Answer(false, 0);
        assert_eq!(tag(&mut no), 0);
        assert!(names(&db, "project:new").is_empty());
        let mut yes = Answer(true, 0);
        assert_eq!(tag(&mut yes), 1);
        assert_eq!((no.1, yes.1), (1, 1));
        assert_eq!(names(&db, "project:new"), ["README.md"]);
    }

    #[test]
    fn untag_without_tags_deletes_the_item() {
        let db = Db::with_samples().unwrap();
        let mut yes = Answer(true, 0);
        let response = db
            .edit(
                "name:meeting.txt",
                Some("item_id:"),
                QueryType::Untag,
                &mut yes,
            )
            .unwrap();
        assert_eq!(response.deleted, 1);
        assert!(names(&db, "name:meeting.txt").is_empty());
    }

    #[test]
    fn creating_a_tag_twice_reports_it_exists() {
        let db = Db::with_samples().unwrap();
        let tag = parse_tag("project:beta").unwrap();
        assert!(db.create_tag(&tag).unwrap());
        assert!(!db.create_tag(&tag).unwrap());
        assert!(db.knows_tag(&tag));
    }

    fn texts(tags: &[ttfm::TypedTag]) -> Vec<String> {
        let mut texts: Vec<String> =
            tags.iter().map(|tag| tag.to_string()).collect();
        texts.sort();
        texts
    }

    fn every_page<T: Clone>(
        page_at: impl Fn(TagCursor) -> Page<T>,
    ) -> Vec<Vec<T>> {
        let mut pages = Vec::new();
        let mut cursor = Some(TagCursor::default());
        while let Some(at) = cursor {
            let page = page_at(at);
            assert!(page.entries.len() <= TAG_PAGE);
            cursor = page.next;
            pages.push(page.entries);
        }
        pages
    }

    #[test]
    fn created_type_is_known_and_listed() {
        let db = Db::with_samples().unwrap();
        let mood = TagType::from("mood");
        assert!(!db.knows_type(&mood));
        assert!(db.knows_type(&TagType::from("project")));
        assert!(db.knows_type(&TagType::from("size")));
        assert!(db.create_type(&mood).unwrap());
        assert!(!db.create_type(&mood).unwrap());
        assert!(db.knows_type(&mood));
        let listed = every_page(|at| db.type_page("moo", at)).concat();
        assert_eq!(listed, [mood]);
    }

    #[test]
    fn type_page_has_no_placeholder_row_after_definitions_exist() {
        let db = Db::with_samples().unwrap();
        db.create_tag(&parse_tag("status:wip").unwrap()).unwrap();
        db.create_type(&TagType::from("mood")).unwrap();
        let listed = every_page(|at| db.type_page("", at)).concat();
        let names: Vec<String> = listed.iter().map(|t| t.to_string()).collect();
        assert!(
            !names.iter().any(|n| n.eq_ignore_ascii_case("null")),
            "{names:?}"
        );
        assert!(names.contains(&"mood".to_string()));
    }

    #[test]
    fn listings_follow_a_tag_of_a_new_type_attached_after_listing() {
        let db = Db::with_samples().unwrap();
        let empty = TagFilter::default();
        let mood = TagType::from("mood");
        assert!(!db.knows_type(&mood));
        db.user_tag_page(&empty, TagCursor::default());
        db.type_page("", TagCursor::default());
        let mut yes = Answer(true, 0);
        db.edit(
            "name:README.md",
            Some("mood:calm"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        let tags = db.user_tag_page(&empty, TagCursor::default()).entries;
        assert!(texts(&tags).contains(&"mood:calm".to_string()));
        let types = every_page(|at| db.type_page("moo", at)).concat();
        assert_eq!(types, [mood.clone()]);
        assert!(db.knows_type(&mood));
    }

    #[test]
    fn db_type_properties_reflects_custom_strategy_and_bitical_type() {
        use ttfm::edit::EditStrategy;
        use ttfm::types::BiticalType;

        use crate::model::tags::TypeProperties;

        let db = Db::with_samples().unwrap();
        let project = TagType::from("project");
        assert_eq!(
            db.type_properties(&project),
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Append),
                data_type: Some(BiticalType::String),
            }
        );

        let mut yes = Answer(true, 0);
        db.edit(
            "type:project",
            Some("strategy:replace"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        assert_eq!(
            db.type_properties(&project),
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Replace),
                data_type: Some(BiticalType::String),
            }
        );

        let score = TagType::from("score");
        db.create_type(&score).unwrap();
        db.edit(
            "type:score",
            Some("bitical_type:integer"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        assert_eq!(
            db.type_properties(&score),
            TypeProperties {
                is_builtin: false,
                strategy: Some(EditStrategy::Append),
                data_type: Some(BiticalType::Integer),
            }
        );
    }

    #[test]
    fn knows_attached_and_defined_tags_only() {
        let db = Db::with_samples().unwrap();
        let beta = parse_tag("project:beta").unwrap();
        assert!(db.knows_tag(&parse_tag("project:selector").unwrap()));
        assert!(!db.knows_tag(&beta));
        db.create_tag(&beta).unwrap();
        assert!(db.knows_tag(&beta));
        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert!(!db.knows_tag(&spaced));
        db.create_tag(&spaced).unwrap();
        assert!(db.knows_tag(&spaced));
    }

    #[test]
    fn user_tag_page_lists_only_user_tags() {
        let db = Db::with_samples().unwrap();
        let page =
            db.user_tag_page(&TagFilter::default(), TagCursor::default());
        assert_eq!(
            texts(&page.entries),
            [
                "album:holiday",
                "project:selector",
                "status:done",
                "status:todo"
            ]
        );
        assert_eq!(page.next, None);
    }

    #[test]
    fn user_tag_page_lists_a_definition_exactly_once() {
        let db = Db::with_samples().unwrap();
        db.create_tag(&parse_tag("project:beta").unwrap()).unwrap();
        db.create_tag(&parse_tag("project:selector").unwrap())
            .unwrap();
        let page =
            db.user_tag_page(&TagFilter::default(), TagCursor::default());
        assert_eq!(
            texts(&page.entries),
            [
                "album:holiday",
                "project:beta",
                "project:selector",
                "status:done",
                "status:todo"
            ]
        );
    }

    #[test]
    fn user_tag_page_filters_by_label_or_type_text() {
        let db = Db::with_samples().unwrap();
        let by_label =
            db.user_tag_page(&TagFilter::new("", "sel"), TagCursor::default());
        assert_eq!(texts(&by_label.entries), ["project:selector"]);
        let by_type =
            db.user_tag_page(&TagFilter::new("stat", ""), TagCursor::default());
        assert_eq!(texts(&by_type.entries), ["status:done", "status:todo"]);
        let both = db
            .user_tag_page(&TagFilter::new("sta", "don"), TagCursor::default());
        assert_eq!(texts(&both.entries), ["status:done"]);
        let nothing =
            db.user_tag_page(&TagFilter::new("zzz", ""), TagCursor::default());
        assert!(nothing.entries.is_empty());
        assert_eq!(nothing.next, None);
    }

    #[test]
    fn user_tags_load_twenty_at_a_time() {
        let db = Db::with_samples().unwrap();
        for index in 0..25 {
            let tag = parse_tag(&format!("bulk:n{index:02}")).unwrap();
            db.create_tag(&tag).unwrap();
        }
        let pages =
            every_page(|at| db.user_tag_page(&TagFilter::default(), at));
        assert_eq!(pages[0].len(), TAG_PAGE);
        let all: Vec<ttfm::TypedTag> = pages.concat();
        let mut distinct = texts(&all);
        distinct.dedup();
        assert_eq!(distinct.len(), 29);
        assert_eq!(all.len(), 29);
    }

    #[test]
    fn system_tags_load_twenty_at_a_time_without_user_tags() {
        let db = Db::with_samples().unwrap();
        let first =
            db.system_tag_page(&TagFilter::default(), TagCursor::default());
        assert_eq!(first.entries.len(), TAG_PAGE);
        assert!(first.next.is_some());
        let pages =
            every_page(|at| db.system_tag_page(&TagFilter::default(), at));
        let all: Vec<ttfm::TypedTag> = pages.concat();
        let is_custom =
            |tag: &ttfm::TypedTag| matches!(tag.tag_type(), TagType::Custom(_));
        assert!(!all.iter().any(is_custom));
        let mut distinct = texts(&all);
        distinct.dedup();
        assert_eq!(distinct.len(), all.len());
        let every: Vec<ttfm::TypedTag> = db
            .items("tag:*")
            .unwrap()
            .iter()
            .filter_map(|item| parse_tag(&item_title(item)))
            .filter(|tag| !is_custom(tag))
            .collect();
        let all_texts = texts(&all);
        for tag in &every {
            assert!(
                all_texts.contains(&tag.to_string()),
                "missing partition tag {tag}"
            );
        }
        assert!(all_texts.contains(&"item_kind:file".to_string()));
        assert!(all_texts.contains(&"origin:file".to_string()));
        assert!(all_texts.contains(&"rank:0".to_string()));
        assert!(all_texts.iter().any(|s| s.starts_with("item_id:")));
        assert!(all_texts.iter().any(|s| s.starts_with("size:")));
        assert!(all_texts.iter().any(|s| s.starts_with("mtime:")));
    }

    #[test]
    fn system_tag_page_filters_by_text() {
        let db = Db::with_samples().unwrap();
        let by_type = TagFilter::new("extension", "");
        let found =
            texts(&every_page(|at| db.system_tag_page(&by_type, at)).concat());
        assert!(found.contains(&"extension:rs".to_string()), "{found:?}");
        assert!(found.iter().all(|text| text.starts_with("extension:")));
        let both = TagFilter::new("ext", "to");
        let found =
            texts(&every_page(|at| db.system_tag_page(&both, at)).concat());
        assert_eq!(found, ["extension:toml"]);
        let by_label = TagFilter::new("", "toml");
        let found =
            texts(&every_page(|at| db.system_tag_page(&by_label, at)).concat());
        assert!(found.contains(&"extension:toml".to_string()), "{found:?}");
        assert!(found.iter().all(|text| text.contains("toml")), "{found:?}");
    }

    #[test]
    fn types_load_twenty_at_a_time_and_filter_by_text() {
        let db = Db::with_samples().unwrap();
        let pages = every_page(|at| db.type_page("", at));
        assert_eq!(pages[0].len(), TAG_PAGE);
        let all: Vec<String> =
            pages.concat().iter().map(|t| t.to_string()).collect();
        assert_eq!(all.len(), db.items("type:*").unwrap().len());
        assert!(all.contains(&"project".to_string()));
        let found = every_page(|at| db.type_page("stat", at)).concat();
        let found: Vec<String> = found.iter().map(|t| t.to_string()).collect();
        assert_eq!(found, ["status"]);
    }

    #[test]
    fn operand_candidates_list_user_tags_before_every_type() {
        let db = Db::with_samples().unwrap();
        let all = db.operand_candidates("");
        let user = [
            "album:holiday",
            "project:selector",
            "status:done",
            "status:todo",
        ];
        assert_eq!(&all[..4], user, "{all:?}");
        for tag_type in ["name:", "size:", "project:"] {
            assert!(all.contains(&tag_type.to_string()), "{all:?}");
        }
        assert_eq!(db.operand_candidates("project:"), ["project:selector"]);
    }

    #[test]
    fn operand_candidates_follow_a_comparison_operator() {
        let db = Db::with_samples().unwrap();
        let sizes = db.operand_candidates("size:>");
        assert!(!sizes.is_empty());
        assert!(sizes.iter().all(|s| s.starts_with("size:>")), "{sizes:?}");
        let times = db.operand_candidates("mtime:<");
        assert!(times.contains(&"mtime:<today".to_string()), "{times:?}");
    }

    #[test]
    fn ids_cover_registered_files_only() {
        let db = Db::with_samples().unwrap();
        let found = db.items("name:main.rs").unwrap();
        let path = item_path(&found[0]).unwrap();
        let ids = db.ids_of(&[path, "/nowhere/unknown.bin".into()]).unwrap();
        assert_eq!(ids, [found[0].id]);
    }

    #[test]
    fn candidates_complete_labels_and_types() {
        let db = Db::with_samples().unwrap();
        let labels = db.panel_candidates("status:do");
        assert!(labels.contains(&"status:done".to_string()), "{labels:?}");
        let types = db.panel_candidates("sta");
        assert!(types.iter().any(|t| t.starts_with("status")), "{types:?}");
        let all = db.panel_candidates("status:");
        assert!(all.contains(&"status:todo".to_string()), "{all:?}");
    }

    #[test]
    fn cached_star_paging_serves_subsequent_pages_immediately() {
        let db = Db::with_samples().unwrap();
        let page_opts = |offset| SearchOptions {
            n: Some(PAGE_SIZE),
            offset: Some(offset),
            order: vec![Order::desc(SType::Rank)],
            ..Default::default()
        };
        let p0 = db.search("*:*", page_opts(0)).unwrap();
        assert_eq!(p0.results.len(), PAGE_SIZE);
        assert!(p0.has_more);

        let t1 = Instant::now();
        let p1 = db.search("*:*", page_opts(PAGE_SIZE)).unwrap();
        let elapsed = t1.elapsed();
        assert_eq!(p1.results.len(), PAGE_SIZE);
        assert!(p1.has_more);
        assert!(
            elapsed.as_millis() < 50,
            "second page took {elapsed:?}, expected cached slice"
        );
        assert!(p1.results.iter().all(|i| !p0.results.contains(i)));
    }

    #[test]
    fn search_past_end_returns_empty_with_no_more() {
        let db = Db::with_samples().unwrap();
        let res = db
            .search(
                "status:todo",
                SearchOptions {
                    n: Some(10),
                    offset: Some(99),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(res.results.is_empty());
        assert!(!res.has_more);
    }

    #[test]
    fn search_cache_invalidates_after_edit_and_create_tag() {
        let db = Db::with_samples().unwrap();
        assert!(names(&db, "project:new").is_empty());

        let ids: Vec<ItemId> = db
            .items("name:README.md")
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let mut yes = Answer(true, 0);
        db.edit(
            &id_query(&ids),
            Some("project:new"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        assert_eq!(names(&db, "project:new"), ["README.md"]);

        let tag = parse_tag("project:beta").unwrap();
        assert!(!db.knows_tag(&tag));
        assert!(db.create_tag(&tag).unwrap());
        assert!(db.knows_tag(&tag));
    }

    #[test]
    fn escape_ttql_quoted_handles_quotes_backslashes_and_glob_meta() {
        use crate::model::db::escape_ttql_quoted;

        assert_eq!(escape_ttql_quoted("a\"b\\c", false), "a\\\"b\\\\c");
        assert_eq!(escape_ttql_quoted("a*b?[c]", false), "a*b?[c]");
        assert_eq!(escape_ttql_quoted("a\nb\rc\td", false), "a\\nb\\rc\\td");
        assert_eq!(
            escape_ttql_quoted("a\\b*?[c]", true),
            "a\\\\\\\\b\\*\\?\\[c\\]"
        );
        assert_eq!(escape_ttql_quoted("a\"b", true), "a\\\"b");
    }

    #[test]
    fn tag_exact_and_glob_queries_format_ttql_selectors() {
        use crate::model::db::{tag_exact_query, tag_glob_query};

        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert_eq!(tag_exact_query(&spaced), "tag:\"project:two words\"");

        let quoted = parse_tag("project:\"say \\\"hi\\\"\"").unwrap();
        assert_eq!(tag_exact_query(&quoted), "tag:\"project:say \\\"hi\\\"\"");

        assert_eq!(tag_glob_query("project", ""), "tag:\"project:*\"");
        assert_eq!(
            tag_glob_query("project", "a*b[1]"),
            "tag:\"project:*a\\*b\\[1\\]*\""
        );
        assert_eq!(
            tag_glob_query("project", "c:\\dir"),
            "tag:\"project:*c:\\\\\\\\dir*\""
        );
    }

    #[test]
    fn parse_tag_row_handles_typed_labels_spaces_quotes_and_empty() {
        use crate::model::db::parse_tag_row;

        assert_eq!(parse_tag_row("is_dir:true"), parse_tag("is_dir:true"));
        assert_eq!(
            parse_tag_row("project:two words").unwrap().to_string(),
            "project:two words"
        );
        assert_eq!(
            parse_tag_row("project:say \"hi\"").unwrap().to_string(),
            "project:say \"hi\""
        );
        assert_eq!(parse_tag_row("project:"), None);
        assert_eq!(parse_tag_row("no_colon"), None);
    }

    #[test]
    fn partition_origins_counts_valid_origins_and_refreshes_on_create() {
        let db = Db::with_samples().unwrap();
        assert_eq!(db.partition_origins("project"), 1);
        assert_eq!(db.partition_origins("extension"), 1);
        assert_eq!(db.partition_origins("brandnew"), 0);
        assert_eq!(db.partition_origins("size"), 0);

        let created = parse_tag("brandnew:v1").unwrap();
        assert!(db.create_tag(&created).unwrap());
        assert_eq!(db.partition_origins("brandnew"), 1);
    }

    #[test]
    fn partition_sources_orders_and_filters_user_and_system_partitions() {
        let db = Db::with_samples().unwrap();
        let user = db.partition_sources(true, &TagFilter::default());
        assert_eq!(
            user,
            ["tag:\"album:*\"", "tag:\"project:*\"", "tag:\"status:*\""]
        );

        let user_filtered =
            db.partition_sources(true, &TagFilter::new("pro", "sel"));
        assert_eq!(user_filtered, ["tag:\"project:*sel*\""]);

        let sys_filtered =
            db.partition_sources(false, &TagFilter::new("ext", "to"));
        assert_eq!(sys_filtered, ["tag:\"extension:*to*\""]);

        let sys_all = db.partition_sources(false, &TagFilter::default());
        assert!(!sys_all.iter().any(|q| q.contains("project:")));

        let extra = parse_tag("alpha_tag:v1").unwrap();
        assert!(db.create_tag(&extra).unwrap());
        let user_after = db.partition_sources(true, &TagFilter::default());
        assert_eq!(user_after[..2], ["tag:\"album:*\"", "tag:\"alpha_tag:*\""]);
    }

    #[test]
    fn type_page_and_knows_type_ignore_null_and_paginate_at_tag_page() {
        let db = Db::with_samples().unwrap();
        let mood = TagType::from("mood");
        assert!(!db.knows_type(&mood));
        assert!(db.create_type(&mood).unwrap());
        assert!(!db.create_type(&mood).unwrap());
        assert!(db.knows_type(&mood));
        assert!(db.knows_type(&TagType::from("size")));
        assert!(!db.knows_type(&TagType::from("null")));
        assert!(!db.knows_type(&TagType::from("NULL")));

        for index in 0..TAG_PAGE {
            let extra = TagType::from(format!("tpage{index:02}"));
            assert!(db.create_type(&extra).unwrap());
        }
        let exact = db.type_page("tpage", TagCursor::default());
        assert_eq!(exact.entries.len(), TAG_PAGE);
        assert_eq!(exact.next, None);

        assert!(db.create_type(&TagType::from("tpage20")).unwrap());
        let first = db.type_page("tpage", TagCursor::default());
        assert_eq!(first.entries.len(), TAG_PAGE);
        let second = db.type_page("tpage", first.next.unwrap());
        assert_eq!(second.entries.len(), 1);
        assert_eq!(second.next, None);
    }

    #[test]
    fn lookup_tag_kind_and_knows_tag_distinguish_defined_attached_and_excluded()
    {
        use ttfm::ItemKind;

        let db = Db::with_samples().unwrap();
        let selector = parse_tag("project:selector").unwrap();
        let missing = parse_tag("brandnew:missing").unwrap();
        let part_miss = parse_tag("project:missing").unwrap();

        assert_eq!(db.lookup_tag_kind(&missing), None);
        assert_eq!(db.lookup_tag_kind(&part_miss), None);
        assert_eq!(db.lookup_tag_kind(&selector), Some(ItemKind::Volatile));
        assert!(db.knows_tag(&selector));
        assert!(!db.knows_tag(&missing));
        assert!(!db.knows_tag(&part_miss));

        assert!(db.create_tag(&selector).unwrap());
        assert!(!db.create_tag(&selector).unwrap());
        assert!(db.knows_tag(&selector));

        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert!(db.create_tag(&spaced).unwrap());
        assert!(!db.create_tag(&spaced).unwrap());
        assert_eq!(db.lookup_tag_kind(&spaced), Some(ItemKind::Tag));
        assert!(db.knows_tag(&spaced));

        assert!(db.knows_tag(&parse_tag("size:20").unwrap()));
        assert!(!db.knows_tag(&parse_tag("size:999999").unwrap()));
    }

    #[test]
    fn knows_tag_escapes_glob_metacharacters_when_checking_exact_match() {
        let db = Db::with_samples().unwrap();
        let ids: Vec<ItemId> = db
            .items("name:main.rs")
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let mut yes = Answer(true, 0);
        db.edit(
            &id_query(&ids),
            Some("project:\"a1\""),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
        let bracketed = parse_tag("project:\"a[1]\"").unwrap();
        assert!(db.create_tag(&bracketed).unwrap());
        assert!(db.knows_tag(&bracketed));
        assert!(!db.knows_tag(&parse_tag("project:\"a[2]\"").unwrap()));
        assert!(!db.knows_tag(&parse_tag("project:\"xa[1]\"").unwrap()));
    }

    #[test]
    fn user_tag_page_lists_defined_spaced_tags_and_literal_filters() {
        let db = Db::with_samples().unwrap();
        let spaced = parse_tag("project:\"two words\"").unwrap();
        let bracketed = parse_tag("project:\"a[1]\"").unwrap();
        let plain = parse_tag("project:a1").unwrap();
        assert!(db.create_tag(&spaced).unwrap());
        assert!(db.create_tag(&bracketed).unwrap());
        assert!(db.create_tag(&plain).unwrap());

        let all = every_page(|at| db.tag_page(true, &TagFilter::default(), at));
        let listed = texts(&all.concat());
        assert!(
            listed.contains(&"project:two words".to_string()),
            "{listed:?}"
        );
        assert!(listed.contains(&"project:a[1]".to_string()), "{listed:?}");

        let by_space = every_page(|at| {
            db.user_tag_page(&TagFilter::new("", "two words"), at)
        });
        assert_eq!(texts(&by_space.concat()), ["project:two words"]);

        let by_bracket = every_page(|at| {
            db.user_tag_page(&TagFilter::new("project", "a[1]"), at)
        });
        assert_eq!(texts(&by_bracket.concat()), ["project:a[1]"]);

        let empty = db.user_tag_page(
            &TagFilter::new("no_such_type", ""),
            TagCursor::default(),
        );
        assert!(empty.entries.is_empty());
        assert_eq!(empty.next, None);
    }

    #[test]
    fn system_tag_page_handles_glob_meta_filters_and_unknown_types() {
        let db = Db::with_samples().unwrap();
        let rs_names = every_page(|at| {
            db.tag_page(false, &TagFilter::new("filename", ".rs"), at)
        });
        assert_eq!(
            texts(&rs_names.concat()),
            ["filename:main.rs", "filename:ui.rs"]
        );

        let bracket = every_page(|at| {
            db.system_tag_page(&TagFilter::new("extension", "["), at)
        });
        assert!(bracket.concat().is_empty());

        let unknown = db.system_tag_page(
            &TagFilter::new("no_such_type", ""),
            TagCursor::default(),
        );
        assert!(unknown.entries.is_empty());
        assert_eq!(unknown.next, None);
    }

    #[test]
    fn system_tag_page_lists_fixed_intrinsic_and_nonzero_rank_fast() {
        let db = Db::with_samples().unwrap();
        let kind_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("item_kind", ""), at)
            })
            .concat(),
        );
        assert!(kind_tags.contains(&"item_kind:file".to_string()));

        let origin_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("origin", ""), at)
            })
            .concat(),
        );
        assert!(origin_tags.contains(&"origin:file".to_string()));

        let id_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("item_id", ""), at)
            })
            .concat(),
        );
        assert!(!id_tags.is_empty());
        assert!(id_tags.iter().all(|s| s.starts_with("item_id:")));

        let size_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("size", ""), at)
            })
            .concat(),
        );
        assert!(!size_tags.is_empty());

        let mtime_tags = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("mtime", ""), at)
            })
            .concat(),
        );
        assert!(!mtime_tags.is_empty());

        let mut yes = Answer(true, 0);
        db.edit("name:main.rs", Some("rank:7"), QueryType::Tag, &mut yes)
            .unwrap();
        let ranks = texts(
            &every_page(|at| {
                db.system_tag_page(&TagFilter::new("rank", ""), at)
            })
            .concat(),
        );
        assert!(ranks.contains(&"rank:0".to_string()), "{ranks:?}");
        assert!(ranks.contains(&"rank:7".to_string()), "{ranks:?}");

        let non_num = TagFilter::new("", "toml");
        let sources = db.partition_sources(false, &non_num);
        assert!(!sources.iter().any(|s| {
            s.starts_with("item_id:")
                || s.starts_with("size:")
                || s.starts_with("mtime:")
                || s.starts_with("rank:")
        }));
        let found =
            texts(&every_page(|at| db.system_tag_page(&non_num, at)).concat());
        assert!(found.contains(&"extension:toml".to_string()));
    }

    #[test]
    fn tag_filter_exact_match_rules() {
        let todo = parse_tag("status:todo").unwrap();
        let status = TagType::from("status");
        let name = TagType::from("name");
        let filename = TagType::from("filename");

        let empty = TagFilter::default();
        assert!(empty.is_empty());
        assert!(!empty.is_exact_tag(&todo));
        assert!(!empty.is_exact_type(&status));

        let kind_only = TagFilter::new("name", "");
        assert!(!kind_only.is_empty());
        assert!(kind_only.is_exact_type(&name));
        assert!(!kind_only.is_exact_type(&filename));
        assert!(kind_only.is_exact_tag(&parse_tag("name:main.rs").unwrap()));
        assert!(
            !kind_only.is_exact_tag(&parse_tag("filename:main.rs").unwrap())
        );

        let label_only = TagFilter::new("", "todo");
        assert!(label_only.is_exact_tag(&todo));
        assert!(
            !label_only.is_exact_tag(&parse_tag("status:todo_extra").unwrap())
        );
        assert!(!label_only.is_exact_type(&status));

        let both = TagFilter::new("status", "todo");
        assert!(both.is_exact_tag(&todo));
        assert!(!both.is_exact_tag(&parse_tag("status:todo_extra").unwrap()));
        assert!(!both.is_exact_tag(&parse_tag("project:todo").unwrap()));
        assert!(both.is_exact_type(&status));
    }

    #[test]
    fn type_page_places_exact_match_first() {
        let db = Db::with_samples().unwrap();
        let page = db.type_page("name", TagCursor::default());
        assert_eq!(page.entries.first(), Some(&TagType::from("name")));
        assert!(page.entries.contains(&TagType::from("filename")));

        let ordered = every_page(|at| db.type_page("name", at)).concat();
        assert_eq!(ordered.first(), Some(&TagType::from("name")));
        assert!(ordered.contains(&TagType::from("filename")));
    }

    #[test]
    fn tag_pages_place_exact_matches_first_without_duplicates_and_stay_fast() {
        use std::collections::BTreeSet;

        let db = Db::with_samples().unwrap();

        // 1. Type-only filter places exact type (`name:*`) before `filename:*`.
        let name_tags = every_page(|at| {
            db.system_tag_page(&TagFilter::new("name", ""), at)
        })
        .concat();
        let first_filename = name_tags
            .iter()
            .position(|t| t.tag_type().to_string() == "filename")
            .expect("filename:* partial matches must exist");
        assert!(first_filename > 0);
        assert!(name_tags[..first_filename]
            .iter()
            .all(|t| t.tag_type().to_string() == "name"));
        let unique_name: BTreeSet<String> =
            name_tags.iter().map(|t| t.to_string()).collect();
        assert_eq!(unique_name.len(), name_tags.len());

        // 2. Both kind + label uses exact dictionary source first, no dupes.
        let todo_extra = parse_tag("status:todo_extra").unwrap();
        let proj_todo = parse_tag("project:todo_list").unwrap();
        assert!(db.create_tag(&todo_extra).unwrap());
        assert!(db.create_tag(&proj_todo).unwrap());

        let both_filter = TagFilter::new("status", "todo");
        let sources = db.partition_sources(true, &both_filter);
        assert_eq!(
            sources.first().map(String::as_str),
            Some("tag:\"status:todo\"")
        );
        let status_todo_tags: Vec<String> =
            every_page(|at| db.user_tag_page(&both_filter, at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(
            status_todo_tags,
            vec!["status:todo".to_string(), "status:todo_extra".to_string()]
        );

        // 3. Label-only puts exact label ahead of partial matches, no dupes.
        let label_tags: Vec<String> =
            every_page(|at| db.user_tag_page(&TagFilter::new("", "todo"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(label_tags.first().map(String::as_str), Some("status:todo"));
        assert!(label_tags.contains(&"status:todo_extra".to_string()));
        assert!(label_tags.contains(&"project:todo_list".to_string()));
        let unique_lbl: BTreeSet<&String> = label_tags.iter().collect();
        assert_eq!(unique_lbl.len(), label_tags.len());
    }

    #[test]
    fn tag_filter_parse_and_classify_type_handle_single_and_colon_queries() {
        use crate::model::db::TypeMatch;

        assert_eq!(TagFilter::parse(""), TagFilter::default());
        assert_eq!(TagFilter::parse(" * "), TagFilter::default());
        assert_eq!(TagFilter::parse("todo"), TagFilter::any("todo"));
        assert_eq!(
            TagFilter::parse("status:todo"),
            TagFilter::new("status", "todo")
        );
        assert_eq!(TagFilter::parse("status:"), TagFilter::new("status", ""));
        assert_eq!(TagFilter::parse(":todo"), TagFilter::new("", "todo"));
        assert_eq!(TagFilter::parse("status:*"), TagFilter::new("status", ""));

        let stat = TagFilter::parse("status");
        assert!(stat.admits(&parse_tag("status:done").unwrap()));
        assert!(stat.admits(&parse_tag("note:status").unwrap()));
        assert!(!stat.admits(&parse_tag("project:selector").unwrap()));
        assert_eq!(
            stat.classify_type(&TagType::from("status")),
            TypeMatch::Exact
        );
        assert_eq!(
            stat.classify_type(&TagType::from("status_v2")),
            TypeMatch::Direct
        );
        assert_eq!(
            stat.classify_type(&TagType::from("project")),
            TypeMatch::Indirect
        );

        let colon = TagFilter::parse("status:todo");
        assert_eq!(
            colon.classify_type(&TagType::from("status")),
            TypeMatch::Exact
        );
        let label_only = TagFilter::parse(":todo");
        assert_eq!(
            label_only.classify_type(&TagType::from("status")),
            TypeMatch::Indirect
        );
    }

    #[test]
    fn system_tag_page_includes_meta_wildcard_tags_and_filters_them() {
        use std::collections::BTreeSet;

        let db = Db::with_samples().unwrap();
        let p1 =
            db.system_tag_page(&TagFilter::default(), TagCursor::default());
        let first_two: Vec<String> =
            p1.entries.iter().take(2).map(|t| t.to_string()).collect();
        assert_eq!(first_two, ["tag:*", "type:*"]);

        let all: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::default(), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert!(all.contains(&"tag:*".to_string()));
        assert!(all.contains(&"type:*".to_string()));

        let tag_hits: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("tag"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(tag_hits.first().map(String::as_str), Some("tag:*"));

        let type_hits: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("type"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(type_hits.first().map(String::as_str), Some("type:*"));

        let star_hits: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("type:"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert_eq!(star_hits, vec!["type:*".to_string()]);

        let any_todo: Vec<String> =
            every_page(|at| db.system_tag_page(&TagFilter::parse("toml"), at))
                .concat()
                .into_iter()
                .map(|t| t.to_string())
                .collect();
        assert!(any_todo.contains(&"extension:toml".to_string()));
        assert!(!any_todo.contains(&"tag:*".to_string()));
        let unique: BTreeSet<&String> = all.iter().collect();
        assert_eq!(unique.len(), all.len());
    }

    #[test]
    fn type_entry_page_splits_user_system_and_orders_exact_direct_indirect() {
        use crate::model::db::TypeMatch;

        let db = Db::with_samples().unwrap();
        db.create_type(&TagType::from("todo_list")).unwrap();

        let user_all = every_page(|at| {
            db.type_entry_page(true, &TagFilter::default(), at)
        })
        .concat();
        assert!(user_all
            .iter()
            .any(|e| e.tag_type == TagType::from("project")));
        assert!(!user_all
            .iter()
            .any(|e| e.tag_type == TagType::from("extension")));

        let sys_all = every_page(|at| {
            db.type_entry_page(false, &TagFilter::default(), at)
        })
        .concat();
        assert!(sys_all
            .iter()
            .any(|e| e.tag_type == TagType::from("extension")));
        assert!(!sys_all
            .iter()
            .any(|e| e.tag_type == TagType::from("project")));

        let todo_entries = every_page(|at| {
            db.type_entry_page(true, &TagFilter::parse("todo"), at)
        })
        .concat();
        let todo_idx = todo_entries
            .iter()
            .position(|e| e.tag_type == TagType::from("todo_list"))
            .expect("direct type match must appear even with 0 tags");
        let status_idx = todo_entries
            .iter()
            .position(|e| e.tag_type == TagType::from("status"))
            .expect("indirect type via status:todo must appear");
        assert!(todo_idx < status_idx);
        assert_eq!(todo_entries[todo_idx].match_kind, TypeMatch::Direct);
        assert_eq!(todo_entries[status_idx].match_kind, TypeMatch::Indirect);

        let name_entries = every_page(|at| {
            db.type_entry_page(false, &TagFilter::parse("name"), at)
        })
        .concat();
        assert_eq!(name_entries[0].tag_type, TagType::from("name"));
        assert_eq!(name_entries[0].match_kind, TypeMatch::Exact);
        let fname = name_entries
            .iter()
            .find(|e| e.tag_type == TagType::from("filename"))
            .unwrap();
        assert_eq!(fname.match_kind, TypeMatch::Direct);
    }

    #[test]
    fn tag_filter_is_narrowing_of_checks_subset_inclusion() {
        let empty = TagFilter::default();
        let any_to = TagFilter::parse("to");
        let any_todo = TagFilter::parse("todo");
        let kind_stat = TagFilter::parse("status:");
        let colon_todo = TagFilter::parse("status:todo");
        let colon_proj = TagFilter::parse("project:todo");

        assert!(empty.is_narrowing_of(&empty));
        assert!(any_to.is_narrowing_of(&empty));
        assert!(colon_todo.is_narrowing_of(&empty));
        assert!(!empty.is_narrowing_of(&any_to));

        assert!(any_todo.is_narrowing_of(&any_to));
        assert!(!any_to.is_narrowing_of(&any_todo));
        assert!(colon_todo.is_narrowing_of(&any_to));
        assert!(colon_todo.is_narrowing_of(&TagFilter::parse("stat")));
        assert!(!any_todo.is_narrowing_of(&kind_stat));

        assert!(colon_todo.is_narrowing_of(&kind_stat));
        assert!(colon_todo.is_narrowing_of(&TagFilter::new("status", "to")));
        assert!(colon_todo.is_narrowing_of(&TagFilter::new("stat", "to")));
        assert!(!colon_todo.is_narrowing_of(&colon_proj));
        assert!(!TagFilter::new("status", "to").is_narrowing_of(&colon_todo));
    }

    #[test]
    fn filtered_tag_search_uses_constant_cross_queries_and_caches_toggles() {
        let db = Db::with_samples().unwrap();
        for index in 0..15 {
            let tag = parse_tag(&format!("bulk{index:02}:alpha")).unwrap();
            assert!(db.create_tag(&tag).unwrap());
        }
        assert!(db.create_tag(&parse_tag("bulk00:needle").unwrap()).unwrap());
        assert!(db
            .create_tag(&parse_tag("other:needle_extra").unwrap())
            .unwrap());

        let filter = TagFilter::parse("needle");
        db.reset_tag_query_count();
        let user = db.user_tag_page(&filter, TagCursor::default());
        let user_queries = db.tag_query_count();
        let user_strs: Vec<String> =
            user.entries.iter().map(|t| t.to_string()).collect();
        assert_eq!(user_strs, ["bulk00:needle", "other:needle_extra"]);
        assert!(
            user_queries <= 2,
            "expected <= 2 cross-partition queries, got {user_queries}"
        );

        db.reset_tag_query_count();
        let _sys = db.system_tag_page(&filter, TagCursor::default());
        let sys_queries = db.tag_query_count();
        assert!(
            sys_queries <= 4,
            "sys search must reuse dict cache + probes: {sys_queries}"
        );

        db.reset_tag_query_count();
        let user_types =
            db.type_entry_page(true, &filter, TagCursor::default());
        let sys_types =
            db.type_entry_page(false, &filter, TagCursor::default());
        let user_again = db.user_tag_page(&filter, TagCursor::default());
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(user_again.entries, user.entries);
        let type_names: Vec<String> = user_types
            .entries
            .iter()
            .map(|e| e.tag_type.to_string())
            .collect();
        assert_eq!(type_names, ["bulk00", "other"]);
        assert!(sys_types.entries.is_empty());
    }

    #[test]
    fn narrowing_completed_filter_uses_zero_db_queries_and_invalidates_on_write(
    ) {
        let db = Db::with_samples().unwrap();
        let broad = TagFilter::parse("to");
        let broad_page = db.user_tag_page(&broad, TagCursor::default());
        assert_eq!(broad_page.next, None);

        db.reset_tag_query_count();
        let mid =
            db.user_tag_page(&TagFilter::parse("tod"), TagCursor::default());
        let narrow =
            db.user_tag_page(&TagFilter::parse("todo"), TagCursor::default());
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(
            mid.entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            ["status:todo"]
        );
        assert_eq!(
            narrow
                .entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            ["status:todo"]
        );

        let todo_new = parse_tag("status:todo_new").unwrap();
        assert!(db.create_tag(&todo_new).unwrap());
        let after =
            db.user_tag_page(&TagFilter::parse("todo"), TagCursor::default());
        assert_eq!(
            after
                .entries
                .iter()
                .map(|t| t.to_string())
                .collect::<Vec<_>>(),
            ["status:todo", "status:todo_new"]
        );
    }

    #[test]
    fn type_entry_page_paginates_over_twenty_and_avoids_full_system_scan() {
        use crate::model::db::TypeMatch;

        let db = Db::with_samples().unwrap();
        db.create_type(&TagType::from("marker_a")).unwrap();
        db.create_type(&TagType::from("marker_b")).unwrap();
        for index in 0..25 {
            let tag = parse_tag(&format!("ind{index:02}:marker")).unwrap();
            assert!(db.create_tag(&tag).unwrap());
        }

        let filter = TagFilter::parse("marker");
        let p1 = db.type_entry_page(true, &filter, TagCursor::default());
        assert_eq!(p1.entries.len(), TAG_PAGE);
        assert_eq!(p1.entries[0].tag_type, TagType::from("marker_a"));
        assert_eq!(p1.entries[0].match_kind, TypeMatch::Direct);
        assert_eq!(p1.entries[1].tag_type, TagType::from("marker_b"));
        assert_eq!(p1.entries[1].match_kind, TypeMatch::Direct);
        assert!(p1.entries[2..]
            .iter()
            .all(|e| e.match_kind == TypeMatch::Indirect));
        assert!(p1.next.is_some());

        let p2 = db.type_entry_page(true, &filter, p1.next.unwrap());
        assert_eq!(p2.entries.len(), 7);
        assert!(p2
            .entries
            .iter()
            .all(|e| e.match_kind == TypeMatch::Indirect));
        assert_eq!(p2.next, None);

        let note_filter = TagFilter::parse("note");
        let tag_p1 = db.system_tag_page(&note_filter, TagCursor::default());
        assert_eq!(tag_p1.entries.len(), TAG_PAGE);
        assert!(tag_p1.next.is_some());

        db.reset_tag_query_count();
        let sys_p1 =
            db.type_entry_page(false, &note_filter, TagCursor::default());
        assert_eq!(db.tag_query_count(), 0);
        assert!(!sys_p1.entries.is_empty());
        assert!(sys_p1.next.is_some());

        let all_sys =
            every_page(|at| db.type_entry_page(false, &note_filter, at))
                .concat();
        let sys_names: Vec<String> =
            all_sys.iter().map(|e| e.tag_type.to_string()).collect();
        for expected in ["filename", "name", "parentdir", "path", "stem"] {
            assert!(
                sys_names.contains(&expected.to_string()),
                "missing {expected} in {sys_names:?}"
            );
        }
    }

    #[test]
    fn extra_system_attrs_searchable_without_duplicate_integer_scan() {
        let db = Db::with_samples().unwrap();
        let zero = TagFilter::parse("0");
        db.reset_tag_query_count();
        let page = db.system_tag_page(&zero, TagCursor::default());
        let zero_queries = db.tag_query_count();
        assert_eq!(page.entries.first(), Some(&parse_tag("rank:0").unwrap()));
        assert!(
            zero_queries <= 10,
            "page 1 numeric filter must avoid full scans: {zero_queries}"
        );

        let file = TagFilter::parse("file");
        db.reset_tag_query_count();
        let file_p1 = db.system_tag_page(&file, TagCursor::default());
        let p1_queries = db.tag_query_count();
        assert!(
            p1_queries <= 12,
            "string projection probes must avoid duplicate passes: {p1_queries}"
        );
        assert!(file_p1
            .entries
            .iter()
            .any(|t| t.to_string() == "item_kind:file"));
        assert!(file_p1
            .entries
            .iter()
            .any(|t| t.to_string() == "origin:file"));
    }

    #[test]
    fn plan_and_delete_library_tags_untags_items_and_removes_stored_defs() {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        assert!(files.len() >= 2);
        let q_two = id_query(&[files[0].id, files[1].id]);
        let q_one = id_query(&[files[0].id]);

        // Case 1: Volatile-only tag attached to 2 items.
        let vol = parse_tag("libtag:vol").unwrap();
        db.edit(
            &q_two,
            Some("libtag:vol"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        let sum1 = db.plan_delete_tags(&[vol.clone()]).unwrap();
        assert_eq!(sum1.affected_items, 2);
        assert_eq!(sum1.stored_tag_defs, 0);
        let res1 = db.delete_library_tags(&[vol.clone()]).unwrap();
        assert!(res1.untagged_items >= 2);
        assert_eq!(res1.deleted_defs, 0);
        assert!(db.items("libtag:vol").unwrap().is_empty());
        assert!(db
            .user_tag_page(
                &TagFilter::parse("libtag:vol"),
                TagCursor::default()
            )
            .entries
            .is_empty());

        // Case 2: Stored unused tag (create_tag).
        let stored_only = parse_tag("libtag:stored").unwrap();
        assert!(db.create_tag(&stored_only).unwrap());
        let sum2 = db.plan_delete_tags(&[stored_only.clone()]).unwrap();
        assert_eq!(sum2.affected_items, 0);
        assert_eq!(sum2.stored_tag_defs, 1);
        let res2 = db.delete_library_tags(&[stored_only.clone()]).unwrap();
        assert_eq!(res2.untagged_items, 0);
        assert_eq!(res2.deleted_defs, 1);
        assert!(db.find_tag_item(&stored_only).is_none());
        assert!(db
            .user_tag_page(
                &TagFilter::parse("libtag:stored"),
                TagCursor::default()
            )
            .entries
            .is_empty());

        // Case 3 & 4: Attached + Stored tag and shared item count dedup.
        let t_a = parse_tag("libtag:both_a").unwrap();
        let t_b = parse_tag("libtag:both_b").unwrap();
        assert!(db.create_tag(&t_a).unwrap());
        db.edit(
            &q_two,
            Some("libtag:both_a"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        db.edit(
            &q_one,
            Some("libtag:both_b"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        let sum3 = db
            .plan_delete_tags(&[t_a.clone(), t_b.clone(), t_a.clone()])
            .unwrap();
        assert_eq!(sum3.affected_items, 2);
        assert_eq!(sum3.stored_tag_defs, 1);
        let res3 = db.delete_library_tags(&[t_a.clone(), t_b.clone()]).unwrap();
        assert!(res3.untagged_items >= 3);
        assert_eq!(res3.deleted_defs, 1);
        assert!(db.items("libtag:*").unwrap().is_empty());
        assert!(db.find_tag_item(&t_a).is_none());

        // Case 5: Rejects system / wildcard tags.
        for bad in ["size:10", "name:foo", "tag:*"] {
            let tag = parse_tag(bad).unwrap();
            assert!(db.plan_delete_tags(&[tag.clone()]).is_err(), "{bad}");
            assert!(db.delete_library_tags(&[tag]).is_err(), "{bad}");
        }
    }

    #[test]
    fn plan_and_delete_library_types_untags_items_and_removes_tag_and_type_defs(
    ) {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        let q_two = id_query(&[files[0].id, files[1].id]);
        let q_one = id_query(&[files[0].id]);

        let kind = TagType::from("workkind");
        let attached_a = parse_tag("workkind:one").unwrap();
        let attached_b = parse_tag("workkind:two").unwrap();
        let unused_stored = parse_tag("workkind:three").unwrap();
        assert!(db.create_type(&kind).unwrap());
        assert!(db.create_tag(&unused_stored).unwrap());
        db.edit(
            &q_two,
            Some("workkind:one"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();
        db.edit(
            &q_one,
            Some("workkind:two"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();

        let summary = db.plan_delete_types(&[kind.clone()]).unwrap();
        assert_eq!(summary.affected_items, 2);
        assert_eq!(summary.stored_tag_defs, 1);
        assert_eq!(summary.stored_type_defs, 1);

        let result = db.delete_library_types(&[kind.clone()]).unwrap();
        assert!(result.untagged_items >= 2);
        assert_eq!(result.deleted_defs, 2);

        assert!(db.items("workkind:*").unwrap().is_empty());
        assert!(!db.knows_type(&kind));
        assert!(db.find_type_item(&kind).is_none());
        assert!(db.find_tag_item(&attached_a).is_none());
        assert!(db.find_tag_item(&attached_b).is_none());
        assert!(db.find_tag_item(&unused_stored).is_none());
        assert!(db
            .type_entry_page(
                true,
                &TagFilter::parse("workkind"),
                TagCursor::default()
            )
            .entries
            .is_empty());
        assert!(db
            .user_tag_page(&TagFilter::parse("workkind:"), TagCursor::default())
            .entries
            .is_empty());

        for bad in ["size", "name", "rank"] {
            let sys = TagType::from(bad);
            assert!(db.plan_delete_types(&[sys.clone()]).is_err(), "{bad}");
            assert!(db.delete_library_types(&[sys]).is_err(), "{bad}");
        }
    }

    #[test]
    fn untag_items_tags_removes_tags_from_selected_items_and_keeps_defs() {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        assert!(files.len() >= 2);
        let q_two = id_query(&[files[0].id, files[1].id]);

        let tag_a = parse_tag("parttag:alpha").unwrap();
        let tag_b = parse_tag("parttag:beta").unwrap();
        assert!(db.create_tag(&tag_a).unwrap());
        db.edit(
            &q_two,
            Some("parttag:alpha parttag:beta"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();

        assert_eq!(db.untag_items_tags(&[], &[tag_a.clone()]).unwrap(), 0);
        let removed = db
            .untag_items_tags(
                &[files[0].id],
                &[tag_a.clone(), tag_b.clone(), tag_a.clone()],
            )
            .unwrap();
        assert!(removed >= 1);
        assert_eq!(db.items("parttag:alpha").unwrap().len(), 1);
        assert_eq!(db.items("parttag:beta").unwrap().len(), 1);
        assert!(db.find_tag_item(&tag_a).is_some());

        let sys = parse_tag("size:10").unwrap();
        assert!(db.untag_items_tags(&[files[0].id], &[sys]).is_err());
    }

    #[test]
    fn untag_items_types_removes_type_tags_from_selected_items_and_keeps_defs()
    {
        let db = Db::with_samples().unwrap();
        let files = db.items("item_kind:file").unwrap();
        assert!(files.len() >= 2);
        let q_two = id_query(&[files[0].id, files[1].id]);

        let kind = TagType::from("partkind");
        let stored_tag = parse_tag("partkind:stored").unwrap();
        assert!(db.create_type(&kind).unwrap());
        assert!(db.create_tag(&stored_tag).unwrap());
        db.edit(
            &q_two,
            Some("partkind:one partkind:two"),
            QueryType::Tag,
            &mut Answer(true, 0),
        )
        .unwrap();

        assert_eq!(db.untag_items_types(&[], &[kind.clone()]).unwrap(), 0);
        let removed = db
            .untag_items_types(&[files[0].id], &[kind.clone(), kind.clone()])
            .unwrap();
        assert!(removed >= 1);
        assert_eq!(db.items("partkind:*").unwrap().len(), 1);
        assert!(db.knows_type(&kind));
        assert!(db.find_type_item(&kind).is_some());
        assert!(db.find_tag_item(&stored_tag).is_some());

        let sys = TagType::from("rank");
        assert!(db.untag_items_types(&[files[0].id], &[sys]).is_err());
    }
}

#[cfg(test)]
mod partial_type_tests {
    use crate::model::query::partial_type;

    #[test]
    fn text_without_a_label_names_only_a_type() {
        assert_eq!(partial_type("project"), Some("project"));
        assert_eq!(partial_type(" status: "), Some("status"));
        assert_eq!(partial_type(""), Some(""));
    }

    #[test]
    fn text_with_a_label_is_a_whole_operand() {
        assert_eq!(partial_type("project:selector"), None);
        assert_eq!(partial_type("size:>1MB"), None);
    }
}

#[cfg(test)]
mod definable_tag_tests {
    use crate::model::tags::{definable_tag, definable_type};

    #[test]
    fn a_new_lowercased_name_is_a_definable_type() {
        assert_eq!(definable_type(" Mood ").unwrap().to_string(), "mood");
        assert!(definable_type("work_log2").is_ok());
    }

    #[test]
    fn builtin_or_malformed_names_are_not_definable_types() {
        for text in ["", "size", "two words", "a:b", "a*", "9lives"] {
            assert!(definable_type(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_whole_editable_tag_is_definable() {
        let tag = definable_tag("project:beta").unwrap();
        assert_eq!(tag.to_string(), "project:beta");
        assert!(definable_tag("mtime:\"2026-11-14 17:41\"").is_ok());
    }

    #[test]
    fn partial_forbidden_or_pattern_tags_are_not_definable() {
        for text in ["project:", "project", "size:1MB", "project:a*", ""] {
            assert!(definable_tag(text).is_err(), "{text}");
        }
    }
}

fn temp_home(tag: &str) -> crate::test_support::TempHome {
    crate::test_support::TempHome::new(tag)
}

mod favorites_store_tests {
    use std::fs;
    use std::path::Path;

    use super::temp_home;
    use crate::model::favorites::{
        FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
        DEFAULT_PIN_SET_NAME, FAVORITES_FILE,
    };
    use crate::model::identicon::Identicon;
    use crate::model::query::STAR_QUERY;
    use crate::test_support::TempHome;

    const SAMPLE: &str = r#"home = "status:todo"

[[favorite]]
query = "project:selector"
name = "Selector"
icon = "folder-symbolic"
pin = 2

[[favorite]]
query = "extension:rs"
symbol = "♪"
pin = 1

[[favorite]]
query = "status:done"
"#;

    fn store_with(queries: &[&str]) -> (TempHome, FavoritesStore) {
        let dir = temp_home("fav");
        let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
        for query in queries {
            store.add(query, None).unwrap();
        }
        (dir, store)
    }

    fn file_names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .map(|name| name.into_string().unwrap())
            .collect()
    }

    #[test]
    fn loads_defaults_when_missing_and_roundtrips_toml_entries() {
        let dir = temp_home("fav-load");
        let store = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert!(store.is_home_empty());
        assert!(store.entries.is_empty());
        assert!(store.icons.is_empty());
        assert_eq!(store.pin_sets().len(), 1);
        assert_eq!(store.pin_sets()[0].name, DEFAULT_PIN_SET_NAME);
        assert_eq!(store.active_pin_set(), 0);
        assert!(!dir.join(FAVORITES_FILE).exists());

        fs::write(dir.join(FAVORITES_FILE), SAMPLE).unwrap();
        let store = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(store.home_query(), "status:todo");
        assert_eq!(store.entries.len(), 3);
        assert_eq!(store.entries[0].name.as_deref(), Some("Selector"));
        assert_eq!(store.query_symbol("extension:rs"), Some("♪"));
        let sel = store.icon_entry("project:selector").unwrap();
        assert_eq!(sel.icon.as_deref(), Some("folder-symbolic"));
        assert_eq!(store.icons.len(), 2);
        assert!(store.is_pinned("extension:rs"));
        assert!(store.is_pinned("project:selector"));
        assert!(!store.is_pinned("status:done"));
        assert_eq!(store.pinned_indices(), vec![1, 0]);
        assert_eq!(store.unpinned_indices(), vec![2]);

        store.save().unwrap();
        let saved = fs::read_to_string(dir.join(FAVORITES_FILE)).unwrap();
        assert!(saved.starts_with("home = \"status:todo\""), "{saved}");
        assert!(saved.contains("[[query_icon]]"), "{saved}");
        assert!(saved.contains("[[pin_set]]"), "{saved}");
        assert!(!saved.contains("name = \"\""), "{saved}");
        let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(again.entries, store.entries);
        assert_eq!(again.icons, store.icons);
        assert_eq!(again.pin_sets, store.pin_sets);
        assert_eq!(again.home, store.home);
        assert_eq!(file_names(&dir), [FAVORITES_FILE]);

        fs::write(dir.join(FAVORITES_FILE), "home = [").unwrap();
        assert!(FavoritesStore::load(dir.to_path_buf()).is_err());
    }

    #[test]
    fn home_empty_normalizes_star_query_and_validates_ttql() {
        let (dir, mut store) = store_with(&[]);
        assert_eq!(store.home_query(), STAR_QUERY);
        assert!(store.matches_home(STAR_QUERY));
        assert!(store.matches_home("  "));

        store.set_home(" project:selector ").unwrap();
        assert_eq!(store.home_query(), "project:selector");
        assert!(!store.is_home_empty());
        assert!(store.matches_home("project:selector"));
        assert!(!store.matches_home(STAR_QUERY));

        assert!(store.set_home("a:1 |").is_err());
        assert_eq!(store.home_query(), "project:selector");
        let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(again.home, "project:selector");

        store.set_home(STAR_QUERY).unwrap();
        assert!(store.is_home_empty());
        assert_eq!(store.home, "");
        store.set_home("project:selector").unwrap();
        store.set_home("").unwrap();
        assert!(store.is_home_empty());
        let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(again.home, "");
    }

    #[test]
    fn pin_unpin_reorder_and_remove_resequence_indices() {
        let queries = [
            "project:selector",
            "status:todo",
            "extension:rs",
            "status:done",
        ];
        let (dir, mut store) = store_with(&queries);
        assert_eq!(store.registration_index("extension:rs"), Some(2));
        assert!(store.add("project:selector", None).is_err());
        assert!(store.add("a:1 |", None).is_err());
        assert_eq!(store.entries.len(), 4);

        store.pin_at(2, None).unwrap();
        store.pin_at(0, Some(0)).unwrap();
        assert_eq!(store.pinned_indices(), vec![0, 2]);
        store.pin_at(2, Some(0)).unwrap();
        assert_eq!(store.pinned_indices(), vec![2, 0]);
        assert!(store.is_pinned("extension:rs"));
        assert!(store.is_pinned("project:selector"));
        assert_eq!(store.unpinned_indices(), vec![1, 3]);

        store.unpin(2).unwrap();
        assert_eq!(store.pinned_indices(), vec![0]);
        assert!(store.is_pinned("project:selector"));
        assert!(!store.is_pinned("extension:rs"));

        assert_eq!(store.add("album:holiday", Some(0)).unwrap(), 4);
        assert_eq!(store.pinned_indices(), vec![4, 0]);
        store.remove(0).unwrap();
        assert_eq!(store.pinned_indices(), vec![3]);
        assert_eq!(store.registration_index("album:holiday"), Some(3));
        assert!(store.is_pinned("album:holiday"));
        assert!(!store.is_pinned("status:todo"));
        assert!(store.is_registered("status:todo"));

        assert_eq!(store.toggle_current("status:todo").unwrap(), None);
        assert!(!store.is_registered("status:todo"));
        assert_eq!(store.toggle_current(" status:todo ").unwrap(), Some(3));
        assert!(store.remove(99).is_err());
        assert!(store.pin_at(99, None).is_err());
        assert!(store.unpin(99).is_err());

        let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(again.entries, store.entries);
        assert_eq!(again.pin_sets, store.pin_sets);
    }

    #[test]
    fn pin_sets_name_sequentially_and_clamp_step_without_wrap() {
        let (dir, mut store) = store_with(&[]);
        assert_eq!(store.next_pin_set_name(), "ピン留め2");
        assert_eq!(store.create_pin_set().unwrap(), 1);
        assert_eq!(store.active_pin_set(), 1);
        assert_eq!(store.pin_sets()[1].name, "ピン留め2");
        assert_eq!(store.create_pin_set().unwrap(), 2);
        assert_eq!(store.active_pin_set(), 2);
        assert_eq!(store.pin_sets()[2].name, "ピン留め3");

        store.rename_pin_set(0, "仕事").unwrap();
        assert_eq!(store.next_pin_set_name(), "ピン留め4");
        assert_eq!(store.delete_pin_set(1).unwrap(), 1);
        assert_eq!(store.next_pin_set_name(), "ピン留め2");

        assert_eq!(store.step_pin_set(1), None);
        assert_eq!(store.step_pin_set(0), None);
        assert_eq!(store.step_pin_set(-1), Some(0));
        assert_eq!(store.step_pin_set(-1), None);
        assert_eq!(store.step_pin_set(1), Some(1));

        assert!(store.select_pin_set(99).is_err());
        assert_eq!(store.clamp_active_pin_set(99), 1);

        let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded.pin_sets, store.pin_sets);
    }

    #[test]
    fn pin_sets_allow_overlap_filter_favorites_and_preserve_on_delete() {
        let (_, mut store) = store_with(&["a:1", "b:2", "c:3", "d:4"]);
        assert_eq!(store.create_pin_set().unwrap(), 1);
        store.select_pin_set(0).unwrap();
        store.pin_at(0, None).unwrap();
        store.pin_at(1, None).unwrap();
        store.select_pin_set(1).unwrap();
        store.pin_at(0, None).unwrap();
        store.pin_at(2, None).unwrap();

        store.select_pin_set(0).unwrap();
        assert_eq!(store.pinned_indices(), vec![0, 1]);
        assert_eq!(store.unpinned_indices(), vec![2, 3]);
        assert!(store.is_pinned("a:1") && !store.is_pinned("c:3"));

        store.select_pin_set(1).unwrap();
        assert_eq!(store.pinned_indices(), vec![0, 2]);
        assert_eq!(store.unpinned_indices(), vec![1, 3]);
        assert!(store.is_pinned("a:1") && store.is_pinned("c:3"));
        assert!(!store.is_pinned("b:2"));

        store.unpin(0).unwrap();
        assert_eq!(store.pinned_indices(), vec![2]);
        store.select_pin_set(0).unwrap();
        assert_eq!(store.pinned_indices(), vec![0, 1]);

        store.select_pin_set(1).unwrap();
        store.pin_at(0, Some(0)).unwrap();
        store.remove(0).unwrap();
        assert_eq!(store.pinned_indices(), vec![1]);
        store.select_pin_set(0).unwrap();
        assert_eq!(store.pinned_indices(), vec![0]);

        assert_eq!(store.create_pin_set().unwrap(), 2);
        store.select_pin_set(1).unwrap();
        assert_eq!(store.delete_pin_set(0).unwrap(), 0);
        assert_eq!(store.delete_pin_set(1).unwrap(), 0);
        assert_eq!(store.entries.len(), 3);
        assert!(store.delete_pin_set(0).is_err());
    }

    #[test]
    fn pin_set_icons_rename_validation_and_toml_sanitization() {
        let dir = temp_home("pin-set-sanitize");
        let raw = r#"
[[favorite]]
query = "status:todo"

[[favorite]]
query = "status:done"

[[pin_set]]
name = "  "
icon = "folder-symbolic"
queries = [" status:done ", "ghost:1", "status:done"]

[[pin_set]]
name = "作業"
symbol = "🔥"
queries = ["status:todo"]
"#;
        fs::write(dir.join(FAVORITES_FILE), raw).unwrap();
        let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(store.pin_sets().len(), 2);
        assert_eq!(store.pin_sets()[0].name, DEFAULT_PIN_SET_NAME);
        assert_eq!(store.pin_sets()[0].queries, ["status:done"]);
        assert_eq!(store.pin_sets()[1].name, "作業");

        let has_folder = |name: &str| name == "folder-symbolic";
        assert_eq!(
            store.resolve_pin_set_icon(0, has_folder),
            PinSetIcon::Theme("folder-symbolic".into())
        );
        assert_eq!(
            store.resolve_pin_set_icon(0, |_| false),
            PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.into())
        );
        assert_eq!(
            store.resolve_pin_set_icon(1, has_folder),
            PinSetIcon::Symbol("🔥".into())
        );

        store.rename_pin_set(0, "  メイン  ").unwrap();
        assert_eq!(store.pin_sets()[0].name, "メイン");
        assert!(store.rename_pin_set(0, "   ").is_err());
        assert!(store.rename_pin_set(9, "x").is_err());

        store.set_pin_set_symbol(0, " 👨‍👩‍👧x").unwrap();
        assert_eq!(store.pin_set_symbol(0), Some("👨‍👩‍👧"));
        assert_eq!(store.pin_sets()[0].icon, None);
        assert!(store.set_pin_set_symbol(0, "   ").is_err());

        store.clear_pin_set_icon(0).unwrap();
        assert_eq!(
            store.resolve_pin_set_icon(0, has_folder),
            PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.into())
        );
        assert!(store.set_pin_set_theme_icon(9, "folder-symbolic").is_err());
        assert!(store.clear_pin_set_icon(9).is_err());

        let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded.pin_sets, store.pin_sets);
    }

    #[test]
    fn icon_resolution_prefers_theme_then_symbol_then_auto() {
        let (dir, mut store) = store_with(&["project:selector", "status:todo"]);
        let has_icon = |name: &str| name == "folder-symbolic";
        let auto_sel =
            FavoriteIcon::Auto(Identicon::for_query("project:selector"));
        let auto_todo = FavoriteIcon::Auto(Identicon::for_query("status:todo"));
        let auto_other =
            FavoriteIcon::Auto(Identicon::for_query("extension:rs"));
        assert_eq!(store.resolve_icon(0, has_icon), auto_sel);
        assert_eq!(
            store.resolve_query_icon("project:selector", has_icon),
            auto_sel
        );
        assert_eq!(
            store.resolve_query_icon("extension:rs", has_icon),
            auto_other
        );

        store.set_query_symbol("project:selector", "♪").unwrap();
        let symbol = FavoriteIcon::Symbol("♪".to_string());
        assert_eq!(store.resolve_icon(0, has_icon), symbol);
        assert_eq!(
            store.resolve_query_icon("project:selector", has_icon),
            symbol
        );

        store.set_query_symbol("extension:rs", "★").unwrap();
        let star = FavoriteIcon::Symbol("★".to_string());
        assert_eq!(store.resolve_query_icon("extension:rs", has_icon), star);
        let added = store.add("extension:rs", None).unwrap();
        assert_eq!(store.resolve_icon(added, has_icon), star);
        store.remove(added).unwrap();
        assert_eq!(store.resolve_query_icon("extension:rs", has_icon), star);
        let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded.resolve_query_icon("extension:rs", has_icon), star);

        store
            .set_query_theme_icon("project:selector", "folder-symbolic")
            .unwrap();
        let theme = FavoriteIcon::Theme("folder-symbolic".to_string());
        assert_eq!(store.resolve_icon(0, has_icon), theme);
        assert_eq!(
            store.resolve_query_icon("project:selector", has_icon),
            theme
        );
        assert_eq!(store.query_symbol("project:selector"), None);

        store
            .set_query_theme_icon("status:todo", "missing-symbolic")
            .unwrap();
        assert_eq!(store.resolve_icon(1, has_icon), auto_todo);

        store.clear_query_icon("project:selector").unwrap();
        assert_eq!(store.resolve_icon(0, has_icon), auto_sel);
        assert!(store.icon_entry("project:selector").is_none());

        store.set_name(0, " 写真 ").unwrap();
        assert_eq!(store.entries[0].name.as_deref(), Some("写真"));
        store.set_name(0, "  ").unwrap();
        assert_eq!(store.entries[0].name, None);
        assert!(store.set_name(9, "x").is_err());

        let again = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(again.entries, store.entries);
        assert_eq!(again.icons, store.icons);
    }

    #[test]
    fn symbol_takes_first_grapheme_and_clears_theme_icon() {
        let (_dir, mut store) = store_with(&["project:selector"]);
        let q = "project:selector";
        store.set_query_theme_icon(q, "folder-symbolic").unwrap();
        store.set_query_symbol(q, "👨‍👩‍👧x").unwrap();
        assert_eq!(store.query_symbol(q), Some("👨‍👩‍👧"));
        assert_eq!(store.icon_entry(q).unwrap().icon, None);

        store.set_query_symbol(q, " か\u{3099}き").unwrap();
        assert_eq!(store.query_symbol(q), Some("か\u{3099}"));
        store.set_query_symbol(q, "3").unwrap();
        assert_eq!(store.query_symbol(q), Some("3"));

        assert!(store.set_query_symbol(q, "   ").is_err());
        assert_eq!(store.query_symbol(q), Some("3"));
        assert!(store.set_query_symbol("a:1 |", "★").is_err());
        assert!(store
            .set_query_theme_icon("a:1 |", "folder-symbolic")
            .is_err());
    }

    #[test]
    fn set_query_symbol_keeps_single_emoji_grapheme_intact() {
        let (dir, mut store) = store_with(&["project:selector"]);
        let q = "project:selector";
        let has_icon = |_: &str| true;
        let cases = [
            ("🚀", "🚀"),
            ("❤️", "❤️"),
            ("🇯🇵", "🇯🇵"),
            ("👩‍💻", "👩‍💻"),
            ("🚀🔥", "🚀"),
        ];
        for (raw, expected) in cases {
            store.set_query_symbol(q, raw).unwrap();
            assert_eq!(store.query_symbol(q), Some(expected));
            assert_eq!(
                store.resolve_query_icon(q, has_icon),
                FavoriteIcon::Symbol(expected.to_string())
            );
        }
        let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded.query_symbol(q), Some("🚀"));
    }

    #[test]
    fn save_failure_rolls_back_in_memory_changes() {
        let dir = temp_home("fav-rollback");
        let mut guarded = FavoritesStore::load(dir.to_path_buf()).unwrap();
        guarded.set_home("status:todo").unwrap();
        guarded.add("project:selector", Some(0)).unwrap();
        guarded.set_name(0, "Sel").unwrap();
        guarded
            .set_query_theme_icon("project:selector", "folder-symbolic")
            .unwrap();
        guarded.create_pin_set().unwrap();
        guarded.select_pin_set(0).unwrap();
        let snap_home = guarded.home.clone();
        let snap_entries = guarded.entries.clone();
        let snap_icons = guarded.icons.clone();
        let snap_sets = guarded.pin_sets.clone();
        let snap_active = guarded.active_pin_set();

        let bad_path = dir.join(FAVORITES_FILE);
        fs::remove_file(&bad_path).unwrap();
        fs::create_dir(&bad_path).unwrap();

        assert!(guarded.set_home("extension:rs").is_err());
        assert_eq!(guarded.home, snap_home);
        assert!(guarded.add("extension:rs", None).is_err());
        assert_eq!(guarded.entries, snap_entries);
        assert!(guarded.remove(0).is_err());
        assert_eq!(guarded.entries, snap_entries);
        assert!(guarded.unpin(0).is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert!(guarded.set_name(0, "Changed").is_err());
        assert_eq!(guarded.entries, snap_entries);
        assert!(guarded.set_query_symbol("project:selector", "★").is_err());
        assert_eq!(guarded.icons, snap_icons);
        assert!(guarded
            .set_query_theme_icon("extension:rs", "folder-symbolic")
            .is_err());
        assert_eq!(guarded.icons, snap_icons);
        assert!(guarded.clear_query_icon("project:selector").is_err());
        assert_eq!(guarded.icons, snap_icons);
        assert!(guarded.pin_at(0, Some(0)).is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert!(guarded.create_pin_set().is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert_eq!(guarded.active_pin_set(), snap_active);
        assert!(guarded.rename_pin_set(0, "Renamed").is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert!(guarded.delete_pin_set(1).is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert!(guarded
            .set_pin_set_theme_icon(0, "folder-symbolic")
            .is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert!(guarded.set_pin_set_symbol(0, "★").is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        assert!(guarded.clear_pin_set_icon(0).is_err());
        assert_eq!(guarded.pin_sets, snap_sets);
        fs::remove_dir(&bad_path).unwrap();
    }
}

mod history_store_tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::temp_home;
    use crate::model::history::{HistoryStore, HISTORY_FILE};
    use crate::model::query::{QueryBar, STAR_QUERY};

    fn numbered(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("name:q{i:02}")).collect()
    }

    fn write_lines(dir: &Path, lines: &[String]) {
        let text: String =
            lines.iter().map(|line| line.clone() + "\n").collect();
        fs::write(dir.join(HISTORY_FILE), text).unwrap();
    }

    fn saved(dir: &Path) -> String {
        fs::read_to_string(dir.join(HISTORY_FILE)).unwrap()
    }

    #[test]
    fn startup_reads_tail_and_pages_older_entries_on_demand() {
        let dir = temp_home("hist-tail");
        let lines = numbered(50);
        write_lines(&dir, &lines);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(store.entries(), &lines[40..]);
        assert!(store.has_older());
        assert_eq!(store.from_newest(0), Some(lines[49].as_str()));

        store.ensure_loaded(16).unwrap();
        assert_eq!(store.entries(), &lines[34..]);
        store.ensure_loaded(10).unwrap();
        assert_eq!(store.entries(), &lines[34..]);
        store.ensure_loaded(100).unwrap();
        assert_eq!(store.entries(), &lines[..]);
        assert!(!store.has_older());
        store.ensure_loaded(200).unwrap();
        assert_eq!(store.from_newest(49), Some(lines[0].as_str()));
        assert_eq!(store.from_newest(50), None);

        let long: Vec<String> = (0..5)
            .map(|i| format!("name:{}", i.to_string().repeat(3000)))
            .collect();
        write_lines(&dir, &long);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        assert_eq!(store.entries(), &long[3..]);
        store.ensure_loaded(4).unwrap();
        assert_eq!(store.entries(), &long[1..]);

        let none = temp_home("hist-none");
        let store = HistoryStore::open_tail(none.to_path_buf(), 10).unwrap();
        assert!(store.entries().is_empty());
        assert!(!store.has_older());
        assert!(!none.join(HISTORY_FILE).exists());
    }

    #[test]
    fn commit_skips_consecutive_duplicate_and_appends() {
        let dir = temp_home("hist-append");
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(store.append("a:1").unwrap(), 0);
        assert_eq!(store.append("b:2").unwrap(), 1);
        assert_eq!(store.append("b:2").unwrap(), 1);
        assert_eq!(store.append("c:3").unwrap(), 2);
        assert_eq!(store.append("a:1").unwrap(), 2);
        assert_eq!(store.entries(), ["b:2", "c:3", "a:1"]);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3\na:1\n");

        let mut tail = HistoryStore::open_tail(dir.to_path_buf(), 1).unwrap();
        assert_eq!(tail.entries(), ["a:1"]);
        assert_eq!(tail.append("d:4").unwrap(), 1);
        assert_eq!(tail.entries(), ["a:1", "d:4"]);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3\na:1\nd:4\n");
        tail.ensure_loaded(10).unwrap();
        assert_eq!(tail.entries(), ["b:2", "c:3", "a:1", "d:4"]);
        assert!(!tail.has_older());

        fs::write(dir.join(HISTORY_FILE), "a:1\nb:2").unwrap();
        let mut open = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(open.entries(), ["a:1", "b:2"]);
        assert_eq!(open.append("c:3").unwrap(), 2);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3\n");

        let mut memory = HistoryStore::in_memory("x:1");
        assert_eq!(memory.append("y:2").unwrap(), 1);
        assert_eq!(memory.entries(), ["x:1", "y:2"]);
    }

    #[test]
    fn open_tail_handles_read_only_file_and_sanitizes_newlines() {
        let dir = temp_home("hist-ro");
        let path = dir.join(HISTORY_FILE);
        fs::write(&path, "a:1\nb:2").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();

        let store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        assert_eq!(store.entries(), ["a:1", "b:2"]);
        assert_eq!(saved(&dir), "a:1\nb:2");

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 10).unwrap();
        let pos = store.append("c:3\r\n| d:4").unwrap();
        assert_eq!(pos, 2);
        assert_eq!(store.entries(), ["a:1", "b:2", "c:3 | d:4"]);
        assert_eq!(saved(&dir), "a:1\nb:2\nc:3 | d:4\n");
        assert_eq!(store.append("c:3\n| d:4").unwrap(), pos);
    }

    fn to_strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn open_tail_and_ensure_loaded_skip_older_duplicates_and_set_has_older() {
        let dir = temp_home("hist-dedup");
        write_lines(&dir, &to_strings(&["a:1", "b:2", "a:1", "c:3"]));
        let store = HistoryStore::open_tail(dir.to_path_buf(), 3).unwrap();
        assert_eq!(store.entries(), ["b:2", "a:1", "c:3"]);
        assert!(!store.has_older());

        write_lines(&dir, &to_strings(&["x:0", "a:1", "b:2", "a:1", "c:3"]));
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 3).unwrap();
        assert_eq!(store.entries(), ["b:2", "a:1", "c:3"]);
        assert!(store.has_older());
        store.ensure_loaded(4).unwrap();
        assert_eq!(store.entries(), ["x:0", "b:2", "a:1", "c:3"]);
        assert!(!store.has_older());

        write_lines(&dir, &to_strings(&["x:0", "a:1", "b:2"]));
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        assert_eq!(store.entries(), ["a:1", "b:2"]);
        assert!(store.has_older());
        assert_eq!(store.append("x:0").unwrap(), 2);
        assert_eq!(store.entries(), ["a:1", "b:2", "x:0"]);
        store.ensure_loaded(3).unwrap();
        assert_eq!(store.entries(), ["a:1", "b:2", "x:0"]);
        assert!(!store.has_older());

        let long = |ch: char| format!("name:{}", ch.to_string().repeat(3000));
        let (l0, l1, l2) = (long('a'), long('b'), long('c'));
        let lines = vec![l0.clone(), l1.clone(), l0.clone(), l2.clone()];
        write_lines(&dir, &lines);
        let mut store = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        assert_eq!(store.entries(), &[l0.clone(), l2.clone()]);
        assert!(store.has_older());
        store.ensure_loaded(3).unwrap();
        assert_eq!(store.entries(), &[l1, l0, l2]);
        assert!(!store.has_older());
    }

    #[test]
    fn query_bar_slice_tracks_newest_first_selection_and_scroll() {
        let single = QueryBar::new(STAR_QUERY);
        assert!(!single.history_slice().has_older);

        let dir = temp_home("hist-slice");
        write_lines(&dir, &numbered(25));
        let history = HistoryStore::open_tail(dir.to_path_buf(), 32).unwrap();
        let mut bar = QueryBar::with_history(history, "").unwrap();
        assert_eq!(bar.committed, STAR_QUERY);
        let slice = bar.history_slice();
        assert_eq!((slice.base_age, slice.scroll_age), (0, 0));
        assert_eq!(slice.total_loaded, 26);
        assert_eq!(slice.entries.len(), 26);
        assert!(!slice.has_older);
        assert_eq!(slice.entries[0].query, STAR_QUERY);
        assert!(slice.entries[0].current);
        assert_eq!(slice.entries[1].query, "name:q24");
        assert_eq!(slice.entries[25].query, "name:q00");

        assert!(bar.select_history(3).unwrap());
        assert_eq!(bar.committed, "name:q22");
        let slice = bar.history_slice();
        assert_eq!(slice.scroll_age, 0);
        assert!(!slice.entries[0].current);
        assert!(slice.entries[3].current);
        assert_eq!(slice.entries[3].query, "name:q22");
        assert!(!bar.select_history(99).unwrap());
        assert_eq!(bar.committed, "name:q22");

        bar.scroll_history(2, 5).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 2);
        bar.scroll_history(30, 5).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 21);
        let tail = bar.history_slice();
        assert!(!tail.has_older);
        let oldest = tail.entries.last().unwrap();
        assert_eq!((oldest.age, oldest.query.as_str()), (25, "name:q00"));
        bar.scroll_history(-30, 5).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 0);

        assert!(bar.submit("name:q99").unwrap());
        let slice = bar.history_slice();
        assert_eq!(slice.scroll_age, 0);
        assert_eq!(slice.entries[0].query, "name:q99");
        assert!(slice.entries[0].current);
        assert_eq!(slice.entries[1].query, STAR_QUERY);
        assert!(saved(&dir).ends_with("*:*\nname:q99\n"));

        bar.set_draft("name:q");
        let slice = bar.history_slice();
        assert_eq!(slice.entries[0].text, "name:q");
        assert_eq!(slice.entries[0].query, "name:q99");
        assert_eq!(bar.committed, "name:q99");

        let small = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        let mut bar = QueryBar::with_history(small, "name:q05").unwrap();
        assert_eq!(bar.committed, "name:q05");
        let partial = bar.history_slice();
        assert_eq!(partial.total_loaded, 19);
        assert!(partial.has_older);
        bar.scroll_history(21, 5).unwrap();
        let almost = bar.history_slice();
        assert_eq!((almost.scroll_age, almost.total_loaded), (21, 26));
        assert!(almost.has_older);
        assert!(bar.select_history(26).unwrap());
        assert_eq!(bar.committed, "name:q00");
        let full = bar.history_slice();
        assert!(!full.has_older);
        let oldest = full.entries.last().unwrap();
        assert_eq!((oldest.age, oldest.query.as_str()), (26, "name:q00"));
        assert!(!bar.select_history(27).unwrap());

        let memory = HistoryStore::in_memory(STAR_QUERY);
        assert!(QueryBar::with_history(memory, "a:1 |").is_err());
    }

    #[test]
    fn scroll_history_clamps_base_when_visible_rows_expand() {
        let mut bar = QueryBar::new("q:00");
        for i in 1..20 {
            assert!(bar.submit(&format!("q:{i:02}")).unwrap());
        }
        bar.scroll_history(17, 3).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 17);
        bar.scroll_history(-1, 13).unwrap();
        assert_eq!(bar.history_slice().scroll_age, 6);

        let dir = temp_home("hist-expand-scroll");
        write_lines(&dir, &numbered(25));
        let history = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
        let mut disk = QueryBar::with_history(history, "name:q25").unwrap();
        disk.scroll_history(16, 3).unwrap();
        assert_eq!(disk.history_slice().scroll_age, 16);
        assert_eq!(disk.history_slice().total_loaded, 19);
        disk.scroll_history(1, 13).unwrap();
        let slice = disk.history_slice();
        assert_eq!(slice.scroll_age, 7);
        assert_eq!(slice.total_loaded, 20);
    }
}

mod pane_layout_tests {
    use crate::model::pane_layout::{
        allocate_for_focus, allocate_rows, allocate_with_split, clamp_scroll,
        drag_directions, drag_split, reveal_offset, separator_peaks,
        DragDirections, PaneAllocation, PaneArea, PaneDemand, PaneSplit,
        PeakInput, PeakState, SplitHandle,
    };

    #[test]
    fn reveal_offset_scrolls_only_as_far_as_needed() {
        assert_eq!(reveal_offset(4, 3, 5), 4);
        assert_eq!(reveal_offset(4, 3, 6), 4);
        assert_eq!(reveal_offset(4, 3, 2), 2);
        assert_eq!(reveal_offset(0, 3, 7), 5);
        assert_eq!(reveal_offset(0, 0, 7), 0);
    }

    fn demand(pinned: usize, fav: usize, history: usize) -> PaneDemand {
        PaneDemand {
            pinned,
            fav,
            history,
        }
    }

    fn alloc(
        pinned_rows: usize,
        fav_rows: usize,
        history_rows: usize,
    ) -> PaneAllocation {
        PaneAllocation {
            pinned_rows,
            fav_rows,
            history_rows,
        }
    }

    #[test]
    fn default_allocation_gives_extra_space_to_history_and_shrinks_by_priority()
    {
        assert_eq!(allocate_rows(40, demand(5, 10, 20)), alloc(5, 10, 25));
        assert_eq!(allocate_rows(30, demand(5, 10, 20)), alloc(5, 10, 15));
        assert_eq!(allocate_rows(29, demand(5, 10, 20)), alloc(5, 10, 14));
        assert_eq!(allocate_rows(20, demand(6, 10, 20)), alloc(6, 10, 4));
        assert_eq!(allocate_rows(19, demand(6, 10, 20)), alloc(6, 10, 3));
        assert_eq!(allocate_rows(20, demand(0, 10, 20)), alloc(0, 10, 10));
        assert_eq!(allocate_rows(40, demand(0, 3, 20)), alloc(0, 3, 37));
        assert_eq!(allocate_rows(40, demand(0, 0, 20)), alloc(0, 1, 39));
        assert_eq!(allocate_rows(15, demand(6, 10, 20)), alloc(6, 6, 3));
        assert_eq!(allocate_rows(10, demand(8, 5, 20)), alloc(6, 1, 3));
        assert_eq!(allocate_rows(10, demand(3, 5, 20)), alloc(3, 4, 3));
        assert_eq!(allocate_rows(10, demand(8, 5, 2)), alloc(7, 1, 2));
        assert_eq!(allocate_rows(3, demand(8, 5, 20)), alloc(1, 1, 1));
        assert_eq!(allocate_rows(0, demand(8, 5, 20)), alloc(0, 1, 1));
    }

    #[test]
    fn custom_split_respects_targets_and_clamps_on_small_budget_or_demand() {
        let needs = demand(8, 8, 12);
        assert!(!PaneSplit::default().is_custom());
        assert_eq!(
            allocate_with_split(20, needs, PaneSplit::default()),
            allocate_rows(20, needs)
        );

        let split = PaneSplit {
            pinned_rows: Some(4),
            fav_rows: Some(6),
        };
        assert!(split.is_custom());
        assert_eq!(allocate_with_split(20, needs, split), alloc(4, 6, 10));
        assert_eq!(allocate_with_split(8, needs, split), alloc(4, 3, 1));
        assert_eq!(allocate_with_split(4, needs, split), alloc(2, 1, 1));
        assert_eq!(
            allocate_with_split(12, demand(0, 8, 12), split),
            alloc(0, 6, 6)
        );
        assert_eq!(
            allocate_with_split(12, demand(8, 2, 12), split),
            alloc(4, 2, 6)
        );
    }

    #[test]
    fn drag_split_moves_middle_and_bottom_boundaries_within_bounds() {
        let needs = demand(8, 5, 12);
        let start = alloc(4, 3, 8);

        let mid_down = drag_split(start, 15, needs, SplitHandle::Middle, 2);
        assert_eq!(allocate_with_split(15, needs, mid_down), alloc(6, 1, 8));

        let mid_push = drag_split(start, 15, needs, SplitHandle::Middle, 4);
        assert_eq!(allocate_with_split(15, needs, mid_push), alloc(8, 1, 6));

        let mid_up = drag_split(start, 15, needs, SplitHandle::Middle, -3);
        assert_eq!(allocate_with_split(15, needs, mid_up), alloc(1, 5, 9));

        let empty_pin = alloc(0, 5, 10);
        let mid_noop =
            drag_split(empty_pin, 15, demand(0, 8, 12), SplitHandle::Middle, 2);
        assert_eq!(
            allocate_with_split(15, demand(0, 8, 12), mid_noop),
            empty_pin
        );

        let bot_down = drag_split(start, 15, needs, SplitHandle::Bottom, 5);
        assert_eq!(allocate_with_split(15, needs, bot_down), alloc(4, 5, 6));

        let bot_up = drag_split(start, 15, needs, SplitHandle::Bottom, -2);
        assert_eq!(allocate_with_split(15, needs, bot_up), alloc(4, 1, 10));

        let bot_push = drag_split(start, 15, needs, SplitHandle::Bottom, -4);
        assert_eq!(allocate_with_split(15, needs, bot_push), alloc(2, 1, 12));
    }

    fn dirs(up: bool, down: bool) -> DragDirections {
        DragDirections { up, down }
    }

    #[test]
    fn drag_directions_reports_movable_vertical_sides() {
        let needs = demand(8, 5, 12);
        let mid_both =
            drag_directions(alloc(4, 3, 8), 15, needs, SplitHandle::Middle);
        assert_eq!(mid_both, dirs(true, true));
        let mid_down =
            drag_directions(alloc(1, 6, 8), 15, needs, SplitHandle::Middle);
        assert_eq!(mid_down, dirs(false, true));
        let mid_up =
            drag_directions(alloc(8, 1, 6), 15, needs, SplitHandle::Middle);
        assert_eq!(mid_up, dirs(true, false));
        let mid_empty = drag_directions(
            alloc(0, 5, 10),
            15,
            demand(0, 8, 12),
            SplitHandle::Middle,
        );
        assert_eq!(mid_empty, dirs(false, false));
        let mid_one = drag_directions(
            alloc(1, 5, 9),
            15,
            demand(1, 8, 12),
            SplitHandle::Middle,
        );
        assert_eq!(mid_one, dirs(false, false));
        let mid_tiny = drag_directions(
            alloc(0, 1, 1),
            2,
            demand(3, 5, 10),
            SplitHandle::Middle,
        );
        assert_eq!(mid_tiny, dirs(false, false));

        let bot_both =
            drag_directions(alloc(4, 3, 8), 15, needs, SplitHandle::Bottom);
        assert_eq!(bot_both, dirs(true, true));
        let bot_up_fav =
            drag_directions(alloc(4, 5, 6), 15, needs, SplitHandle::Bottom);
        assert_eq!(bot_up_fav, dirs(true, false));
        let bot_up_hist =
            drag_directions(alloc(4, 3, 1), 8, needs, SplitHandle::Bottom);
        assert_eq!(bot_up_hist, dirs(true, false));
        let bot_down =
            drag_directions(alloc(1, 1, 13), 15, needs, SplitHandle::Bottom);
        assert_eq!(bot_down, dirs(false, true));
        let bot_push_pin = drag_directions(
            alloc(3, 1, 6),
            10,
            demand(3, 5, 10),
            SplitHandle::Bottom,
        );
        assert_eq!(bot_push_pin, dirs(true, true));
        let bot_fixed = drag_directions(
            alloc(0, 1, 9),
            10,
            demand(0, 1, 12),
            SplitHandle::Bottom,
        );
        assert_eq!(bot_fixed, dirs(false, false));
    }

    #[test]
    fn focus_allocation_expands_from_split_up_to_demand() {
        let split = PaneSplit {
            pinned_rows: Some(4),
            fav_rows: Some(5),
        };
        let needs = demand(15, 20, 20);
        let base = allocate_with_split(15, needs, split);
        assert_eq!(base, alloc(4, 5, 6));
        assert_eq!(allocate_for_focus(15, needs, split, None), base);

        let pin = allocate_for_focus(15, needs, split, Some(PaneArea::Pinned));
        assert_eq!(pin, alloc(13, 1, 1));

        let fav =
            allocate_for_focus(15, needs, split, Some(PaneArea::Favorites));
        assert_eq!(fav, alloc(1, 13, 1));

        let hist =
            allocate_for_focus(15, needs, split, Some(PaneArea::History));
        assert_eq!(hist, alloc(1, 1, 13));

        let fits = demand(2, 3, 4);
        let fits_base = allocate_rows(20, fits);
        for area in [PaneArea::Pinned, PaneArea::Favorites, PaneArea::History] {
            let next =
                allocate_for_focus(20, fits, PaneSplit::default(), Some(area));
            assert_eq!(next, fits_base);
        }

        let no_pin = demand(0, 8, 12);
        let no_pin_base = allocate_rows(10, no_pin);
        let pinned_try = allocate_for_focus(
            10,
            no_pin,
            PaneSplit::default(),
            Some(PaneArea::Pinned),
        );
        assert_eq!(pinned_try, no_pin_base);
        assert_eq!(pinned_try.pinned_rows, 0);
    }

    #[test]
    fn separator_peaks_reflect_hidden_rows_including_history() {
        let none = PeakInput {
            pinned_offset: 0,
            pinned_shown: 3,
            pinned_total: 3,
            fav_offset: 0,
            fav_shown: 5,
            fav_total: 5,
            history_scroll: 0,
            history_shown: 4,
            history_total: 4,
            history_has_older: false,
        };
        assert_eq!(separator_peaks(none), PeakState::default());

        let mid = PeakInput {
            pinned_offset: 0,
            pinned_shown: 3,
            pinned_total: 6,
            fav_offset: 2,
            fav_shown: 5,
            fav_total: 10,
            history_scroll: 1,
            history_shown: 4,
            history_total: 10,
            history_has_older: false,
        };
        let expected = PeakState {
            pinned_above: false,
            pinned_below: true,
            fav_above: true,
            fav_below: true,
            history_above: true,
            history_below: true,
        };
        assert_eq!(separator_peaks(mid), expected);

        let disk = PeakInput {
            pinned_offset: 3,
            pinned_shown: 3,
            pinned_total: 6,
            fav_offset: 5,
            fav_shown: 5,
            fav_total: 10,
            history_scroll: 6,
            history_shown: 4,
            history_total: 10,
            history_has_older: true,
        };
        let peaks = separator_peaks(disk);
        assert!(peaks.pinned_above && !peaks.pinned_below);
        assert!(peaks.fav_above && !peaks.fav_below);
        assert!(peaks.history_above && peaks.history_below);

        let at_end = PeakInput {
            history_has_older: false,
            ..disk
        };
        assert!(!separator_peaks(at_end).history_below);

        assert_eq!(clamp_scroll(9, 3, 6), 3);
        assert_eq!(clamp_scroll(2, 3, 6), 2);
        assert_eq!(clamp_scroll(4, 5, 3), 0);
    }
}

mod ui_prefs_tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use crate::model::pane_layout::PaneSplit;
    use crate::model::preview::{FocusPreviewMode, PreviewKind};
    use crate::model::ui_prefs::{
        focus_preview_enabled_in, ClickMode, ClickModePrefs, UiPrefsStore,
        UI_PREFS_FILE,
    };
    use crate::test_support::TempHome;

    #[test]
    fn loads_defaults_when_missing_and_roundtrips_split_and_headers() {
        let dir = TempHome::new("ui-prefs-roundtrip");
        let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert!(store.data.show_headers);
        assert_eq!(store.data.active_pin_set, 0);
        assert!(!store.data.keep_zero_rank_stage);
        assert!(!store.data.split.is_custom());
        assert!(!dir.join(UI_PREFS_FILE).exists());

        let split = PaneSplit {
            pinned_rows: Some(4),
            fav_rows: Some(6),
        };
        store.set_split(split).unwrap();
        store.set_show_headers(false).unwrap();
        store.set_active_pin_set(2).unwrap();
        store.set_keep_zero_rank_stage(true).unwrap();
        assert!(dir.join(UI_PREFS_FILE).exists());

        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert!(!reloaded.data.show_headers);
        assert_eq!(reloaded.data.active_pin_set, 2);
        assert!(reloaded.data.keep_zero_rank_stage);
        assert_eq!(reloaded.data.split, split);

        store.reset_split().unwrap();
        let after_reset = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert!(!after_reset.data.show_headers);
        assert_eq!(after_reset.data.active_pin_set, 2);
        assert!(!after_reset.data.split.is_custom());

        fs::write(dir.join(UI_PREFS_FILE), "show_headers = false\n").unwrap();
        let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert!(!legacy.data.show_headers);
        assert_eq!(legacy.data.active_pin_set, 0);

        fs::write(dir.join(UI_PREFS_FILE), "show_headers = [").unwrap();
        assert!(UiPrefsStore::load(dir.to_path_buf()).is_err());

        let ro = TempHome::new("ui-prefs-ro");
        let mut ro_store = UiPrefsStore::load(ro.to_path_buf()).unwrap();
        fs::set_permissions(&*ro, fs::Permissions::from_mode(0o555)).unwrap();
        let err = ro_store.set_split(split);
        let pin_err = ro_store.set_active_pin_set(3);
        fs::set_permissions(&*ro, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(err.is_err());
        assert!(pin_err.is_err());
        assert!(!ro_store.data.split.is_custom());
        assert_eq!(ro_store.data.active_pin_set, 0);
    }

    #[test]
    fn focus_preview_modes_default_medium_and_persist_per_kind() {
        let dir = TempHome::new("ui-prefs-preview-modes");
        let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            store.data.focus_preview_mode(PreviewKind::Image),
            FocusPreviewMode::Medium
        );
        assert_eq!(
            store.data.focus_preview_mode(PreviewKind::Text),
            FocusPreviewMode::Medium
        );
        assert_eq!(
            store.data.focus_preview_mode(PreviewKind::Directory),
            FocusPreviewMode::Medium
        );

        store
            .set_focus_preview_mode(PreviewKind::Image, FocusPreviewMode::Large)
            .unwrap();
        store
            .set_focus_preview_mode(PreviewKind::Text, FocusPreviewMode::Medium)
            .unwrap();
        let mut enabled = BTreeMap::new();
        enabled.insert(PreviewKind::Text.key().to_string(), false);
        store.set_focus_preview_enabled(enabled).unwrap();
        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            reloaded.data.focus_preview_mode(PreviewKind::Image),
            FocusPreviewMode::Large
        );
        assert_eq!(
            reloaded.data.focus_preview_mode(PreviewKind::Text),
            FocusPreviewMode::Medium
        );
        assert_eq!(
            reloaded.data.focus_preview_mode(PreviewKind::Directory),
            FocusPreviewMode::Medium
        );
        assert!(focus_preview_enabled_in(
            &reloaded.data.focus_preview_enabled,
            PreviewKind::Image
        ));
        assert!(!focus_preview_enabled_in(
            &reloaded.data.focus_preview_enabled,
            PreviewKind::Text
        ));

        fs::write(
            dir.join(UI_PREFS_FILE),
            "[focus_preview_modes]\nimage = \"icon\"\n",
        )
        .unwrap();
        let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            legacy.data.focus_preview_mode(PreviewKind::Image),
            FocusPreviewMode::Medium
        );
        assert_eq!(legacy.data.focus_text_font_size, 13);

        let mut font_store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        font_store.set_focus_text_font_size(2).unwrap();
        assert_eq!(font_store.data.focus_text_font_size, 9);
        font_store.set_focus_text_font_size(99).unwrap();
        assert_eq!(font_store.data.focus_text_font_size, 28);
        font_store.set_focus_text_font_size(18).unwrap();
        let reloaded_font = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded_font.data.focus_text_font_size, 18);

        fs::write(dir.join(UI_PREFS_FILE), "focus_text_font_size = 999\n")
            .unwrap();
        let clamped_font = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(clamped_font.data.focus_text_font_size, 28);
    }

    #[test]
    fn click_mode_prefs_normalize_roundtrip_and_preserve_legacy_toml() {
        let dir = TempHome::new("ui-prefs-click-mode");
        let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            store.data.click_mode,
            ClickModePrefs {
                cycle: vec![ClickMode::Replace, ClickMode::Or, ClickMode::And],
                ctrl: ClickMode::Or,
                alt: ClickMode::And,
            }
        );
        assert!(!ClickMode::Replace.requires_type());
        assert!(!ClickMode::Or.requires_type());
        assert!(!ClickMode::And.requires_type());
        assert!(!ClickMode::Diff.requires_type());
        assert!(ClickMode::Nest.requires_type());

        let dirty = ClickModePrefs {
            cycle: vec![
                ClickMode::Nest,
                ClickMode::Or,
                ClickMode::Nest,
                ClickMode::Replace,
            ],
            ctrl: ClickMode::Diff,
            alt: ClickMode::Nest,
        };
        assert_eq!(
            dirty.clone().normalized().cycle,
            vec![ClickMode::Replace, ClickMode::Or, ClickMode::Nest]
        );
        let empty = ClickModePrefs {
            cycle: Vec::new(),
            ctrl: ClickMode::Or,
            alt: ClickMode::And,
        };
        assert_eq!(empty.normalized().cycle, vec![ClickMode::Replace]);

        store.set_click_mode(dirty).unwrap();
        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            reloaded.data.click_mode.cycle,
            vec![ClickMode::Replace, ClickMode::Or, ClickMode::Nest]
        );
        assert_eq!(reloaded.data.click_mode.ctrl, ClickMode::Diff);
        assert_eq!(reloaded.data.click_mode.alt, ClickMode::Nest);

        fs::write(
            dir.join(UI_PREFS_FILE),
            "show_headers = false\n[click_mode]\ncycle = []\n",
        )
        .unwrap();
        let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(legacy.data.click_mode.cycle, vec![ClickMode::Replace]);
        assert_eq!(legacy.data.click_mode.ctrl, ClickMode::Or);
        assert_eq!(legacy.data.click_mode.alt, ClickMode::And);
    }
}

mod identicon_tests {
    use crate::model::identicon::{
        is_always_icon_label, is_always_icon_type, plan_label_compaction,
        should_compact_single, unquote_label, CompactSlot, Identicon,
        LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
    };
    use crate::model::query::STAR_QUERY;

    #[test]
    fn identicon_is_deterministic_normalized_symmetric_and_non_empty() {
        let a = Identicon::for_query("status:todo");
        let b = Identicon::for_query("  status:todo  ");
        assert_eq!(a, b);
        assert_eq!(
            Identicon::for_query("   "),
            Identicon::for_query(STAR_QUERY)
        );
        assert_ne!(a, Identicon::for_query("project:selector"));
        assert_ne!(a.cells, Identicon::for_query("project:selector").cells);

        for icon in [a, Identicon::for_query(STAR_QUERY)] {
            let count: usize = icon
                .cells
                .iter()
                .flat_map(|row| row.iter())
                .filter(|cell| **cell)
                .count();
            assert!(count > 0);
            for row in 0..GRID {
                assert_eq!(icon.cells[row][0], icon.cells[row][4]);
                assert_eq!(icon.cells[row][1], icon.cells[row][3]);
            }
        }
    }

    #[test]
    fn identicon_for_text_and_unquote_match_plain_and_quoted_labels() {
        assert_eq!(unquote_label("alpha"), "alpha");
        assert_eq!(unquote_label("\"/a b/c\""), "/a b/c");
        assert_eq!(unquote_label("\"unclosed"), "\"unclosed");
        let a = LabelIdenticon::for_text("/a b/c");
        let b = LabelIdenticon::for_text(unquote_label("\"/a b/c\""));
        assert_eq!(a, b);
        assert_ne!(
            LabelIdenticon::for_text("todo"),
            LabelIdenticon::for_text("done")
        );
        assert_eq!(a.cells.len(), LABEL_ICON_ROWS);
        assert_eq!(a.cells[0].len(), LABEL_ICON_COLS);

        let samples =
            ["alpha", "beta", "gamma", "/a b/c", "2305843009213693952"];
        let mut has_asymmetry = false;
        for text in samples {
            let icon = LabelIdenticon::for_text(text);
            assert!(icon.cells.iter().flatten().any(|c| *c));
            if icon.cells.iter().any(|r| r[0] != r[4] || r[1] != r[3]) {
                has_asymmetry = true;
            }
        }
        assert!(has_asymmetry);
    }

    fn slot(full: i32, compact: i32, chars: usize) -> CompactSlot {
        CompactSlot {
            full_width: full,
            compact_width: compact,
            label_chars: chars,
            compactable: true,
            always_compact: false,
        }
    }

    #[test]
    fn plan_label_compaction_groups_equal_lengths_and_skips_non_saving() {
        assert_eq!(plan_label_compaction(&[], 6, 200), Vec::<bool>::new());
        assert_eq!(
            plan_label_compaction(&[slot(180, 60, 20)], 6, 200),
            vec![false]
        );
        assert_eq!(
            plan_label_compaction(&[slot(220, 60, 20)], 6, 200),
            vec![true]
        );

        // Operator + two equal 6-char items + short 4-char tag:
        // Total = 20 + 120 + 120 + 90 + 3*4 = 362 > 280.
        // Compacting len=6 drops both together -> 20 + 60 + 60 + 90 + 12 = 242.
        let op = CompactSlot {
            full_width: 20,
            compact_width: 20,
            label_chars: 1,
            compactable: false,
            always_compact: false,
        };
        let slots = [op, slot(120, 60, 6), slot(120, 60, 6), slot(90, 50, 4)];
        assert_eq!(
            plan_label_compaction(&slots, 4, 280),
            vec![false, true, true, false]
        );

        // Compacting tiny labels that do not shrink width must be skipped.
        let tiny = [slot(40, 45, 2), slot(150, 50, 8)];
        assert_eq!(plan_label_compaction(&tiny, 4, 100), vec![false, true]);
        assert_eq!(plan_label_compaction(&tiny, 4, 80), vec![false, true]);
    }

    #[test]
    fn should_compact_single_and_always_icon_type_behave_as_expected() {
        assert!(!should_compact_single(slot(100, 50, 8), 100));
        assert!(should_compact_single(slot(101, 50, 8), 100));
        assert!(!should_compact_single(slot(40, 50, 1), 30));
        assert!(!should_compact_single(slot(120, 50, 8), 0));

        assert!(is_always_icon_type("item_id"));
        assert!(is_always_icon_type("file_id:"));
        assert!(is_always_icon_type("FILE_ID:"));
        assert!(!is_always_icon_type("project"));

        assert!(!is_always_icon_label("file_id:", "*"));
        assert!(!is_always_icon_label("item_id:", "*"));
        assert!(!is_always_icon_label("file_id:", ""));
        assert!(!is_always_icon_label("project:", "abc"));
        assert!(is_always_icon_label("file_id:", "abc"));
        assert!(is_always_icon_label("item_id", "123"));
        assert!(is_always_icon_label("FILE_ID:", "deadbeef"));

        let id_slot = CompactSlot {
            full_width: 220,
            compact_width: 70,
            label_chars: 19,
            compactable: true,
            always_compact: true,
        };
        assert!(should_compact_single(id_slot, 999));
        assert!(should_compact_single(id_slot, 0));
        assert_eq!(plan_label_compaction(&[id_slot], 4, 0), vec![true]);
        // `id_slot` contributes its `compact_width` (70), keeping `sibling`
        // in full text.
        let sibling = slot(180, 60, 14);
        assert_eq!(
            plan_label_compaction(&[id_slot, sibling], 4, 260),
            vec![true, false]
        );
    }
}
