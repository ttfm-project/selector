use ttfm::types::ItemId;
use ttfm::{TagType, TypedTag};

use super::{
    dragged_stage_height, is_collapsed_stage_visible, rects_overlap,
    should_clear_stage_hover_mute, stage_expanded_height,
    stage_temp_rank_class, staged_for_focus, tags_or_query, tags_query,
    types_or_query, visible_stage_chip_count, Rect, StageClickOutcome,
    StageShelf, Staged, TagSelection, STAGE_RANK_INITIAL, STAGE_RANK_MAX,
};
use crate::model::dnd::{Origin, Payload};
use crate::model::tags::parse_tag;

fn tag(text: &str) -> ttfm::TypedTag {
    parse_tag(text).unwrap()
}

#[test]
fn staged_formats_single_stack_filter_and_payloads() {
    let single_item = Staged::single_item(ItemId::Stored(1), "a.rs".into());
    assert!(!single_item.is_stack());
    assert_eq!(single_item.text(), "a.rs");
    assert_eq!(
        single_item.payload(0),
        Payload::StagedItems(0, vec![ItemId::Stored(1)])
    );

    let item_stack = Staged::Items(vec![
        (ItemId::Stored(1), "alpha.rs".into()),
        (ItemId::Stored(2), "beta.rs".into()),
        (ItemId::Stored(3), "gamma.rs".into()),
    ]);
    assert!(item_stack.is_stack());
    assert_eq!(item_stack.text(), "alpha.rs (+2)");
    assert_eq!(item_stack.tooltip(), "alpha.rs\nbeta.rs\ngamma.rs");
    assert!(item_stack.matches_filter(""));
    assert!(item_stack.matches_filter("BETA"));
    assert!(!item_stack.matches_filter("delta"));
    assert_eq!(
        item_stack.payload(1),
        Payload::StagedItems(
            1,
            vec![ItemId::Stored(1), ItemId::Stored(2), ItemId::Stored(3)],
        )
    );

    let single_tag = Staged::single_tag(tag("status:todo"));
    assert!(!single_tag.is_stack());
    assert_eq!(single_tag.text(), "status:todo");
    assert!(single_tag.matches_filter("TODO"));
    assert_eq!(
        single_tag.payload(2),
        Payload::Tag(tag("status:todo"), Origin::Staged(2))
    );

    let tag_stack =
        Staged::Tags(vec![tag("status:todo"), tag("project:selector")]);
    assert!(tag_stack.is_stack());
    assert_eq!(tag_stack.text(), "status:todo (+1)");
    assert!(tag_stack.matches_filter("selector"));
    assert_eq!(
        tag_stack.payload(3),
        Payload::Tags(
            vec![tag("status:todo"), tag("project:selector")],
            Origin::Staged(3),
        )
    );

    let kind = Staged::single_type(TagType::from("project"));
    assert!(!kind.is_stack());
    assert_eq!(kind.text(), "project:");
    assert!(kind.matches_filter("proj"));
    assert_eq!(kind.compact_parts(), None);
    assert_eq!(
        kind.payload(4),
        Payload::Type(TagType::from("project"), Origin::Staged(4))
    );

    let type_stack =
        Staged::Types(vec![TagType::from("project"), TagType::from("status")]);
    assert!(type_stack.is_stack());
    assert_eq!(type_stack.text(), "project: (+1)");
    assert_eq!(type_stack.tooltip(), "project:\nstatus:");
    assert!(type_stack.matches_filter("STAT"));
    assert_eq!(
        type_stack.payload(5),
        Payload::Types(
            vec![TagType::from("project"), TagType::from("status")],
            Origin::Staged(5),
        )
    );

    assert_eq!(
        single_item.compact_parts(),
        Some((None, "a.rs".into(), None))
    );
    assert_eq!(
        item_stack.compact_parts(),
        Some((None, "alpha.rs".into(), Some(" (+2)".into())))
    );
    assert_eq!(
        single_tag.compact_parts(),
        Some((Some("status:".into()), "todo".into(), None))
    );
    assert_eq!(
        tag_stack.compact_parts(),
        Some((Some("status:".into()), "todo".into(), Some(" (+1)".into())))
    );

    let sized =
        Staged::single_tag(TypedTag::new(ttfm::types::SType::Size, 1500_i64));
    assert_eq!(sized.text(), "size:1.50KB");
    assert_eq!(sized.tooltip(), "size:1.50KB");
    assert_eq!(
        sized.compact_parts(),
        Some((Some("size:".into()), "1.50KB".into(), None))
    );
    assert!(sized.matches_filter("1.50kb"));
}

#[test]
fn stage_shelf_tracks_explicit_temp_updates_history_and_promote() {
    let mut shelf = StageShelf::default();
    assert_eq!(shelf.push_explicit(Staged::Items(Vec::new())), None);

    // Expanding selection updates active temp entry in place.
    shelf.sync_selected_items(vec![(ItemId::Stored(1), "a.rs".into())]);
    assert_eq!(shelf.temp().len(), 1);
    let active_id = shelf.temp()[0].id;
    shelf.sync_selected_items(vec![
        (ItemId::Stored(1), "a.rs".into()),
        (ItemId::Stored(2), "b.rs".into()),
    ]);
    assert_eq!(shelf.temp().len(), 1);
    assert_eq!(shelf.temp()[0].id, active_id);
    assert_eq!(shelf.temp()[0].staged.text(), "a.rs (+1)");

    // Clearing selection keeps history in temp; new selection prepends.
    shelf.sync_selected_items(Vec::new());
    assert_eq!(shelf.temp().len(), 1);
    shelf.sync_selected_items(vec![(ItemId::Stored(3), "c.rs".into())]);
    assert_eq!(shelf.temp().len(), 2);
    assert_eq!(shelf.temp()[0].staged.text(), "c.rs");
    assert_eq!(shelf.temp()[1].staged.text(), "a.rs (+1)");

    // Promote moves entry from temp to explicit without duplicating.
    assert!(shelf.promote_by_id(active_id));
    assert!(!shelf.promote_by_id(active_id));
    assert_eq!(shelf.explicit().len(), 1);
    assert_eq!(shelf.explicit()[0].id, active_id);
    assert_eq!(shelf.temp().len(), 1);

    // Tag selection deduplicates against explicit and updates in place.
    shelf.sync_selected_tags(vec![tag("status:todo")]);
    let tag_id = shelf.temp()[0].id;
    shelf.sync_selected_tags(vec![tag("status:todo"), tag("project:selector")]);
    assert_eq!(shelf.temp()[0].id, tag_id);
    assert_eq!(shelf.temp()[0].staged.text(), "status:todo (+1)");

    // Member removal and item pruning across both lists.
    assert_eq!(
        shelf.remove_member_by_id(active_id, 0).as_deref(),
        Some("a.rs")
    );
    assert_eq!(shelf.explicit()[0].staged.text(), "b.rs");
    assert_eq!(
        shelf.staged_item_ids(),
        vec![ItemId::Stored(2), ItemId::Stored(3)]
    );
    shelf.retain_existing_items(&[ItemId::Stored(3)]);
    assert!(shelf.explicit().is_empty());
    assert_eq!(shelf.staged_item_ids(), vec![ItemId::Stored(3)]);

    // Type selection deduplicates against explicit and updates in place.
    shelf.sync_selected_types(vec![TagType::from("project")]);
    let type_id = shelf.temp()[0].id;
    shelf.sync_selected_types(vec![
        TagType::from("project"),
        TagType::from("status"),
    ]);
    assert_eq!(shelf.temp()[0].id, type_id);
    assert_eq!(shelf.temp()[0].staged.text(), "project: (+1)");
    assert_eq!(
        shelf.remove_by_id(type_id).as_deref(),
        Some("project: (+1)")
    );

    assert_eq!(
        shelf.remove_by_id(tag_id).as_deref(),
        Some("status:todo (+1)")
    );
    assert!(shelf.get(tag_id).is_none());
}

#[test]
fn tags_query_joins_with_ampersand_and_quotes_spaces() {
    let tags = vec![tag("status:todo"), tag("project:\"two words\"")];
    assert_eq!(tags_query(&tags), "status:todo & project:\"two words\"");
}

#[test]
fn tag_selection_handles_rubberband_drag_targets_retain_and_clear() {
    let mut sel = TagSelection::default();
    assert!(sel.is_empty());

    sel.set_from_drag(&[tag("a:1")], &[tag("c:3"), tag("d:4")]);
    assert_eq!(sel.items(), &[tag("a:1"), tag("c:3"), tag("d:4")]);
    assert!(sel.contains(&tag("c:3")));
    assert_eq!(
        sel.drag_targets(&tag("a:1")),
        &[tag("a:1"), tag("c:3"), tag("d:4")]
    );
    assert_eq!(sel.drag_targets(&tag("b:2")), &[tag("b:2")]);

    sel.retain_in(&[tag("a:1"), tag("c:3")]);
    assert_eq!(sel.items(), &[tag("a:1"), tag("c:3")]);

    sel.select_single(tag("b:2"));
    assert_eq!(sel.items(), &[tag("b:2")]);

    sel.clear();
    assert!(sel.is_empty());

    sel.select_single(tag("a:1"));
    assert_eq!(sel.items(), &[tag("a:1")]);
}

#[test]
fn rects_overlap_detects_intersection() {
    let a = Rect {
        left: 10.0,
        top: 20.0,
        right: 50.0,
        bottom: 40.0,
    };
    let b = Rect {
        left: 45.0,
        top: 35.0,
        right: 80.0,
        bottom: 60.0,
    };
    let far = Rect {
        left: 100.0,
        top: 100.0,
        right: 120.0,
        bottom: 120.0,
    };
    assert!(rects_overlap(a, b));
    assert!(!rects_overlap(a, far));
}

#[test]
fn visible_stage_chip_count_hides_overflow_without_shrinking() {
    assert_eq!(visible_stage_chip_count(&[], 6, 200), 0);
    assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 0), 3);
    assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 166), 2);
    assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 165), 1);
    assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 252), 3);
    assert_eq!(visible_stage_chip_count(&[80, 80, 80], 6, 50), 0);
}

#[test]
fn stage_temp_rank_class_maps_ranks_from_seven_to_fifteen() {
    for rank in 0..=6 {
        assert!(!is_collapsed_stage_visible(rank));
        assert_eq!(stage_temp_rank_class(rank), "stage-temp-rank-7");
    }
    for rank in 7..=15 {
        assert!(is_collapsed_stage_visible(rank));
    }
    assert_eq!(stage_temp_rank_class(7), "stage-temp-rank-7");
    assert_eq!(stage_temp_rank_class(8), "stage-temp-rank-8");
    assert_eq!(stage_temp_rank_class(10), "stage-temp-rank-10");
    assert_eq!(stage_temp_rank_class(13), "stage-temp-rank-13");
    assert_eq!(stage_temp_rank_class(14), "stage-temp-rank-14");
    assert_eq!(stage_temp_rank_class(15), "stage-temp-rank-15");
    assert_eq!(stage_temp_rank_class(99), "stage-temp-rank-15");
}

#[test]
fn stage_shelf_demote_and_toggle_pin_move_between_explicit_and_temp() {
    let mut shelf = StageShelf::default();
    let staged = Staged::single_tag(tag("project:selector"));
    let id = shelf.push_explicit(staged.clone()).unwrap();
    assert!(shelf.is_explicit(id));
    assert!(shelf.is_staged_explicit(&staged));

    // Demote moves back to temp[0] with STAGE_RANK_MAX.
    assert!(shelf.demote_by_id(id));
    assert!(!shelf.is_explicit(id));
    assert!(!shelf.is_staged_explicit(&staged));
    assert_eq!(shelf.temp().len(), 1);
    assert_eq!(shelf.temp()[0].id, id);
    assert_eq!(shelf.temp()[0].rank, STAGE_RANK_MAX);

    assert_eq!(shelf.toggle_pin_by_id(id), Some(true));
    assert!(shelf.is_explicit(id));
    assert!(shelf.is_staged_explicit(&staged));
    assert_eq!(shelf.toggle_pin_by_id(id), Some(false));
    assert!(!shelf.is_explicit(id));
    assert_eq!(shelf.toggle_pin_by_id(999_999), None);

    let tag_b = Staged::single_tag(tag("status:todo"));
    assert!(shelf.toggle_pin_staged(tag_b.clone()));
    assert!(shelf.is_staged_explicit(&tag_b));
    assert!(!shelf.toggle_pin_staged(tag_b.clone()));
    assert!(!shelf.is_staged_explicit(&tag_b));
    assert!(shelf.toggle_pin_staged(tag_b.clone()));
    assert!(shelf.is_staged_explicit(&tag_b));
}

#[test]
fn stage_shelf_demote_staged_moves_matching_explicit_to_temp_top() {
    let mut shelf = StageShelf::default();
    let staged_tag = Staged::single_tag(tag("project:selector"));
    let staged_type = Staged::single_type(TagType::from("status"));
    let id = shelf.push_explicit(staged_tag.clone()).unwrap();
    shelf.record_temp(staged_type.clone());

    assert!(shelf.demote_staged(&staged_tag));
    assert!(!shelf.is_explicit(id));
    assert_eq!(shelf.temp()[0].id, id);
    assert_eq!(shelf.temp()[0].rank, STAGE_RANK_MAX);

    assert!(!shelf.demote_staged(&staged_tag));
    assert!(!shelf.demote_staged(&staged_type));
    assert!(!shelf.demote_staged(&Staged::single_tag(tag("missing:1"))));
}

#[test]
fn staged_for_focus_maps_tag_type_and_stored_items() {
    let tag_item = crate::model::tags::virtual_tag_item(&tag("status:todo"));
    assert_eq!(
        staged_for_focus(std::slice::from_ref(&tag_item)),
        Some(Staged::single_tag(tag("status:todo")))
    );

    let type_item =
        crate::model::tags::virtual_type_item(&ttfm::TagType::from("project"));
    let type_two =
        crate::model::tags::virtual_type_item(&ttfm::TagType::from("status"));
    assert_eq!(
        staged_for_focus(std::slice::from_ref(&type_item)),
        Some(Staged::single_type(ttfm::TagType::from("project")))
    );
    assert_eq!(
        staged_for_focus(&[type_item, type_two]),
        Some(Staged::Types(vec![
            ttfm::TagType::from("project"),
            ttfm::TagType::from("status"),
        ]))
    );

    let mut file =
        ttfm::Item::new_empty(ItemId::Stored(5), ttfm::ItemKind::File);
    file.tags.push(
        TypedTag::new(ttfm::types::SType::Name, "main.rs"),
        ttfm::Origin::Builtin,
    );
    let mut file2 =
        ttfm::Item::new_empty(ItemId::Stored(6), ttfm::ItemKind::File);
    file2.tags.push(
        TypedTag::new(ttfm::types::SType::Name, "lib.rs"),
        ttfm::Origin::Builtin,
    );
    assert_eq!(
        staged_for_focus(std::slice::from_ref(&file)),
        Some(Staged::single_item(ItemId::Stored(5), "main.rs".into()))
    );
    assert_eq!(
        staged_for_focus(&[file, file2]),
        Some(Staged::Items(vec![
            (ItemId::Stored(5), "main.rs".into()),
            (ItemId::Stored(6), "lib.rs".into()),
        ]))
    );

    let tag_two = crate::model::tags::virtual_tag_item(&tag("status:done"));
    assert_eq!(
        staged_for_focus(&[tag_item, tag_two]),
        Some(Staged::Tags(vec![tag("status:todo"), tag("status:done")]))
    );
    assert_eq!(staged_for_focus(&[]), None);
}

#[test]
fn stage_shelf_record_temp_moves_to_front_and_skips_explicit() {
    let mut shelf = StageShelf::default();
    let pinned = Staged::single_item(ItemId::Stored(1), "pin.rs".into());
    let pin_id = shelf.push_explicit(pinned.clone()).unwrap();

    let item = Staged::single_item(ItemId::Stored(2), "a.rs".into());
    shelf.record_temp(item.clone());
    assert_eq!(shelf.temp().len(), 1);
    let a_id = shelf.temp()[0].id;
    assert_eq!(shelf.temp()[0].staged, item);

    let kind = Staged::single_type(ttfm::TagType::from("project"));
    shelf.record_temp(kind.clone());
    assert_eq!(shelf.temp().len(), 2);
    assert_eq!(shelf.temp()[0].staged, kind);

    // Consecutive record_temp adds +10 (max 15); re-recording an older
    // temp entry also adds +10 and sorts it to front with same id.
    shelf.record_temp(kind.clone());
    assert_eq!(shelf.temp()[0].staged, kind);
    assert_eq!(shelf.temp()[0].rank, 15);
    shelf.record_temp(item.clone());
    assert_eq!(shelf.temp().len(), 2);
    assert_eq!(shelf.temp()[0].id, a_id);
    assert_eq!(shelf.temp()[0].staged, item);
    assert_eq!(shelf.temp()[0].rank, 15);

    // Recording an explicitly pinned or empty entry is a no-op.
    shelf.record_temp(pinned);
    shelf.record_temp(Staged::Items(Vec::new()));
    assert_eq!(shelf.explicit().len(), 1);
    assert_eq!(shelf.explicit()[0].id, pin_id);
    assert_eq!(shelf.temp().len(), 2);
}

#[test]
fn stage_shelf_ranks_decay_sort_click_threshold_demote_and_zero_pruning() {
    let mut shelf = StageShelf::default();
    assert!(!shelf.keep_zero_rank());

    let s1 = Staged::single_item(ItemId::Stored(1), "one.rs".into());
    let s2 = Staged::single_item(ItemId::Stored(2), "two.rs".into());
    let s3 = Staged::single_item(ItemId::Stored(3), "three.rs".into());
    shelf.record_temp(s1.clone());
    let id1 = shelf.temp()[0].id;
    assert_eq!(shelf.temp()[0].rank, STAGE_RANK_INITIAL);

    shelf.record_temp(s2.clone());
    assert_eq!(shelf.temp().iter().find(|e| e.id == id1).unwrap().rank, 9);
    let id2 = shelf.temp().iter().find(|e| e.staged == s2).unwrap().id;
    assert_eq!(
        shelf.click_stage(id2),
        StageClickOutcome::BoostedAndOpen { new_rank: 15 }
    );

    // Clicking a low-rank entry (< 10) jumps to 13 without opening.
    assert_eq!(
        shelf.click_stage(id1),
        StageClickOutcome::BoostedOnly { new_rank: 13 }
    );
    assert_eq!(shelf.temp().iter().find(|e| e.id == id1).unwrap().rank, 13);
    assert_eq!(shelf.last_boosted().map(|(id, _)| id), Some(id1));

    // Clicking at rank >= 10 lifts to 15 and opens.
    assert_eq!(
        shelf.click_stage(id1),
        StageClickOutcome::BoostedAndOpen { new_rank: 15 }
    );
    assert_eq!(
        shelf.click_stage(id1),
        StageClickOutcome::BoostedAndOpen { new_rank: 15 }
    );
    assert_eq!(shelf.click_stage(999_999), StageClickOutcome::Missing);

    // Pinned entries return OpenPinned and demote to temp[0] at rank 15.
    assert!(shelf.promote_by_id(id1));
    assert_eq!(shelf.click_stage(id1), StageClickOutcome::OpenPinned);
    assert!(shelf.demote_by_id(id1));
    assert_eq!(shelf.temp()[0].id, id1);
    assert_eq!(shelf.temp()[0].rank, STAGE_RANK_MAX);

    // Default mode removes entries reaching rank 0 (10 decays from 10).
    shelf.record_temp(s3.clone());
    let id3 = shelf.temp().iter().find(|e| e.staged == s3).unwrap().id;
    for n in 10..20 {
        shelf.record_temp(Staged::single_item(
            ItemId::Stored(n),
            format!("f{n}.rs"),
        ));
    }
    assert!(shelf.get(id3).is_none());

    // keep_zero_rank preserves rank 0, and turning it back off prunes them.
    shelf.set_keep_zero_rank(true);
    shelf.record_temp(s3.clone());
    let id3_kept = shelf.temp().iter().find(|e| e.staged == s3).unwrap().id;
    for n in 20..30 {
        shelf.record_temp(Staged::single_item(
            ItemId::Stored(n),
            format!("f{n}.rs"),
        ));
    }
    assert_eq!(
        shelf.temp().iter().find(|e| e.id == id3_kept).unwrap().rank,
        0
    );
    shelf.set_keep_zero_rank(false);
    assert!(shelf.get(id3_kept).is_none());
}

#[test]
fn or_query_helpers_and_selection_set_remove() {
    use crate::model::query::STAR_QUERY;

    assert_eq!(tags_or_query(&[]), STAR_QUERY);
    assert_eq!(
        tags_or_query(&[tag("status:todo"), tag("project:\"two words\"")]),
        "status:todo | project:\"two words\""
    );
    assert_eq!(types_or_query(&[]), STAR_QUERY);
    assert_eq!(
        types_or_query(&[TagType::from("project"), TagType::from("status")]),
        "project: | status:"
    );

    let mut sel = TagSelection::default();
    sel.set_items(vec![
        tag("project:selector"),
        tag("status:todo"),
        tag("project:selector"),
    ]);
    assert_eq!(sel.items(), &[tag("project:selector"), tag("status:todo")]);
    assert!(sel.remove(&tag("project:selector")));
    assert!(!sel.remove(&tag("project:selector")));
    assert_eq!(sel.items(), &[tag("status:todo")]);
}

#[test]
fn stage_expanded_height_and_drag_clamp_bounds() {
    assert_eq!(stage_expanded_height(700, None), 296);
    assert_eq!(stage_expanded_height(0, None), 160);
    assert_eq!(stage_expanded_height(700, Some(20)), 100);
    assert_eq!(stage_expanded_height(700, Some(900)), 486);

    assert_eq!(dragged_stage_height(200, -40.0, 700), 240);
    assert_eq!(dragged_stage_height(200, 40.0, 700), 160);
    assert_eq!(dragged_stage_height(200, 500.0, 700), 100);
    assert_eq!(dragged_stage_height(200, -500.0, 700), 486);
}

#[test]
fn stage_hover_unmute_distance_threshold() {
    assert!(!should_clear_stage_hover_mute(None, (10.0, 20.0)));
    assert!(!should_clear_stage_hover_mute(
        Some((10.0, 20.0)),
        (10.0, 20.0)
    ));
    assert!(!should_clear_stage_hover_mute(
        Some((10.0, 20.0)),
        (13.0, 20.0)
    ));
    assert!(!should_clear_stage_hover_mute(
        Some((10.0, 20.0)),
        (12.0, 22.0)
    ));
    assert!(should_clear_stage_hover_mute(
        Some((10.0, 20.0)),
        (13.1, 20.0)
    ));
    assert!(should_clear_stage_hover_mute(
        Some((10.0, 20.0)),
        (12.5, 22.5)
    ));
    assert!(!should_clear_stage_hover_mute(
        Some((10.0, 20.0)),
        (f64::NAN, 20.0)
    ));
}

#[test]
fn stage_shelf_records_boost_for_adds_updates_ranks_pins_and_mute_flag() {
    let mut shelf = StageShelf::default();
    let s1 = Staged::single_item(ItemId::Stored(1), "one.rs".into());
    let s2 = Staged::single_item(ItemId::Stored(2), "two.rs".into());

    // New temp insertion records boost without muting hover.
    shelf.record_temp(s1.clone());
    let id1 = shelf.temp()[0].id;
    let b1 = shelf.last_boosted().expect("boost on temp insert");
    assert_eq!(b1.0, id1);
    assert!(!shelf.last_boost_mutes_hover());

    // Re-hitting existing temp boosts rank and updates boost seq.
    shelf.record_temp(s1.clone());
    let b2 = shelf.last_boosted().expect("boost on temp rank add");
    assert_eq!(b2.0, id1);
    assert!(b2.1 > b1.1);
    assert!(!shelf.last_boost_mutes_hover());

    // Active selection change records boost; identical resync does not.
    shelf.sync_selected_items(vec![(ItemId::Stored(2), "two.rs".into())]);
    let b3 = shelf.last_boosted().expect("boost on active insert");
    let id2 = b3.0;
    assert!(!shelf.last_boost_mutes_hover());
    shelf.sync_selected_items(vec![(ItemId::Stored(2), "two.rs".into())]);
    assert_eq!(shelf.last_boosted(), Some(b3));

    shelf.sync_selected_items(vec![
        (ItemId::Stored(2), "two.rs".into()),
        (ItemId::Stored(3), "three.rs".into()),
    ]);
    let b4 = shelf.last_boosted().expect("boost on active stack update");
    assert_eq!(b4.0, id2);
    assert!(b4.1 > b3.1);
    assert!(!shelf.last_boost_mutes_hover());

    // Explicit pin insert, re-push, promote, and demote all record boost.
    let pin_id = shelf.push_explicit(s2).expect("pin insert");
    let b5 = shelf.last_boosted().expect("boost on pin insert");
    assert_eq!(b5.0, pin_id);
    assert!(!shelf.last_boost_mutes_hover());

    assert_eq!(
        shelf.push_explicit(Staged::single_item(
            ItemId::Stored(2),
            "two.rs".into()
        )),
        Some(pin_id)
    );
    let b6 = shelf.last_boosted().expect("boost on pin re-push");
    assert_eq!(b6.0, pin_id);
    assert!(b6.1 > b5.1);
    assert!(!shelf.last_boost_mutes_hover());

    assert!(shelf.promote_by_id(id1));
    let b7 = shelf.last_boosted().expect("boost on promote");
    assert_eq!(b7.0, id1);
    assert!(b7.1 > b6.1);
    assert!(!shelf.last_boost_mutes_hover());

    assert!(shelf.demote_by_id(id1));
    let b8 = shelf.last_boosted().expect("boost on demote");
    assert_eq!(b8.0, id1);
    assert!(b8.1 > b7.1);
    assert!(!shelf.last_boost_mutes_hover());

    // click_stage is the only path that sets hover-mute to true.
    assert_eq!(
        shelf.click_stage(id1),
        StageClickOutcome::BoostedAndOpen { new_rank: 15 }
    );
    assert!(shelf.last_boost_mutes_hover());
}
