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
    SECONDS_PER_DAY, TAG_RANK_BOOST, TAG_RANK_UPDATED_AT,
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

    // Boost twice: rank 1 -> 2 -> 3, boost 1 -> 2.
    apply_edit_rank_boost(&db, &[id], t0).unwrap();
    apply_edit_rank_boost(&db, &[id], t0 + 60).unwrap();
    let boosted = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(boosted.rank, 3);
    assert_eq!(boosted.get_tag_value(TAG_RANK_BOOST).as_deref(), Some("2"));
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

    // Decay after 1 day: rank 3 -> 2, boost 2 -> 1.
    let decayed_1 = decay_rank_boosts(&db, t0 + 60 + SECONDS_PER_DAY).unwrap();
    assert_eq!(decayed_1, 1);
    let after_1 = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(after_1.rank, 2);
    assert_eq!(after_1.get_tag_value(TAG_RANK_BOOST).as_deref(), Some("1"));

    // Decay after another 5 days: clamped to boost 1 -> rank 1, both tags removed.
    let decayed_2 =
        decay_rank_boosts(&db, t0 + 60 + 6 * SECONDS_PER_DAY).unwrap();
    assert_eq!(decayed_2, 1);
    let after_2 = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(after_2.rank, 1);
    assert!(after_2.get_tag_value(TAG_RANK_BOOST).is_none());
    assert!(after_2.get_tag_value(TAG_RANK_UPDATED_AT).is_none());

    // Cap at 14: set rank 13 -> boost to 14 -> further boost leaves rank 14 untouched.
    db.edit_noconfirm(&id_query(&[id]), Some("rank:13"), QueryType::Tag)
        .unwrap();
    apply_edit_rank_boost(&db, &[id], t0).unwrap();
    let at_cap = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(at_cap.rank, EDIT_RANK_CAP);
    assert_eq!(at_cap.get_tag_value(TAG_RANK_BOOST).as_deref(), Some("1"));
    apply_edit_rank_boost(&db, &[id], t0 + 10).unwrap();
    let still_cap = db.items(&id_query(&[id])).unwrap().pop().unwrap();
    assert_eq!(still_cap.rank, EDIT_RANK_CAP);
    assert_eq!(
        still_cap.get_tag_value(TAG_RANK_BOOST).as_deref(),
        Some("1")
    );

    // Decay from rank 0 + boost 1 returns to rank 0.
    let zero_ids =
        run_plan(&db, &build_create_spec(&star[0], &CreateChoice::Item, "z"));
    let zid = zero_ids[0];
    db.edit_noconfirm(&id_query(&[zid]), Some("rank:0"), QueryType::Tag)
        .unwrap();
    apply_edit_rank_boost(&db, &[zid], t0).unwrap();
    assert_eq!(db.items(&id_query(&[zid])).unwrap()[0].rank, 1);
    decay_rank_boosts(&db, t0 + SECONDS_PER_DAY).unwrap();
    let z_done = db.items(&id_query(&[zid])).unwrap().pop().unwrap();
    assert_eq!(z_done.rank, 0);
    assert!(z_done.get_tag_value(TAG_RANK_BOOST).is_none());
}
