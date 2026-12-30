mod query_tests {
    use super::super::*;
    use crate::domain::tags;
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
    fn validate_rejects_relative_path_and_parentdir_queries() {
        assert!(validate("path:xxx").is_err());
        assert!(validate("parentdir:rel/dir").is_err());
        assert!(validate("project:a & path:foo.txt").is_err());
        assert!(validate("path:").is_ok());
        assert!(validate("path:*").is_ok());
        assert!(validate("path:*foo*").is_ok());
        assert!(validate("path:/tmp/a.txt").is_ok());
        assert!(validate("parentdir:\"/a b\"").is_ok());
        assert!(validate("parentdir:*").is_ok());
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
        for name in ["project", "name", "rank", "path", "itemdata", "filelink"]
        {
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

mod chips_tests {
    use super::super::chips::{
        analyze_query_chips, remove_and_tag, remove_and_type, remove_diff_tag,
        remove_diff_type, remove_func_tag, remove_func_type, remove_nest_type,
        remove_or_tag, remove_or_type, ChipQueryRole,
    };
    use super::super::join_all_or;
    use super::super::{QueryFunc, STAR_QUERY};
    use crate::domain::tags::parse_tag;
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
        assert_eq!(and_diff.and_tags, vec![a.clone(), b.clone()]);
        assert_eq!(and_diff.not_tags, vec![c]);

        let priority = analyze_query_chips(
            "(project:selector | status:todo) - project:selector",
        );
        assert_eq!(priority.tag_role(&a), Some(ChipQueryRole::Or));

        let t_ext = TagType::from("extension");
        let t_size = TagType::from("size");
        let nest_tag = analyze_query_chips("project: &: (status:todo)");
        assert_eq!(nest_tag.nest_types, vec![t_proj.clone()]);
        assert_eq!(nest_tag.or_tags, vec![b.clone()]);
        assert_eq!(nest_tag.type_role(&t_proj), Some(ChipQueryRole::Nest));
        assert!(nest_tag.has_non_or());

        let nest_chain =
            analyze_query_chips("project: &: extension: &: sum(size:)");
        assert_eq!(nest_chain.nest_types, vec![t_proj.clone(), t_ext.clone()]);
        assert_eq!(nest_chain.type_role(&t_proj), Some(ChipQueryRole::Nest));
        assert_eq!(nest_chain.type_role(&t_ext), Some(ChipQueryRole::Nest));
        assert_eq!(nest_chain.type_role(&t_size), None);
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
        let todo = parse_tag("status:todo").unwrap();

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
        assert_eq!(
            remove_or_tag("project: &: (status:todo | a:1)", &todo),
            "project: &: a:1"
        );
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

    #[test]
    fn remove_and_diff_and_nest_remove_matching_operands() {
        let a = parse_tag("a:1").unwrap();
        let b = parse_tag("b:2").unwrap();
        let c = parse_tag("c:3").unwrap();
        let proj = TagType::from("project");
        let ext = TagType::from("extension");
        let status = TagType::from("status");

        assert_eq!(remove_and_tag("a:1 & b:2", &a), "b:2");
        assert_eq!(remove_and_tag("a:1 & b:2", &b), "a:1");
        assert_eq!(remove_and_tag("a:1 & b:2 & c:3", &b), "a:1 & c:3");
        assert_eq!(remove_and_tag("(a:1 | b:2) & c:3", &c), "(a:1 | b:2)");
        assert_eq!(remove_and_tag("a:1 & b:2 | c:3", &a), "b:2 | c:3");
        assert_eq!(remove_and_type("project: & status:", &proj), "status:");

        assert_eq!(remove_diff_tag("a:1 - b:2", &b), "a:1");
        assert_eq!(remove_diff_tag("*:* - b:2", &b), STAR_QUERY);
        assert_eq!(remove_diff_tag("a:1 - b:2 - c:3", &b), "a:1 - c:3");
        assert_eq!(remove_diff_tag("a:1 - (b:2 | c:3)", &b), "a:1 - c:3");
        assert_eq!(
            remove_diff_type("project: -: status:", &status),
            "project:"
        );

        assert_eq!(
            remove_nest_type("project: &: status:todo", &proj),
            "status:todo"
        );
        assert_eq!(
            remove_nest_type("project: &: extension: &: sum(size:)", &ext),
            "project: &: sum(size:)"
        );
        assert_eq!(
            remove_nest_type("project: &: extension: &: sum(size:)", &proj),
            "extension: &: sum(size:)"
        );
        assert_eq!(
            remove_nest_type("a:1 | project: &: status:todo", &proj),
            "a:1 | status:todo"
        );
    }

    #[test]
    fn analyze_and_remove_func_operands_keep_bare_and_func_distinct() {
        let todo = parse_tag("status:todo").unwrap();
        let done = parse_tag("status:done").unwrap();
        let proj = TagType::from("project");
        let size = TagType::from("size");

        let mixed = analyze_query_chips("status:todo | count(status:todo)");
        assert!(mixed.has_non_or());
        assert_eq!(
            mixed.tag_role_for(QueryFunc::Id, &todo),
            Some(ChipQueryRole::Or)
        );
        assert_eq!(
            mixed.tag_role_for(QueryFunc::Count, &todo),
            Some(ChipQueryRole::Or)
        );

        let and_q = analyze_query_chips("status:todo & count(status:done)");
        assert_eq!(
            and_q.tag_role_for(QueryFunc::Count, &done),
            Some(ChipQueryRole::And)
        );

        let diff_q = analyze_query_chips("status:todo - count(status:done)");
        assert_eq!(
            diff_q.tag_role_for(QueryFunc::Count, &done),
            Some(ChipQueryRole::Not)
        );

        let nest_sum = analyze_query_chips("project: &: sum(size:)");
        assert_eq!(
            nest_sum.type_role_for(QueryFunc::Id, &proj),
            Some(ChipQueryRole::Nest)
        );
        assert_eq!(
            nest_sum.type_role_for(QueryFunc::Sum, &size),
            Some(ChipQueryRole::Or)
        );

        let eval_q = analyze_query_chips("q(status:todo)");
        assert_eq!(
            eval_q.tag_role_for(QueryFunc::Eval, &todo),
            Some(ChipQueryRole::Or)
        );

        assert_eq!(
            remove_func_tag(
                "status:todo | count(status:todo)",
                ChipQueryRole::Or,
                QueryFunc::Count,
                &todo,
            ),
            "status:todo"
        );
        assert_eq!(
            remove_func_tag(
                "count(status:todo)",
                ChipQueryRole::Or,
                QueryFunc::Count,
                &todo,
            ),
            STAR_QUERY
        );
        assert_eq!(
            remove_func_tag(
                "status:todo & count(status:done)",
                ChipQueryRole::And,
                QueryFunc::Count,
                &done,
            ),
            "status:todo"
        );
        assert_eq!(
            remove_func_tag(
                "status:todo - count(status:done)",
                ChipQueryRole::Not,
                QueryFunc::Count,
                &done,
            ),
            "status:todo"
        );
        assert_eq!(
            remove_func_type(
                "project: &: sum(size:)",
                ChipQueryRole::Or,
                QueryFunc::Sum,
                &size,
            ),
            "project:"
        );
        assert_eq!(
            remove_func_tag(
                "q(status:todo) | status:todo",
                ChipQueryRole::Or,
                QueryFunc::Eval,
                &todo,
            ),
            "status:todo"
        );
    }
}

mod bar_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use super::super::{insert_pasted_query, mode_icon, Bar};
    use super::super::{QueryBar, STAR_QUERY};
    use crate::app::Msg;
    use crate::domain::db::Db;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;

    fn test_ctx_with_rx() -> ((UiShell, Rc<Db>), relm4::Receiver<Msg>) {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        ((shell, db), rx)
    }

    fn test_ctx() -> (UiShell, Rc<Db>) {
        test_ctx_with_rx().0
    }

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = vec![root.clone()];
        let mut index = 0;
        while index < found.len() {
            let mut child = found[index].first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                found.push(widget);
            }
            index += 1;
        }
        found
    }

    async fn collect(rx: relm4::Receiver<Msg>, seen: Rc<RefCell<Vec<Msg>>>) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn run_new_omits_star_handle_and_step_buttons() {
        let (shell, db) = test_ctx();
        let bar = Bar::new(&shell, db.clone());
        let widgets = descendants(bar.header.upcast_ref());
        let icons: Vec<String> = widgets
            .iter()
            .filter_map(|widget| widget.downcast_ref::<gtk::Button>())
            .filter_map(|button| button.icon_name())
            .map(String::from)
            .collect();
        assert!(icons.contains(&"emblem-system-symbolic".to_string()));
        let removed = [
            "starred-symbolic",
            "go-previous-symbolic",
            "go-next-symbolic",
            "view-grid-symbolic",
            "view-list-symbolic",
        ];
        for icon in removed {
            assert!(!icons.contains(&icon.to_string()), "{icon}");
        }
        let handle = widgets
            .iter()
            .filter_map(|widget| widget.downcast_ref::<gtk::Label>())
            .any(|label| label.label() == "⠿");
        assert!(!handle);
    }

    #[test]
    fn new_omits_star_handle_and_step_buttons() {
        crate::on_gtk_thread(run_new_omits_star_handle_and_step_buttons);
    }

    fn leave_focus(entry: &gtk::Entry) {
        let controllers = entry.observe_controllers();
        let focus = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .find_map(|item| item.downcast::<gtk::EventControllerFocus>().ok())
            .expect("the raw entry must watch its focus");
        focus.emit_by_name::<()>("leave", &[]);
    }

    fn run_raw_entry_tracks_draft_and_commits_on_leave() {
        let ((shell, db), rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
        let bar = Bar::new(&shell, db.clone());
        bar.show(&QueryBar::new("a:1"));
        assert_eq!(bar.raw.text(), "a:1");
        assert!(drain(&seen).is_empty());

        bar.raw.set_text("a:1 & b");
        let sent = drain(&seen);
        let typed =
            |msg: &Msg| matches!(msg, Msg::UpdateDraft(t) if t == "a:1 & b");
        assert!(sent.iter().any(typed), "{sent:?}");

        leave_focus(&bar.raw);
        let sent = drain(&seen);
        assert!(sent.iter().any(|msg| matches!(msg, Msg::CommitDraft)));
    }

    #[test]
    fn raw_entry_tracks_draft_and_commits_on_focus_leave() {
        crate::on_gtk_thread(run_raw_entry_tracks_draft_and_commits_on_leave);
    }

    fn run_raw_entry_keeps_draft_and_syncs_external() {
        let (shell, db) = test_ctx();
        let bar = Bar::new(&shell, db.clone());
        let mut query = QueryBar::new(STAR_QUERY);
        query.set_draft("project:sel");
        bar.show(&query);
        assert_eq!(bar.raw.text(), "project:sel");

        bar.raw.set_visible(true);
        bar.raw.set_can_focus(true);
        let _win = crate::test_window(600, 120, &bar.header);
        bar.raw.grab_focus();
        bar.raw.set_text("status:todo");
        query.set_draft("status:todo");
        bar.show(&query);
        assert_eq!(bar.raw.text(), "status:todo");

        assert!(query.submit("extension:rs").unwrap());
        bar.show(&query);
        assert_eq!(bar.raw.text(), "extension:rs");
    }

    #[test]
    fn raw_entry_keeps_draft_when_committed_is_star_and_syncs_external_changes()
    {
        crate::on_gtk_thread(run_raw_entry_keeps_draft_and_syncs_external);
    }

    #[test]
    fn mode_icon_uses_symbolic_names_for_both_modes() {
        assert_eq!(mode_icon(false), "input-keyboard-symbolic");
        assert_eq!(mode_icon(true), "view-app-grid-symbolic");
    }

    fn run_new_places_mode_left_of_frame() {
        let (shell, db) = test_ctx();
        let bar = Bar::new(&shell, db.clone());
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );
        assert_eq!(
            bar.mode.next_sibling().as_ref(),
            Some(bar.frame.upcast_ref())
        );
    }

    #[test]
    fn new_places_mode_icon_button_left_of_frame() {
        crate::on_gtk_thread(run_new_places_mode_left_of_frame);
    }

    fn run_show_updates_mode_icon() {
        let (shell, db) = test_ctx();
        let bar = Bar::new(&shell, db.clone());
        let mut query = QueryBar::new(STAR_QUERY);
        bar.show(&query);
        assert!(bar.mode.label().is_none());
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );

        query.raw_mode = true;
        bar.show(&query);
        assert!(bar.mode.label().is_none());
        assert_eq!(
            bar.mode.icon_name().as_deref(),
            Some("view-app-grid-symbolic")
        );
    }

    #[test]
    fn show_switches_mode_icon_without_text_label() {
        crate::on_gtk_thread(run_show_updates_mode_icon);
    }

    fn run_raw_keeps_cursor_across_multi_changed() {
        let ((shell, db), rx) = test_ctx_with_rx();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
        let bar = Bar::new(&shell, db.clone());
        let mut query = QueryBar::new("abcd");
        bar.show(&query);

        bar.raw.set_visible(true);
        bar.raw.set_can_focus(true);
        let _win = crate::test_window(600, 120, &bar.header);
        bar.raw.grab_focus();
        crate::pump_until(std::time::Duration::from_millis(100), || {
            crate::kit::focused_within(&bar.raw)
        });
        bar.raw.select_region(0, 0);
        bar.raw.set_position(1);
        assert!(crate::kit::focused_within(&bar.raw));

        bar.raw.delete_text(1, 3);
        let mut pos = 1;
        bar.raw.insert_text("X", &mut pos);
        bar.raw.set_position(pos);
        assert_eq!(bar.raw.text(), "aXd");
        assert_eq!(bar.raw.position(), 2);

        for msg in drain(&seen) {
            if let Msg::UpdateDraft(text) = msg {
                query.set_draft(&text);
                bar.show(&query);
            }
        }
        assert_eq!(bar.raw.text(), "aXd");
        assert_eq!(bar.raw.position(), 2);
    }

    #[test]
    fn raw_entry_keeps_cursor_across_multi_changed() {
        crate::on_gtk_thread(run_raw_keeps_cursor_across_multi_changed);
    }

    fn run_blocks_change_keeps_outside_panel_open() {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&shell, db.clone());
        let outside = gtk::Button::with_label("Row");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        root.append(&outside);
        overlay.set_child(Some(&root));

        let _win = crate::test_window(600, 120, &overlay);

        shell
            .panel
            .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Menu")));
        assert!(shell.panel.is_open());
        bar.show(&QueryBar::new(STAR_QUERY));
        assert!(shell.panel.is_open());
    }

    #[test]
    fn blocks_change_keeps_panel_anchored_outside_frame_open() {
        crate::on_gtk_thread(run_blocks_change_keeps_outside_panel_open);
    }

    fn run_set_locked_clears_focus_and_closes_bar_panel() {
        let (base_shell, db) = test_ctx_with_rx().0;
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx: base_shell.tx,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&shell, db.clone());
        let outside = gtk::Button::with_label("Row");
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        root.append(&outside);
        overlay.set_child(Some(&root));
        let _win = crate::test_window(600, 120, &overlay);

        let mut query = QueryBar::new(STAR_QUERY);
        query.raw_mode = true;
        bar.show(&query);
        bar.raw.grab_focus();
        crate::pump_until(std::time::Duration::from_millis(100), || {
            crate::kit::focused_within(&bar.frame)
        });
        assert!(crate::kit::focused_within(&bar.frame));

        shell.panel.open(
            &bar.frame,
            10.0,
            10.0,
            &gtk::Label::new(Some("Cand")),
        );
        assert!(shell.panel.is_open());

        bar.set_locked(true);
        assert!(!bar.frame.is_sensitive());
        assert!(!bar.mode.is_sensitive());
        assert!(!crate::kit::focused_within(&bar.frame));
        assert!(!shell.panel.is_open());

        shell
            .panel
            .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Outside")));
        bar.set_locked(true);
        assert!(shell.panel.is_open());

        bar.set_locked(false);
        assert!(bar.frame.is_sensitive());
        assert!(bar.mode.is_sensitive());
    }

    #[test]
    fn set_locked_disables_frame_and_mode_clears_focus_and_closes_bar_panel() {
        crate::on_gtk_thread(run_set_locked_clears_focus_and_closes_bar_panel);
    }

    #[test]
    fn insert_pasted_query_replaces_selection_and_joins_multiline_tags() {
        crate::on_gtk_thread(|| {
            let entry = gtk::Entry::new();
            entry.set_text("prefix_OLD_suffix");
            entry.select_region(7, 10);
            insert_pasted_query(&entry, "item_id:File(0)\nitem_id:File(1)");
            assert_eq!(
                entry.text(),
                "prefix_item_id:File(0) | item_id:File(1)_suffix"
            );
        });
    }

    #[test]
    fn drop_join_operator_tracks_adder_and_resets_to_and() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let bar = Bar::new(&shell, db.clone());
            overlay.set_child(Some(&bar.header));
            let _win = crate::test_window(700, 120, &overlay);

            let mut query = QueryBar::new("a:1");
            bar.show(&query);
            assert_eq!(bar.drop_join_operator(), "&");

            let join_btn = descendants(bar.header.upcast_ref())
                .into_iter()
                .find(|w| w.widget_name() == "query-adder-join")
                .and_downcast::<gtk::Button>()
                .expect("query-adder-join must exist");
            join_btn.emit_clicked();
            let choice = descendants(overlay.upcast_ref())
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .find(|b| b.label().as_deref() == Some("-"))
                .expect("- join option must exist");
            choice.emit_clicked();
            assert_eq!(bar.drop_join_operator(), "-");

            query.raw_mode = true;
            bar.show(&query);
            assert_eq!(bar.drop_join_operator(), "&");

            query.raw_mode = false;
            bar.show(&query);
            assert_eq!(bar.drop_join_operator(), "-");

            bar.show(&QueryBar::new(STAR_QUERY));
            assert_eq!(bar.drop_join_operator(), "&");

            bar.show(&query);
            bar.reset_join_operator();
            assert_eq!(bar.drop_join_operator(), "&");
            assert_eq!(join_btn.label().as_deref(), Some("&"));
        });
    }

    #[test]
    fn block_view_and_panel_have_no_strong_reference_cycle() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let shell = UiShell {
                tx,
                panel: panel.clone(),
            };
            let comp: std::rc::Rc<dyn crate::domain::QueryCompleter> = db;
            let view =
                crate::query_bar::block::block(&shell, &comp, 0, "status:todo");
            overlay.set_child(Some(&view.root));
            let weak_block = view.root.downgrade();
            let weak_panel = panel.downgrade();
            let weak_overlay = overlay.downgrade();
            drop(view);
            drop(shell);
            drop(comp);
            drop(panel);
            drop(overlay);
            assert!(
                weak_block.upgrade().is_none(),
                "BlockView must not retain strong reference cycles"
            );
            assert!(
                weak_panel.upgrade().is_none(),
                "Panel must not retain strong reference cycles with BlockView"
            );
            assert!(
                weak_overlay.upgrade().is_none(),
                "Overlay must not be leaked by BlockView or Panel"
            );
        });
    }
}

#[cfg(test)]
mod block_tests {
    use std::time::Duration;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::super::block::{block, panel_content, BlockView};
    use super::super::BlockPart;
    use crate::app::Msg;
    use crate::kit::overlay::Panel;
    use crate::kit::style::MOCK_CSS;
    use crate::kit::UiShell;

    struct MockCss(gtk::CssProvider);

    impl MockCss {
        fn load() -> Self {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(MOCK_CSS);
            gtk::style_context_add_provider_for_display(
                &gtk::gdk::Display::default().expect("display"),
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            Self(provider)
        }
    }

    impl Drop for MockCss {
        fn drop(&mut self) {
            gtk::style_context_remove_provider_for_display(
                &gtk::gdk::Display::default().expect("display"),
                &self.0,
            );
        }
    }

    fn edge_points(
        container: &gtk::Widget,
        root: &gtk::Widget,
    ) -> [(f32, f32); 4] {
        let rect = root.compute_bounds(container).expect("bounds");
        let (x, y) = (rect.x(), rect.y());
        let (w, h) = (rect.width(), rect.height());
        [
            (x + 0.5, y + h / 2.0),
            (x + w - 0.5, y + h / 2.0),
            (x + w / 2.0, y + 0.5),
            (x + w / 2.0, y + h - 0.5),
        ]
    }

    fn part_button_at(
        container: &gtk::Widget,
        root: &gtk::Widget,
        (x, y): (f32, f32),
    ) -> Option<gtk::Widget> {
        let flags = gtk::PickFlags::DEFAULT;
        let hit = container.pick(x as f64, y as f64, flags)?;
        std::iter::successors(Some(hit), |widget| widget.parent()).find(|w| {
            w.is::<gtk::Button>() && w.parent().as_ref() == Some(root)
        })
    }

    fn run_block_edges_hit_part_buttons() {
        let _css = MockCss::load();
        let overlay = gtk::Overlay::new();
        let (tx, _rx) = relm4::channel::<Msg>();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let comp: std::rc::Rc<dyn crate::domain::QueryCompleter> =
            crate::domain::db::Db::shared_samples();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.set_valign(gtk::Align::Center);
        let tokens = ["status:todo", "&", "(", ")", "status:todo"];
        let views: Vec<BlockView> = tokens
            .iter()
            .enumerate()
            .map(|(index, token)| block(&shell, &comp, index, token))
            .collect();
        for view in &views {
            row.append(&view.root);
        }
        views[4].root.add_css_class("tag-chip-error");
        overlay.set_child(Some(&row));
        let _win = crate::test_window(600, 120, &overlay);
        crate::pump_until(Duration::from_millis(200), || {
            views.iter().all(|view| view.root.width() > 0)
        });

        let container = overlay.upcast_ref::<gtk::Widget>();
        for (token, view) in tokens.iter().zip(&views) {
            let root = view.root.upcast_ref::<gtk::Widget>();
            for point in edge_points(container, root) {
                let part = part_button_at(container, root, point);
                assert!(part.is_some(), "{token} {point:?} misses a part");
            }
        }
    }

    #[test]
    fn block_edges_hit_part_buttons() {
        crate::on_gtk_thread(run_block_edges_hit_part_buttons);
    }

    fn collect_descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut out = Vec::new();
        let mut queue = std::collections::VecDeque::from([root.clone()]);
        while let Some(w) = queue.pop_front() {
            out.push(w.clone());
            let mut cur = w.first_child();
            while let Some(c) = cur {
                cur = c.next_sibling();
                queue.push_back(c);
            }
        }
        out
    }

    fn block_first_label(view: &BlockView) -> String {
        view.root
            .first_child()
            .and_downcast::<gtk::Button>()
            .and_then(|b| b.child())
            .and_downcast::<gtk::Label>()
            .map(|l| l.label().to_string())
            .unwrap_or_default()
    }

    fn block_first_has_icon_and_text(
        view: &BlockView,
        icon_name: &str,
        rotated: bool,
        text: &str,
    ) -> bool {
        let Some(btn) = view.root.first_child().and_downcast::<gtk::Button>()
        else {
            return false;
        };
        let all = collect_descendants(btn.upcast_ref());
        let has_icon = all.iter().any(|w| {
            w.is::<gtk::Image>()
                && w.widget_name() == icon_name
                && w.has_css_class("icon-rotate-max") == rotated
        });
        let has_text = all.iter().any(|w| {
            w.downcast_ref::<gtk::Label>()
                .is_some_and(|l| l.label() == text)
        });
        has_icon && has_text
    }

    fn button_has_icon_and_text(
        btn: &gtk::Button,
        icon_name: &str,
        rotated: bool,
        text: &str,
    ) -> bool {
        let all = collect_descendants(btn.upcast_ref());
        let has_icon = all.iter().any(|w| {
            w.is::<gtk::Image>()
                && w.widget_name() == icon_name
                && w.has_css_class("icon-rotate-max") == rotated
        });
        let has_text = all.iter().any(|w| {
            w.downcast_ref::<gtk::Label>()
                .is_some_and(|l| l.label() == text)
        });
        has_icon && has_text
    }

    #[test]
    fn func_block_displays_symbol_and_opens_replace_and_context_menus() {
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            relm4::gtk::glib::MainContext::default().spawn_local(async move {
                while let Some(m) = rx.recv().await {
                    sink.borrow_mut().push(m);
                }
            });
            let shell = UiShell {
                tx,
                panel: panel.clone(),
            };
            let comp: std::rc::Rc<dyn crate::domain::QueryCompleter> =
                crate::domain::db::Db::shared_samples();

            let count_v = block(&shell, &comp, 0, "count(");
            assert_eq!(block_first_label(&count_v), "n(");
            assert!(count_v
                .root
                .tooltip_text()
                .is_some_and(|t| t.contains("count(")));
            assert!(block_first_has_icon_and_text(
                &block(&shell, &comp, 1, "max("),
                "func-max-icon",
                true,
                "("
            ));
            assert!(block_first_has_icon_and_text(
                &block(&shell, &comp, 2, "min("),
                "func-min-icon",
                false,
                "("
            ));

            let content =
                panel_content(&shell, &comp, 0, "count(", BlockPart::Whole);
            let btns: Vec<gtk::Button> =
                collect_descendants(content.upcast_ref())
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::Button>().ok())
                    .collect();
            let labels: Vec<String> = btns
                .iter()
                .filter_map(|b| b.label().map(|s| s.to_string()))
                .collect();
            assert_eq!(
                labels,
                vec![
                    "n (count)",
                    "Σ (sum)",
                    "μ (avg)",
                    "q (Eval)",
                    "() (括弧)",
                    "✖ 削除",
                ]
            );
            assert!(btns.iter().any(|b| {
                button_has_icon_and_text(b, "func-max-icon", true, "(max)")
            }));
            assert!(btns.iter().any(|b| {
                button_has_icon_and_text(b, "func-min-icon", false, "(min)")
            }));
            assert!(btns[0].has_css_class("tag-chip-selected"));
            btns[1].emit_clicked();
            let main = relm4::gtk::glib::MainContext::default();
            while main.iteration(false) {}
            assert!(seen.borrow().iter().any(|m| matches!(
                m,
                Msg::ReplaceBlock(0, tok) if tok == "sum("
            )));

            overlay.set_child(Some(&count_v.root));
            let _win = crate::test_window(320, 120, &overlay);
            let controllers = count_v.root.observe_controllers();
            let sec_click = (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .filter_map(|o| o.downcast::<gtk::GestureClick>().ok())
                .find(|g| g.button() == gtk::gdk::BUTTON_SECONDARY)
                .expect("func block must have secondary click controller");
            sec_click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
            assert!(panel.is_open());

            let all = collect_descendants(overlay.upcast_ref());
            let title = all
                .iter()
                .find(|w| w.widget_name() == "block-func-menu-title")
                .and_then(|w| w.downcast_ref::<gtk::Label>())
                .expect("block-func-menu-title must exist");
            assert_eq!(title.label(), "n (count)");
            assert!(all.iter().any(|w| {
                w.downcast_ref::<gtk::Button>()
                    .and_then(|b| b.label())
                    .is_some_and(|l| l == "削除")
            }));
        });
    }
}

#[cfg(test)]
mod adder_tests {
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::super::adder::{Adder, Mode};
    use crate::app::Msg;
    use crate::domain::db::Db;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;

    fn dummy_candidates(_: &str) -> Vec<String> {
        vec!["project:".to_string(), "status:".to_string()]
    }

    #[test]
    fn adder_offer_has_no_strong_reference_cycle() {
        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let shell = UiShell {
                tx,
                panel: panel.clone(),
            };
            let adder = Adder::new(
                &shell,
                db.clone(),
                Mode {
                    tip: "test",
                    join: "&",
                    done: |_, _| Msg::Refresh,
                    candidates: |_, s| dummy_candidates(s),
                    compares: true,
                },
            );
            overlay.set_child(Some(&adder.root));
            adder.offer_types();
            let weak_root = adder.root.downgrade();
            let weak_parts = Rc::downgrade(&adder.parts);
            let weak_panel = panel.downgrade();
            let weak_overlay = overlay.downgrade();
            let weak_entry = crate::widget_descendants(overlay.upcast_ref())
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Entry>().ok())
                .expect("offer popup entry must exist")
                .downgrade();
            drop(adder);
            drop(shell);
            drop(panel);
            drop(overlay);
            assert!(
                weak_entry.upgrade().is_none(),
                "Adder popup Entry must not retain strong reference cycles"
            );
            assert!(
                weak_parts.upgrade().is_none(),
                "Adder Parts must not retain strong reference cycles"
            );
            assert!(
                weak_root.upgrade().is_none(),
                "Adder root must not retain strong reference cycles"
            );
            assert!(
                weak_panel.upgrade().is_none(),
                "Panel must not retain strong reference cycles"
            );
            assert!(
                weak_overlay.upgrade().is_none(),
                "Overlay must not be leaked by Panel"
            );

            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let anchor = gtk::Button::with_label("anchor");
            overlay.set_child(Some(&anchor));
            let btn = panel.button("OK", &tx, Msg::Refresh);
            let weak_btn = btn.downgrade();
            let weak_panel = panel.downgrade();
            let weak_overlay = overlay.downgrade();
            panel.open(&anchor, 0.0, 0.0, &btn);
            drop(btn);
            drop(anchor);
            drop(panel);
            drop(overlay);
            assert!(
                weak_btn.upgrade().is_none(),
                "Panel::button must not retain strong reference cycle"
            );
            assert!(
                weak_panel.upgrade().is_none(),
                "Panel must drop even when closed via drop"
            );
            assert!(
                weak_overlay.upgrade().is_none(),
                "Overlay must drop even when panel is still open"
            );
        });
    }
}

#[cfg(test)]
mod partial_type_tests {
    use super::super::partial_type;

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

    #[test]
    fn block_edit_keeps_popover_open_on_invalid_path() {
        use super::super::block::panel_content;
        use super::super::BlockPart;
        use crate::app::Msg;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;
        use relm4::gtk;
        use relm4::gtk::prelude::*;
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let shell = UiShell {
                tx,
                panel: panel.clone(),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            relm4::gtk::glib::spawn_future_local(async move {
                while let Some(msg) = rx.recv().await {
                    sink.borrow_mut().push(msg);
                }
            });
            let comp: Rc<dyn crate::domain::QueryCompleter> =
                Rc::new(crate::domain::db::Db::with_samples().unwrap());
            let anchor = gtk::Box::new(gtk::Orientation::Vertical, 0);
            overlay.set_child(Some(&anchor));
            let content = panel_content(
                &shell,
                &comp,
                0,
                "path:/tmp/a.txt",
                BlockPart::Label,
            );
            panel.open(&anchor, 0.0, 0.0, &content);
            let all = crate::widget_descendants(content.upcast_ref());
            let entry = all
                .iter()
                .find_map(|w| w.downcast_ref::<gtk::Entry>().cloned())
                .expect("block edit entry");
            let err = all
                .iter()
                .find(|w| w.widget_name() == "block-edit-error")
                .and_then(|w| w.downcast_ref::<gtk::Label>().cloned())
                .expect("block edit error label");

            entry.set_text("xxx");
            entry.emit_by_name::<()>("activate", &[]);
            let main = relm4::gtk::glib::MainContext::default();
            while main.iteration(false) {}
            assert!(err.is_visible());
            assert!(!err.text().is_empty());
            assert!(
                !seen
                    .borrow()
                    .iter()
                    .any(|m| matches!(m, Msg::ReplaceBlock(_, _))),
                "invalid path must not emit ReplaceBlock"
            );

            entry.set_text("/tmp/b.txt");
            assert!(!err.is_visible());
            entry.emit_by_name::<()>("activate", &[]);
            while main.iteration(false) {}
            assert!(seen.borrow().iter().any(|m| matches!(
                m,
                Msg::ReplaceBlock(0, tok) if tok == "path:/tmp/b.txt"
            )));
        });
    }
}
