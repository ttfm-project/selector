use super::{
    is_always_icon_label, is_always_icon_type, is_origin_id_type,
    origin_icon_name, parse_always_icon_tag_text, parse_origin_id_label,
    plan_label_compaction, should_compact_single, unquote_label, CompactSlot,
    Identicon, LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
};
use crate::query_bar::STAR_QUERY;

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

    let samples = ["alpha", "beta", "gamma", "/a b/c", "2305843009213693952"];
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

    assert!(!is_always_icon_type("item_id"));
    assert!(is_always_icon_type("file_id:"));
    assert!(is_always_icon_type("FILE_ID:"));
    assert!(!is_always_icon_type("project"));

    assert!(!is_always_icon_label("file_id:", "*"));
    assert!(!is_always_icon_label("item_id:", "*"));
    assert!(!is_always_icon_label("file_id:", ""));
    assert!(!is_always_icon_label("project:", "abc"));
    assert!(is_always_icon_label("file_id:", "abc"));
    assert!(!is_always_icon_label("item_id", "123"));
    assert!(is_always_icon_label("FILE_ID:", "deadbeef"));

    assert_eq!(
        parse_always_icon_tag_text("file_id:abc123"),
        Some(("file_id:", "abc123"))
    );
    assert_eq!(
        parse_always_icon_tag_text("FILE_ID:\"abc 123\""),
        Some(("FILE_ID:", "abc 123"))
    );
    assert_eq!(parse_always_icon_tag_text("file_id:*"), None);
    assert_eq!(parse_always_icon_tag_text("file_id:"), None);
    assert_eq!(parse_always_icon_tag_text("project:abc"), None);
    assert_eq!(parse_always_icon_tag_text("README.md"), None);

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

#[test]
fn origin_id_parsing_and_icons_cover_all_origins_and_reject_wildcards() {
    use ttfm::Origin;

    assert!(is_origin_id_type("item_id"));
    assert!(is_origin_id_type("item_id:"));
    assert!(is_origin_id_type("filelink"));
    assert!(is_origin_id_type("FILELINK:"));
    assert!(!is_origin_id_type("file_id:"));
    assert!(!is_origin_id_type("project"));

    assert_eq!(
        parse_origin_id_label("item_id:", "File(1)"),
        Some((Origin::File, 1))
    );
    assert_eq!(
        parse_origin_id_label("item_id", "User(2)"),
        Some((Origin::User, 2))
    );
    assert_eq!(
        parse_origin_id_label("item_id:", "Sys(3)"),
        Some((Origin::Builtin, 3))
    );
    assert_eq!(
        parse_origin_id_label("item_id:", "Plg(4)"),
        Some((Origin::Plugin, 4))
    );
    assert_eq!(
        parse_origin_id_label("filelink:", "File(7)"),
        Some((Origin::File, 7))
    );
    assert_eq!(
        parse_origin_id_label("item_id:", &Origin::File.block_lo().to_string()),
        Some((Origin::File, 0))
    );
    assert_eq!(parse_origin_id_label("item_id:", "*"), None);
    assert_eq!(parse_origin_id_label("item_id:", "File(*)"), None);
    assert_eq!(parse_origin_id_label("project:", "File(1)"), None);

    assert_eq!(origin_icon_name(Origin::File), "text-x-generic-symbolic");
    assert_eq!(origin_icon_name(Origin::User), "avatar-default-symbolic");
    assert_eq!(origin_icon_name(Origin::Builtin), "emblem-system-symbolic");
    assert_eq!(
        origin_icon_name(Origin::Plugin),
        "application-x-addon-symbolic"
    );
}
