use super::*;

fn mk_file_source(id: i64, name: &str, path: &str) -> Item {
    let mut item = Item::new_empty(
        ItemId::Stored(Origin::File.block_lo() + id),
        ItemKind::File,
    );
    item.tags
        .push(TypedTag::new(SType::Path, path), Origin::File);
    item.tags
        .push(TypedTag::new(SType::Name, name), Origin::File);
    item.tags
        .push(TypedTag::new("project", "alpha"), Origin::User);
    item.tags
        .push(TypedTag::new("project", "beta"), Origin::User);
    item.tags
        .push(TypedTag::new("status", "todo"), Origin::User);
    item
}

#[test]
fn collect_decal_entries_partitions_normal_filelink_and_name() {
    let src = mk_file_source(1, "cat.png", "/tmp/cat.png");
    let entries = collect_decal_entries(&[src], &[ItemId::Stored(99)]);
    assert_eq!(entries.len(), 5);
    assert!(!entries[0].is_special);
    assert!(!entries[1].is_special);
    assert!(!entries[2].is_special);
    assert!(matches!(entries[3].kind, DecalEntryKind::FileLink { .. }));
    assert!(entries[3].is_special);
    assert!(!entries[3].explicit_only);
    assert!(matches!(entries[4].kind, DecalEntryKind::Name(_)));
    assert!(entries[4].explicit_only);
}

#[test]
fn collect_decal_entries_skips_provisional_name_and_self_filelink() {
    let mut src = mk_file_source(2, PROVISIONAL_ITEM_NAME, "/tmp/tmp.txt");
    let self_id = src.id;
    src.tags
        .push(TypedTag::new(SType::Size, 123_i64), Origin::Builtin);
    let entries = collect_decal_entries(&[src], &[self_id]);
    assert!(!entries
        .iter()
        .any(|e| matches!(e.kind, DecalEntryKind::Name(_))));
    assert!(!entries
        .iter()
        .any(|e| matches!(e.kind, DecalEntryKind::FileLink { .. })));
    assert!(!entries.iter().any(|e| e.display.starts_with("size:")));
}

#[test]
fn type_query_round_trips_every_selection_pattern() {
    let src = mk_file_source(3, "a.txt", "/tmp/a.txt");
    let entries = collect_decal_entries(&[src], &[ItemId::Stored(99)]);
    assert_eq!(entries.len(), 5);
    for mask in 0..(1_usize << entries.len()) {
        let selected: Vec<bool> =
            (0..entries.len()).map(|i| (mask & (1 << i)) != 0).collect();
        let q = build_type_query_from_selection(&entries, &selected);
        if mask == 0 {
            assert!(q.is_empty());
            continue;
        }
        let parsed = parse_type_query(&q)
            .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
        let actual: Vec<bool> =
            entries.iter().map(|e| parsed.matches_entry(e)).collect();
        assert_eq!(actual, selected, "mask={mask} query={q:?}");
    }
    assert_eq!(
        build_type_query_from_selection(
            &entries,
            &[false, false, true, false, false],
        ),
        "status:"
    );
    assert_eq!(
        build_type_query_from_selection(
            &entries,
            &[true, false, false, false, false],
        ),
        "project:alpha"
    );
    assert_eq!(
        build_type_query_from_selection(
            &entries,
            &[true, false, true, false, false],
        ),
        "project:alpha | status:"
    );
    assert_eq!(
        build_type_query_from_selection(
            &entries,
            &[false, true, true, true, false],
        ),
        "*: - project:alpha"
    );
}

#[test]
fn parse_type_query_handles_quotes_wildcards_and_errors() {
    let q = parse_type_query("*: - (project:\"foo bar\" | path:)").unwrap();
    let spaced = DecalEntry {
        kind: DecalEntryKind::Tag(TypedTag::new("project", "foo bar")),
        display: "project:foo bar".into(),
        explicit_only: false,
        is_special: false,
    };
    let other = DecalEntry {
        kind: DecalEntryKind::Tag(TypedTag::new("project", "baz")),
        display: "project:baz".into(),
        explicit_only: false,
        is_special: false,
    };
    assert!(!q.matches_entry(&spaced));
    assert!(q.matches_entry(&other));

    let star = parse_type_query("*:").unwrap();
    let name = DecalEntry {
        kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "a.txt")),
        display: "name:a.txt".into(),
        explicit_only: true,
        is_special: true,
    };
    assert!(!star.matches_entry(&name));
    assert!(parse_type_query("name:").unwrap().matches_entry(&name));
    assert!(parse_type_query("").is_err());
    assert!(parse_type_query("*: - (").is_err());
    assert!(parse_type_query("project").is_err());
}

#[test]
fn type_query_round_trips_hyphen_space_quote_and_glob_labels() {
    let entries = vec![
        DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "foo-bar")),
            display: "project:foo-bar".into(),
            explicit_only: false,
            is_special: false,
        },
        DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("due", "2026-12-27")),
            display: "due:2026-12-27".into(),
            explicit_only: false,
            is_special: false,
        },
        DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("memo", "say \"hi\" *")),
            display: "memo:say \"hi\" *".into(),
            explicit_only: false,
            is_special: false,
        },
        DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "a[1]")),
            display: "project:a[1]".into(),
            explicit_only: false,
            is_special: false,
        },
        DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("project", "a1")),
            display: "project:a1".into(),
            explicit_only: false,
            is_special: false,
        },
    ];
    for i in 0..entries.len() {
        let mut selected = vec![false; entries.len()];
        selected[i] = true;
        let q = build_type_query_from_selection(&entries, &selected);
        let parsed = parse_type_query(&q)
            .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
        let actual: Vec<bool> =
            entries.iter().map(|e| parsed.matches_entry(e)).collect();
        assert_eq!(actual, selected, "entry={i} query={q:?}");
    }
}

#[test]
fn type_query_round_trips_backslash_and_control_escapes() {
    let tricky = [
        "dir\\file",
        "line1\nline2",
        "col1\tcol2",
        "cr\rtext",
        "a\\\"b*?[c]\n\t\\d",
    ];
    let entries: Vec<DecalEntry> = tricky
        .iter()
        .map(|label| DecalEntry {
            kind: DecalEntryKind::Tag(TypedTag::new("note", *label)),
            display: (*label).into(),
            explicit_only: false,
            is_special: false,
        })
        .collect();
    for i in 0..entries.len() {
        let mut selected = vec![false; entries.len()];
        selected[i] = true;
        let q = build_type_query_from_selection(&entries, &selected);
        let parsed = parse_type_query(&q)
            .unwrap_or_else(|err| panic!("failed to parse {q:?}: {err}"));
        let actual: Vec<bool> =
            entries.iter().map(|e| parsed.matches_entry(e)).collect();
        assert_eq!(actual, selected, "entry={i} query={q:?}");
    }
}
