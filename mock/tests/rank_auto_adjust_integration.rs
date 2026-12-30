use std::fs;

use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};
use ttfm::{ItemKind, TagType, TypedTag};

use super::helpers::AlwaysConfirm;
use crate::browser::prefs::{card_display_tags, select_icon_tag, ItemIconMode};
use crate::domain::db::{Db, TagCursor, TagFilter};
use crate::domain::rank_adjust::{
    apply_edit_rank_boost, decay_rank_boosts, format_utc_timestamp,
    parse_utc_timestamp, CREATED_ITEM_RANK, CREATED_TYPE_RANK, EDIT_RANK_CAP,
    RANK_UNIT, SECONDS_PER_DAY, TAG_RANK_BOOST, TAG_RANK_UPDATED_AT,
};
use crate::domain::tags::id_query;
use crate::operations::new_item::{
    build_create_spec, plan_creation_branches, CreateChoice, CreateExecPlan,
};
use crate::operations::templates::discover_templates_in;
use crate::test_support::TempHome;

fn run_plan(db: &Db, plan: &CreateExecPlan) -> Vec<ttfm::types::ItemId> {
    let mut prompt = AlwaysConfirm;
    let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
    match plan {
        CreateExecPlan::Single { search, edit } => {
            db.edit_with_options(
                search,
                edit.as_deref(),
                QueryType::Tag,
                opts,
                &mut prompt,
            )
            .unwrap()
            .edited_items
        }
        CreateExecPlan::TemplateIntoDir {
            temp_edit,
            target_path,
        } => {
            let created = db
                .edit_with_options(
                    "new:::",
                    Some(temp_edit),
                    QueryType::Tag,
                    opts.clone(),
                    &mut prompt,
                )
                .unwrap();
            let id = created.edited_items[0];
            let escaped = target_path.to_string_lossy().replace('"', "\\\"");
            db.edit_with_options(
                &id_query(&[id]),
                Some(&format!("path:\"{escaped}\"")),
                QueryType::Tag,
                opts,
                &mut prompt,
            )
            .unwrap();
            vec![id]
        }
    }
}

fn collect_all_pages(
    mut fetch: impl FnMut(TagCursor) -> crate::domain::db::Page<TypedTag>,
) -> Vec<TypedTag> {
    let mut out = Vec::new();
    let mut cursor = Some(TagCursor::default());
    while let Some(at) = cursor {
        let page = fetch(at);
        out.extend(page.entries);
        cursor = page.next;
    }
    out
}

#[test]
fn user_created_items_files_templates_and_defs_get_rank_one_unless_explicit() {
    let db = Db::with_samples().unwrap();
    let tpl_dir = TempHome::new("rank-tpl");
    fs::write(tpl_dir.join("tpl.md"), "# tpl").unwrap();
    let tpl = discover_templates_in(&tpl_dir).pop().unwrap();
    let out_dir = TempHome::new("rank-out");
    let _ = db.register(&[out_dir.to_path_buf()]).unwrap();

    let star = plan_creation_branches("*:*").unwrap();
    let item_ids =
        run_plan(&db, &build_create_spec(&star[0], &CreateChoice::Item, "a"));
    assert_eq!(
        db.items(&id_query(&item_ids)).unwrap()[0].rank,
        CREATED_ITEM_RANK
    );

    let if_ids = run_plan(
        &db,
        &build_create_spec(&star[0], &CreateChoice::TextFile, "b.txt"),
    );
    assert_eq!(
        db.items(&id_query(&if_ids)).unwrap()[0].rank,
        CREATED_ITEM_RANK
    );

    let dir_q = format!("parentdir:\"{}\"", out_dir.display());
    let dir_b = plan_creation_branches(&dir_q).unwrap();
    let file_ids = run_plan(
        &db,
        &build_create_spec(&dir_b[0], &CreateChoice::TextFile, "c.txt"),
    );
    assert_eq!(
        db.items(&id_query(&file_ids)).unwrap()[0].rank,
        CREATED_ITEM_RANK
    );

    let tpl_ids = run_plan(
        &db,
        &build_create_spec(&dir_b[0], &CreateChoice::Template(tpl), "d.md"),
    );
    assert_eq!(
        db.items(&id_query(&tpl_ids)).unwrap()[0].rank,
        CREATED_ITEM_RANK
    );

    // Explicit rank:5 in query must not be overwritten by rank:1.
    let explicit = plan_creation_branches("rank:5").unwrap();
    let exp_ids = run_plan(
        &db,
        &build_create_spec(&explicit[0], &CreateChoice::Item, "explicit"),
    );
    assert_eq!(db.items(&id_query(&exp_ids)).unwrap()[0].rank, 5);

    // Tag and Type definitions created by user get rank 1.
    let tag = TypedTag::new("project", "ranked_tag");
    assert!(db.create_tag(&tag).unwrap());
    let tag_item = db.find_tag_item(&tag).unwrap();
    assert_eq!(tag_item.item_kind, ItemKind::Tag);
    assert_eq!(tag_item.rank, CREATED_ITEM_RANK);

    let ty = TagType::from("ranked_type");
    assert!(db.create_type(&ty).unwrap());
    let ty_item = db.find_type_item(&ty).unwrap();
    assert_eq!(ty_item.item_kind, ItemKind::Type);
    assert_eq!(ty_item.rank, CREATED_TYPE_RANK);
}

#[test]
fn edit_boost_caps_at_14_classifies_as_system_and_decays_daily_to_zero() {
    let db = Db::with_samples().unwrap();
    let t0 = 1_760_000_000_i64; // fixed UTC reference

    // Fresh item starts at rank 1.
    let star = plan_creation_branches("*:*").unwrap();
    let ids =
        run_plan(&db, &build_create_spec(&star[0], &CreateChoice::Item, "m"));
    let id = ids[0];

    // Add a regular user tag to verify card_display_tags/select_icon_tag ignore selector_*.
    db.edit_noconfirm(
        &id_query(&[id]),
        Some("project:visible"),
        QueryType::Tag,
    )
    .unwrap();

    // Boost twice: rank 1r -> 2r -> 3r, boost 1r -> 2r.
    apply_edit_rank_boost(&db, &[id], t0).unwrap();
    apply_edit_rank_boost(&db, &[id], t0 + 60).unwrap();
    let boosted = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(boosted.rank, 3 * RANK_UNIT);
    assert_eq!(
        boosted.get_tag_value(TAG_RANK_BOOST).as_deref(),
        Some("2000")
    );
    let updated_raw = boosted.get_tag_value(TAG_RANK_UPDATED_AT).unwrap();
    assert_eq!(parse_utc_timestamp(&updated_raw), Some(t0 + 60));
    assert_eq!(updated_raw, format_utc_timestamp(t0 + 60));

    // Selector tags belong in System page, NOT User page, and are not prioritized on cards.
    let filter = TagFilter::default();
    let user_tags = collect_all_pages(|c| db.user_tag_page(&filter, c));
    let sys_tags = collect_all_pages(|c| db.system_tag_page(&filter, c));
    assert!(!user_tags
        .iter()
        .any(|t| t.tag_type().as_str().starts_with("selector_")));
    assert!(sys_tags
        .iter()
        .any(|t| t.tag_type().as_str() == TAG_RANK_BOOST));
    assert!(sys_tags
        .iter()
        .any(|t| t.tag_type().as_str() == TAG_RANK_UPDATED_AT));
    let card_tags = card_display_tags(&boosted, 2);
    assert!(
        card_tags
            .iter()
            .any(|t| *t == TypedTag::new("project", "visible")),
        "{card_tags:?}"
    );
    assert!(
        card_tags
            .iter()
            .all(|t| !t.tag_type().as_str().starts_with("selector_")),
        "{card_tags:?}"
    );
    assert_eq!(
        select_icon_tag(&boosted, &ItemIconMode::Top, |t| {
            if t.tag_type().as_str().starts_with("selector_")
                || t.tag_type().as_str() == "project"
            {
                Some(5)
            } else {
                Some(1)
            }
        }),
        Some(TypedTag::new("project", "visible"))
    );

    // Decay after 1 day: rank 3r -> 2r, boost 2r -> 1r.
    let decayed_1 = decay_rank_boosts(&db, t0 + 60 + SECONDS_PER_DAY).unwrap();
    assert_eq!(decayed_1, 1);
    let after_1 = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(after_1.rank, 2 * RANK_UNIT);
    assert_eq!(
        after_1.get_tag_value(TAG_RANK_BOOST).as_deref(),
        Some("1000")
    );

    // Decay after another 5 days: clamped to boost 1r -> rank 1r, tags removed.
    let decayed_2 =
        decay_rank_boosts(&db, t0 + 60 + 6 * SECONDS_PER_DAY).unwrap();
    assert_eq!(decayed_2, 1);
    let after_2 = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(after_2.rank, RANK_UNIT);
    assert!(after_2.get_tag_value(TAG_RANK_BOOST).is_none());
    assert!(after_2.get_tag_value(TAG_RANK_UPDATED_AT).is_none());

    // Cap at 14r: set rank 13r -> boost to 14r -> further boost leaves 14r.
    db.edit_noconfirm(
        &id_query(&[id]),
        Some(&format!("rank:{}", 13 * RANK_UNIT)),
        QueryType::Tag,
    )
    .unwrap();
    apply_edit_rank_boost(&db, &[id], t0).unwrap();
    let at_cap = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(at_cap.rank, EDIT_RANK_CAP);
    assert_eq!(
        at_cap.get_tag_value(TAG_RANK_BOOST).as_deref(),
        Some("1000")
    );
    apply_edit_rank_boost(&db, &[id], t0 + 10).unwrap();
    let still_cap = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(still_cap.rank, EDIT_RANK_CAP);
    assert_eq!(
        still_cap.get_tag_value(TAG_RANK_BOOST).as_deref(),
        Some("1000")
    );

    // Decay from rank 0 + boost 1r returns to rank 0.
    let zero_ids =
        run_plan(&db, &build_create_spec(&star[0], &CreateChoice::Item, "z"));
    let zid = zero_ids[0];
    db.edit_noconfirm(&id_query(&[zid]), Some("rank:0"), QueryType::Tag)
        .unwrap();
    apply_edit_rank_boost(&db, &[zid], t0).unwrap();
    assert_eq!(db.items(&id_query(&[zid])).unwrap()[0].rank, RANK_UNIT);
    decay_rank_boosts(&db, t0 + SECONDS_PER_DAY).unwrap();
    let z_done = db.items(&id_query(&[zid])).unwrap().pop().unwrap();
    assert_eq!(z_done.rank, 0);
    assert!(z_done.get_tag_value(TAG_RANK_BOOST).is_none());
}

#[test]
fn db_set_type_ranks_persists_custom_and_builtin_type_ranks() {
    let db = Db::with_samples().unwrap();
    assert_eq!(db.type_rank(&TagType::from("size")), 8_000);
    assert_eq!(db.type_rank(&TagType::from("mtime")), 7_000);
    assert_eq!(db.type_rank(&TagType::from("parentdir")), 6_000);
    assert_eq!(db.type_rank(&TagType::from("project")), 11_000);

    let project = TagType::from("project");
    let mtime = TagType::from("mtime");
    db.set_type_ranks(&[(project.clone(), 15_000), (mtime.clone(), 16_000)])
        .unwrap();

    assert_eq!(db.type_rank(&project), 15_000);
    assert_eq!(db.type_rank(&mtime), 16_000);

    let page = db.all_type_entry_page_with_seed(
        &TagFilter::default(),
        TagCursor::default(),
        None,
    );
    let mtime_pos = page
        .entries
        .iter()
        .position(|e| e.tag_type == mtime)
        .expect("mtime must appear in type page");
    let project_pos = page
        .entries
        .iter()
        .position(|e| e.tag_type == project)
        .expect("project must appear in type page");
    assert!(
        mtime_pos < project_pos,
        "mtime (16r) must precede project (15r)"
    );

    db.set_type_ranks(&[(mtime.clone(), 12_000)]).unwrap();
    assert_eq!(db.type_rank(&mtime), 12_000);
}

#[test]
fn rank_boost_replace_strategy_and_single_query_focus_attach_and_rename() {
    use std::rc::Rc;

    use crate::app::{App, Msg};

    let db = Db::with_samples().unwrap();
    let home = TempHome::new("rank-single-query");
    let t0 = 1_760_000_000_i64;
    let readme = db
        .items("name:README.md")
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    // First boost sets initial boost tags; second boost configures
    // strategy:replace; third boost must take exactly 1 write (no Untag).
    apply_edit_rank_boost(&db, &[readme.id], t0).unwrap();
    apply_edit_rank_boost(&db, &[readme.id], t0 + 60).unwrap();
    assert!(db.has_rank_boost_replace_strategy());

    let item_before_third = db.items(&id_query(&[readme.id])).unwrap();
    db.reset_write_query_count();
    db.reset_search_query_count();
    crate::domain::rank_adjust::apply_edit_rank_boost_items(
        &db,
        &item_before_third,
        t0 + 120,
    )
    .unwrap();
    assert_eq!(db.write_query_count(), 1);
    assert_eq!(db.search_query_count(), 0);
    let after_third = db.items(&id_query(&[readme.id])).unwrap().pop().unwrap();
    let boost_entries: Vec<_> = after_third
        .tags
        .entries
        .iter()
        .filter(|e| e.typed_tag.tag_type().as_str() == TAG_RANK_BOOST)
        .collect();
    assert_eq!(boost_entries.len(), 1);
    assert_eq!(boost_entries[0].typed_tag.label.as_str(), "3000");

    // In App focus mode: attaching a new tag uses 1 write (tag + rank boost).
    crate::on_gtk_thread(move || {
        let db = Rc::new(db);
        let mut app = App::new_for_test(db.clone(), &home);
        app.focus_on(vec![readme.id]);
        app.refresh();

        let prev_rank = app.found(&[readme.id])[0].rank;
        db.reset_write_query_count();
        app.attach(&[readme.id], TypedTag::new("project", "single_q"))
            .unwrap();
        app.refresh();
        assert_eq!(db.write_query_count(), 1);
        let updated = app.found(&[readme.id]).pop().unwrap();
        assert_eq!(updated.rank, prev_rank + RANK_UNIT);

        // Re-attaching an already-present tag must not boost rank.
        let rank_before_dup = updated.rank;
        app.attach(&[readme.id], TypedTag::new("project", "single_q"))
            .unwrap();
        app.refresh();
        assert_eq!(app.found(&[readme.id])[0].rank, rank_before_dup);

        // Renaming focused item uses 1 write (name + rank boost).
        db.reset_write_query_count();
        app.handle(Msg::RenameFocusedItem(
            readme.id,
            "README_renamed.md".to_string(),
        ))
        .unwrap();
        app.refresh();
        assert_eq!(db.write_query_count(), 1);
        assert_eq!(
            app.found(&[readme.id])[0].rank,
            rank_before_dup + RANK_UNIT
        );

        // Stage an item to verify deleted == 0 skips drop_missing_staged_items
        // and attaching/untagging a defined tag preserves right-pane library.
        let known_tag = TypedTag::new("project", "defined_fast");
        assert!(db.create_tag(&known_tag).unwrap());
        app.reload().unwrap();
        app.refresh();
        app.stage(crate::stage::Staged::Items(vec![
            crate::stage::StagedItem::new(readme.id, "README".into(), false),
        ]));

        let epoch_before = app.tags_epoch;
        db.reset_write_query_count();
        db.reset_search_query_count();
        db.reset_tag_query_count();
        app.attach(&[readme.id], known_tag.clone()).unwrap();
        app.refresh();
        assert_eq!(db.write_query_count(), 1);
        assert_eq!(db.search_query_count(), 1);
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(app.tags_epoch, epoch_before);

        db.reset_search_query_count();
        db.reset_tag_query_count();
        app.edit_tags(&[readme.id], &[], &[known_tag.clone()])
            .unwrap();
        assert!(!app.modal.is_open());
        app.refresh();
        assert!(!app.found(&[readme.id])[0]
            .tags
            .entries
            .iter()
            .any(|e| e.typed_tag == known_tag));
        assert_eq!(db.search_query_count(), 1);
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(app.tags_epoch, epoch_before);
    });
}
