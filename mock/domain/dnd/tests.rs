use ttfm::types::ItemId;
use ttfm::TagType;

use super::{
    can_accept_drop, cut_type_payload_id, extract_cut_types,
    payload_query_with, resolve_drop, should_auto_clear_finder_drop,
    should_auto_demote_stage_drop, side_filter_drop_target,
    side_tag_drop_action, staged_payload_id, type_tab_preview_text,
    AttachTarget, DefDragItem, DropAction, DropItemTarget, Origin, Payload,
    SideTagAction, Zone, UNKNOWN_FAVORITE,
};
use crate::domain::tags::parse_tag;
use crate::query_bar::QueryFunc;

#[test]
fn resolve_drop_plans_actions_and_post_effects() {
    let proj = parse_tag("project:selector").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let status_ty = TagType::from("status");

    let fav_to_center = resolve_drop(
        Payload::Favorite(0),
        &Zone::Center,
        QueryFunc::Id,
        |idx| (idx == 0).then(|| "status:todo".into()),
    )
    .unwrap();
    assert_eq!(
        fav_to_center.action,
        DropAction::SetQuery("status:todo".into())
    );
    assert!(fav_to_center.clear_finder);

    let fav_to_pin = resolve_drop(
        Payload::Favorite(0),
        &Zone::Pinned(None),
        QueryFunc::Id,
        |_| Some("status:todo".into()),
    )
    .unwrap();
    assert_eq!(
        fav_to_pin.action,
        DropAction::PinFavorite {
            index: 0,
            slot: Some(usize::MAX),
        }
    );

    let staged_tag = Payload::Tag(proj.clone(), Origin::Staged(7));
    let staged_to_selected =
        resolve_drop(staged_tag, &Zone::SideSelected, QueryFunc::Id, |_| None)
            .unwrap();
    assert_eq!(
        staged_to_selected.action,
        DropAction::AttachTags {
            target: AttachTarget::Inspector,
            tags: vec![proj.clone()],
        }
    );
    assert_eq!(staged_to_selected.demote_stage, Some(7));
    assert!(!staged_to_selected.clear_finder);

    let func_drop = resolve_drop(
        Payload::Tags(vec![proj.clone(), todo.clone()], Origin::Library),
        &Zone::SideFuncButton(QueryFunc::Count),
        QueryFunc::Count,
        |_| None,
    )
    .unwrap();
    assert_eq!(
        func_drop.action,
        DropAction::AddCutOperand {
            expr: "count(project:selector & status:todo)".into(),
        }
    );
    assert!(!func_drop.clear_finder);

    let cut_to_query = resolve_drop(
        Payload::CutOperand("count(status:)".into(), 12),
        &Zone::Query,
        QueryFunc::Id,
        |_| None,
    )
    .unwrap();
    assert_eq!(
        cut_to_query.action,
        DropAction::AppendQueryOperands {
            operands: vec!["count(status:)".into()],
            consume_func: true,
        }
    );
    assert_eq!(cut_to_query.remove_cut, Some(12));
    assert!(cut_to_query.clear_finder);

    let type_err = resolve_drop(
        Payload::Type(status_ty, Origin::Library),
        &Zone::Center,
        QueryFunc::Id,
        |_| None,
    );
    assert_eq!(type_err, Err("Type はアイテムに付与できません"));

    let missing_fav =
        resolve_drop(Payload::Favorite(9), &Zone::Home, QueryFunc::Id, |_| {
            None
        });
    assert_eq!(missing_fav, Err(UNKNOWN_FAVORITE));

    let trash_err = resolve_drop(
        Payload::Query("status:todo".into()),
        &Zone::Trash,
        QueryFunc::Id,
        |_| None,
    );
    assert_eq!(trash_err, Err("選択された項目は削除できません"));
}

#[test]
fn can_accept_drop_enforces_zone_payload_and_focus_rules() {
    let proj = parse_tag("project:selector").unwrap();
    let rank = parse_tag("rank:0").unwrap();
    let path = parse_tag("path:/tmp/x").unwrap();
    let item_id = parse_tag("item_id:1").unwrap();
    let size = parse_tag("size:10").unwrap();

    let items = Payload::Items(vec![ItemId::Stored(1)]);
    let staged_items = Payload::StagedItems(1, vec![ItemId::Stored(1)]);
    let lib_proj = Payload::Tag(proj.clone(), Origin::Library);
    let staged_proj = Payload::Tag(proj.clone(), Origin::Staged(1));
    let ins_proj = Payload::Tag(proj.clone(), Origin::Inspector);
    let ins_rank = Payload::Tag(rank, Origin::Inspector);
    let ins_path = Payload::Tag(path, Origin::Inspector);
    let ins_id = Payload::Tag(item_id, Origin::Inspector);
    let ins_size = Payload::Tag(size.clone(), Origin::Inspector);
    let lib_size = Payload::Tag(size.clone(), Origin::Library);
    let lib_many_bad =
        Payload::Tags(vec![proj.clone(), size.clone()], Origin::Library);
    let ins_many_bad =
        Payload::Tags(vec![proj.clone(), size.clone()], Origin::Inspector);
    let block_tag = Payload::Tag(proj.clone(), Origin::Block(0));
    let staged_type = Payload::Type(TagType::from("status"), Origin::Staged(2));
    let query = Payload::Query("status:todo".into());
    let operand = Payload::Operand("tag:*".into());
    let fav = Payload::Favorite(0);

    let chip_edit = Zone::Chip(proj.clone(), Origin::Library);
    let chip_ro = Zone::Chip(size, Origin::Inspector);
    assert!(can_accept_drop(&items, &chip_edit, true));
    assert!(can_accept_drop(&staged_items, &chip_edit, false));
    assert!(!can_accept_drop(&lib_proj, &chip_edit, true));
    assert!(!can_accept_drop(&items, &chip_ro, true));

    assert!(can_accept_drop(&lib_proj, &Zone::SideSelected, true));
    assert!(can_accept_drop(&staged_proj, &Zone::SideSelected, true));
    assert!(!can_accept_drop(&lib_proj, &Zone::SideSelected, false));
    assert!(!can_accept_drop(&ins_proj, &Zone::SideSelected, true));
    assert!(!can_accept_drop(&lib_size, &Zone::SideSelected, true));
    assert!(!can_accept_drop(&lib_many_bad, &Zone::SideSelected, true));

    assert!(can_accept_drop(&ins_proj, &Zone::Side, true));
    assert!(can_accept_drop(&ins_rank, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_proj, &Zone::Side, false));
    assert!(can_accept_drop(&ins_path, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_path, &Zone::Side, false));
    assert!(can_accept_drop(&ins_id, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_id, &Zone::Side, false));
    assert!(!can_accept_drop(&ins_size, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_many_bad, &Zone::Side, true));
    assert!(!can_accept_drop(&lib_proj, &Zone::Side, true));

    assert!(can_accept_drop(&items, &Zone::Trash, false));
    assert!(can_accept_drop(&staged_type, &Zone::Trash, false));
    assert!(can_accept_drop(&block_tag, &Zone::Trash, false));
    assert!(can_accept_drop(&ins_proj, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_proj, &Zone::Trash, false));
    assert!(can_accept_drop(&ins_path, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_path, &Zone::Trash, false));
    assert!(can_accept_drop(&ins_id, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_id, &Zone::Trash, false));
    assert!(!can_accept_drop(&ins_size, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_many_bad, &Zone::Trash, true));
    assert!(can_accept_drop(&lib_proj, &Zone::Trash, false));
    assert!(!can_accept_drop(&lib_size, &Zone::Trash, false));
    assert!(!can_accept_drop(&lib_many_bad, &Zone::Trash, false));
    assert!(!can_accept_drop(&query, &Zone::Trash, false));
    assert!(!can_accept_drop(&fav, &Zone::Trash, false));

    assert!(can_accept_drop(&items, &Zone::Center, false));
    assert!(can_accept_drop(
        &query,
        &Zone::Item(DropItemTarget::Normal(ItemId::Stored(1))),
        false
    ));
    assert!(can_accept_drop(&lib_proj, &Zone::Center, false));
    assert!(!can_accept_drop(&staged_type, &Zone::Center, false));
    assert!(!can_accept_drop(&operand, &Zone::Center, false));
    assert!(!can_accept_drop(&lib_size, &Zone::Center, false));
    assert!(!can_accept_drop(&lib_many_bad, &Zone::Center, false));

    assert!(can_accept_drop(&items, &Zone::Stage, false));
    assert!(can_accept_drop(&lib_proj, &Zone::Stage, false));
    assert!(can_accept_drop(&staged_type, &Zone::Stage, false));
    assert!(!can_accept_drop(&query, &Zone::Stage, false));
    assert!(!can_accept_drop(&operand, &Zone::Stage, false));
    assert!(!can_accept_drop(&fav, &Zone::Stage, false));

    assert!(can_accept_drop(&lib_proj, &Zone::Query, false));
    assert!(!can_accept_drop(&lib_proj, &Zone::Query, true));
    assert!(can_accept_drop(&lib_proj, &Zone::Home, true));
    assert!(can_accept_drop(&query, &Zone::Pinned(None), true));
    assert!(can_accept_drop(&fav, &Zone::Favorites, true));

    let todo = parse_tag("status:todo").unwrap();
    let done = parse_tag("status:done").unwrap();
    let lib_many_ok =
        Payload::Tags(vec![proj.clone(), todo.clone()], Origin::Library);
    let same_type_many = Payload::Tags(vec![todo, done], Origin::Library);
    let empty_tags = Payload::Tags(Vec::new(), Origin::Library);
    let lib_type = Payload::Type(TagType::from("status"), Origin::Library);
    let cut_type = Payload::Type(TagType::from("status"), Origin::CutType(1));
    let many_types = Payload::Types(
        vec![TagType::from("status"), TagType::from("project")],
        Origin::Library,
    );
    let cut_types = Payload::Types(
        vec![TagType::from("status"), TagType::from("project")],
        Origin::CutType(2),
    );
    let lib_rank = Payload::Tag(parse_tag("rank:0").unwrap(), Origin::Library);
    let lib_name =
        Payload::Tag(parse_tag("name:foo").unwrap(), Origin::Library);
    let lib_wild = Payload::Tag(parse_tag("tag:*").unwrap(), Origin::Library);
    let sys_type_size = Payload::Type(TagType::from("size"), Origin::Library);
    let sys_type_name = Payload::Type(TagType::from("name"), Origin::Library);
    let sys_type_rank = Payload::Type(TagType::from("rank"), Origin::Library);
    let empty_types = Payload::Types(Vec::new(), Origin::Library);

    assert!(can_accept_drop(&cut_type, &Zone::Trash, false));
    assert!(can_accept_drop(&cut_types, &Zone::Trash, false));
    assert!(can_accept_drop(&lib_many_ok, &Zone::Trash, false));
    assert!(can_accept_drop(&lib_type, &Zone::Trash, false));
    assert!(can_accept_drop(&many_types, &Zone::Trash, false));
    assert!(!can_accept_drop(&lib_rank, &Zone::Trash, false));
    assert!(!can_accept_drop(&lib_name, &Zone::Trash, false));
    assert!(!can_accept_drop(&lib_wild, &Zone::Trash, false));
    assert!(!can_accept_drop(&empty_tags, &Zone::Trash, false));
    assert!(!can_accept_drop(&sys_type_size, &Zone::Trash, false));
    assert!(!can_accept_drop(&sys_type_name, &Zone::Trash, false));
    assert!(!can_accept_drop(&sys_type_rank, &Zone::Trash, false));
    assert!(!can_accept_drop(&empty_types, &Zone::Trash, false));

    assert!(can_accept_drop(&lib_proj, &Zone::SideTypeTab, false));
    assert!(can_accept_drop(&ins_proj, &Zone::SideTypeTab, true));
    assert!(can_accept_drop(&lib_many_ok, &Zone::SideTypeTab, false));
    assert!(!can_accept_drop(&empty_tags, &Zone::SideTypeTab, false));
    assert!(!can_accept_drop(&lib_type, &Zone::SideTypeTab, false));
    assert!(!can_accept_drop(&items, &Zone::SideTypeTab, false));

    assert!(can_accept_drop(&lib_proj, &Zone::SideFinder, false));
    assert!(can_accept_drop(&ins_proj, &Zone::SideFinder, true));
    assert!(can_accept_drop(&lib_type, &Zone::SideFinder, false));
    assert!(can_accept_drop(&staged_type, &Zone::SideFinder, true));
    assert!(!can_accept_drop(&lib_many_ok, &Zone::SideFinder, false));
    assert!(!can_accept_drop(&many_types, &Zone::SideFinder, false));
    assert!(!can_accept_drop(&items, &Zone::SideFinder, false));

    assert_eq!(
        extract_cut_types(&lib_proj),
        Some(vec![TagType::from("project")])
    );
    assert_eq!(
        extract_cut_types(&lib_many_ok),
        Some(vec![TagType::from("project"), TagType::from("status")])
    );
    assert_eq!(
        extract_cut_types(&same_type_many),
        Some(vec![TagType::from("status")])
    );
    assert_eq!(extract_cut_types(&empty_tags), None);

    assert_eq!(
        type_tab_preview_text(&lib_proj).as_deref(),
        Some("project:")
    );
    assert_eq!(
        type_tab_preview_text(&lib_many_ok).as_deref(),
        Some("project: (+1)")
    );
    assert_eq!(
        type_tab_preview_text(&same_type_many).as_deref(),
        Some("status:")
    );
    assert_eq!(type_tab_preview_text(&empty_tags), None);
    assert_eq!(type_tab_preview_text(&lib_type), None);
    assert_eq!(type_tab_preview_text(&items), None);

    let fn_sum = Payload::Func(QueryFunc::Sum);
    let fn_id = Payload::Func(QueryFunc::Id);
    let cut_op = Payload::CutOperand("sum(size:)".into(), 9);
    assert!(can_accept_drop(&fn_sum, &Zone::QueryBlock(0), false));
    assert!(!can_accept_drop(&fn_sum, &Zone::QueryBlock(0), true));
    assert!(!can_accept_drop(&fn_id, &Zone::QueryBlock(0), false));
    assert!(!can_accept_drop(&lib_proj, &Zone::QueryBlock(0), false));
    assert!(!can_accept_drop(&fn_sum, &Zone::Query, false));
    assert!(!can_accept_drop(
        &lib_proj,
        &Zone::SideFuncButton(QueryFunc::Id),
        false
    ));
    assert!(!can_accept_drop(
        &lib_type,
        &Zone::SideFuncButton(QueryFunc::Id),
        false
    ));
    assert!(!can_accept_drop(
        &lib_many_ok,
        &Zone::SideFuncButton(QueryFunc::Id),
        false
    ));
    assert!(!can_accept_drop(
        &many_types,
        &Zone::SideFuncButton(QueryFunc::Id),
        false
    ));
    assert!(can_accept_drop(
        &lib_proj,
        &Zone::SideFuncButton(QueryFunc::Count),
        false
    ));
    assert!(can_accept_drop(
        &lib_type,
        &Zone::SideFuncButton(QueryFunc::Count),
        false
    ));
    assert!(can_accept_drop(
        &lib_many_ok,
        &Zone::SideFuncButton(QueryFunc::Count),
        false
    ));
    assert!(can_accept_drop(
        &many_types,
        &Zone::SideFuncButton(QueryFunc::Count),
        false
    ));
    assert!(!can_accept_drop(
        &items,
        &Zone::SideFuncButton(QueryFunc::Count),
        false
    ));
    assert!(can_accept_drop(&cut_op, &Zone::Trash, false));
    assert!(can_accept_drop(&cut_op, &Zone::Query, false));
}

#[test]
fn drop_helpers_cover_side_filter_stage_and_cut() {
    let proj = parse_tag("project:selector").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let many = vec![proj.clone(), todo.clone()];

    assert_eq!(
        side_tag_drop_action(
            &Payload::Tag(proj.clone(), Origin::Library),
            true
        ),
        Some(SideTagAction::Attach(vec![proj.clone()]))
    );
    assert_eq!(
        side_tag_drop_action(
            &Payload::Tag(todo.clone(), Origin::Inspector),
            false
        ),
        Some(SideTagAction::Untag(vec![todo.clone()]))
    );
    assert_eq!(
        side_tag_drop_action(
            &Payload::Tags(many.clone(), Origin::Library),
            false
        ),
        Some(SideTagAction::Ignore)
    );
    assert_eq!(
        payload_query_with(&Payload::Tags(many, Origin::Library), |_| None)
            .as_deref(),
        Some("project:selector & status:todo")
    );
    assert_eq!(
        side_filter_drop_target(
            &Payload::Type(TagType::from("status"), Origin::Library),
            &Zone::SideFinder,
        ),
        Some("status:".into())
    );
    assert_eq!(
        staged_payload_id(&Payload::Tag(proj, Origin::Staged(8))),
        Some(8)
    );
    assert_eq!(
        cut_type_payload_id(&Payload::CutOperand("sum(size:)".into(), 12)),
        Some(12)
    );
    assert!(!should_auto_demote_stage_drop(&Zone::Stage));
    assert!(should_auto_demote_stage_drop(&Zone::Query));
    assert!(!should_auto_clear_finder_drop(&Zone::SideFinder));
    assert!(should_auto_clear_finder_drop(&Zone::Query));

    let def_tag = DefDragItem::Tag {
        id: ItemId::Stored(10),
        tag: parse_tag("project:selector").unwrap(),
    };
    let def_type = DefDragItem::Type {
        id: ItemId::Stored(20),
        tag_type: TagType::from("mood"),
    };
    let target_normal = DropItemTarget::Normal(ItemId::Stored(2));
    let target_tag_self = DropItemTarget::TagDef {
        id: ItemId::Stored(10),
        tag: parse_tag("project:selector").unwrap(),
    };
    let target_tag_other = DropItemTarget::TagDef {
        id: ItemId::Stored(11),
        tag: parse_tag("status:todo").unwrap(),
    };
    assert!(can_accept_drop(
        &Payload::DefItems(vec![def_tag.clone()]),
        &Zone::Item(target_normal.clone()),
        false
    ));
    assert!(!can_accept_drop(
        &Payload::DefItems(vec![def_type.clone()]),
        &Zone::Item(target_normal),
        false
    ));
    assert!(!can_accept_drop(
        &Payload::DefItems(vec![def_tag.clone()]),
        &Zone::Item(target_tag_self),
        false
    ));
    assert!(can_accept_drop(
        &Payload::DefItems(vec![def_tag, def_type]),
        &Zone::Item(target_tag_other),
        false
    ));
}

#[test]
fn stage_items_zone_accepts_disjoint_items_and_routes_decal_list() {
    let i1 = ItemId::Stored(1);
    let i2 = ItemId::Stored(2);
    let i3 = ItemId::Stored(3);
    let z_stage = Zone::StageItems {
        stage_id: 42,
        ids: vec![i2, i3],
    };
    assert!(can_accept_drop(&Payload::Items(vec![i1]), &z_stage, false));
    assert!(can_accept_drop(
        &Payload::Items(vec![i1, i2]),
        &z_stage,
        false
    ));
    assert!(can_accept_drop(
        &Payload::StagedItems(99, vec![i1]),
        &z_stage,
        false
    ));
    assert!(!can_accept_drop(
        &Payload::StagedItems(42, vec![i1]),
        &z_stage,
        false
    ));
    assert!(!can_accept_drop(
        &Payload::Items(vec![i2, i3]),
        &z_stage,
        false
    ));
    assert!(!can_accept_drop(&Payload::Items(vec![]), &z_stage, false));
    assert!(should_auto_demote_stage_drop(&z_stage));

    let res = resolve_drop(
        Payload::StagedItems(99, vec![i1, i2]),
        &z_stage,
        QueryFunc::Id,
        |_| None,
    )
    .expect("stage stack-to-stack decal");
    assert_eq!(
        res.action,
        DropAction::DecalItemList {
            from: vec![i1, i2],
            to: vec![i3],
        }
    );
    assert_eq!(res.demote_stage, Some(99));

    let tag = parse_tag("project:selector").unwrap();
    let tag_res = resolve_drop(
        Payload::Tag(tag.clone(), Origin::Library),
        &z_stage,
        QueryFunc::Id,
        |_| None,
    )
    .expect("tag onto stage items");
    assert_eq!(
        tag_res.action,
        DropAction::AttachTags {
            target: AttachTarget::Explicit(vec![i2, i3]),
            tags: vec![tag],
        }
    );
}

mod drop_plan {
    use super::super::{drop_branches, merged, Branch};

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
        assert!(plan("extension:*").is_empty());
        assert!(plan("size:100").is_empty());
    }

    #[test]
    fn relocate_query_tags_are_droppable_for_add_only() {
        let [b1] = &plan("parentdir:/tmp/dst")[..] else {
            panic!("expected one branch");
        };
        assert_eq!(texts(&b1.add), ["parentdir:/tmp/dst"]);
        assert!(b1.remove.is_empty());

        let [b2] = &plan("extension:rs")[..] else {
            panic!("expected one branch");
        };
        assert_eq!(texts(&b2.add), ["extension:rs"]);
        assert!(b2.remove.is_empty());

        let [b3] = &plan("parentdir:/tmp/dst & project:a")[..] else {
            panic!("expected one branch");
        };
        assert_eq!(texts(&b3.add), ["parentdir:/tmp/dst", "project:a"]);
        assert!(b3.remove.is_empty());

        let [b4] = &plan("project:a - parentdir:/tmp/dst")[..] else {
            panic!("expected one branch");
        };
        assert_eq!(texts(&b4.add), ["project:a"]);
        assert!(b4.remove.is_empty());

        assert!(plan("extension: :^= rs").is_empty());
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

#[test]
fn missing_and_merge_selection_ids_dedup_and_preserve_order() {
    use ttfm::{Item, ItemKind};

    use super::{merge_selection_ids, missing_item_ids};

    let loaded = vec![
        Item::new_empty(ItemId::Stored(1), ItemKind::File),
        Item::new_empty(ItemId::Stored(2), ItemKind::File),
    ];
    let wanted = [
        ItemId::Stored(2),
        ItemId::Stored(3),
        ItemId::Stored(3),
        ItemId::Stored(4),
    ];
    assert_eq!(
        missing_item_ids(&loaded, &wanted),
        vec![ItemId::Stored(3), ItemId::Stored(4)]
    );
    assert!(missing_item_ids(&loaded, &[ItemId::Stored(1)]).is_empty());

    let merged = merge_selection_ids(
        &[ItemId::Stored(1), ItemId::Stored(2)],
        &[ItemId::Stored(2), ItemId::Stored(3), ItemId::Stored(4)],
    );
    assert_eq!(
        merged,
        vec![
            ItemId::Stored(1),
            ItemId::Stored(2),
            ItemId::Stored(3),
            ItemId::Stored(4),
        ]
    );
}

#[test]
fn side_at_accepts_inspector_removable_tags_and_resolves_reorder_action() {
    let todo = parse_tag("status:todo").unwrap();
    let proj = parse_tag("project:selector").unwrap();
    let size = parse_tag("size:100").unwrap();
    let ordered = vec![TagType::from("project"), TagType::from("status")];
    let zone = Zone::SideAt {
        ordered_types: ordered.clone(),
        insert_before: 0,
    };

    let ins_todo = Payload::Tag(todo.clone(), Origin::Inspector);
    let ins_size = Payload::Tag(size, Origin::Inspector);
    let lib_proj = Payload::Tag(proj, Origin::Library);
    let ins_many = Payload::Tags(vec![todo.clone()], Origin::Inspector);

    assert!(can_accept_drop(&ins_todo, &zone, true));
    assert!(can_accept_drop(&ins_many, &zone, true));
    assert!(!can_accept_drop(&ins_todo, &zone, false));
    assert!(!can_accept_drop(&ins_size, &zone, true));
    assert!(!can_accept_drop(&lib_proj, &zone, true));

    let res = resolve_drop(ins_todo, &zone, QueryFunc::Id, |_| None).unwrap();
    assert_eq!(
        res.action,
        DropAction::UntagAndReorderType {
            tags: vec![todo],
            ordered_types: ordered,
            insert_before: 0,
        }
    );
    assert!(!super::should_auto_clear_finder_drop(&zone));

    let done = parse_tag("status:done").unwrap();
    let ordered_tags = vec![done, parse_tag("status:todo").unwrap()];
    let tag_zone = Zone::SideTagAt {
        ordered_tags: ordered_tags.clone(),
        insert_before: 0,
    };
    let ins_todo2 =
        Payload::Tag(parse_tag("status:todo").unwrap(), Origin::Inspector);
    assert!(can_accept_drop(&ins_todo2, &tag_zone, true));
    assert!(!can_accept_drop(&ins_todo2, &tag_zone, false));
    assert!(!super::should_auto_clear_finder_drop(&tag_zone));
    let res_tag =
        resolve_drop(ins_todo2, &tag_zone, QueryFunc::Id, |_| None).unwrap();
    assert_eq!(
        res_tag.action,
        DropAction::UntagAndReorderTag {
            tags: vec![parse_tag("status:todo").unwrap()],
            ordered_tags,
            insert_before: 0,
        }
    );
}
