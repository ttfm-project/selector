use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};

use super::{
    build_replace_new_tag, build_replace_old_query, can_change_tag_type,
    can_replace_tag, can_untag, definition_key, escape_ttql_quoted,
    format_tag_display, format_tag_label, icon_name, id_query, is_editable,
    is_meta_wildcard_item, is_meta_wildcard_tag, item_all_tags, item_path,
    item_title, meta_wildcard_hint, meta_wildcard_tags, parse_tag,
    tag_definition_query, tag_exact_query, tag_glob_query, tag_text,
    type_definition_query,
};

#[test]
fn escape_and_definition_queries_handle_special_chars() {
    assert_eq!(escape_ttql_quoted("a\"b\\c", false), "a\\\"b\\\\c");
    assert_eq!(escape_ttql_quoted("a*b?[c]", false), "a*b?[c]");
    assert_eq!(escape_ttql_quoted("a\nb\rc\td", false), "a\\nb\\rc\\td");
    assert_eq!(
        escape_ttql_quoted("a\\b*?[c]", true),
        "a\\\\\\\\b\\*\\?\\[c\\]"
    );
    let spaced = parse_tag("project:\"two words\"").unwrap();
    assert_eq!(tag_exact_query(&spaced), "tag:\"project:two words\"");
    assert_eq!(tag_glob_query("project", ""), "tag:\"project:*\"");
    assert_eq!(
        tag_glob_query("project", "a*b[1]"),
        "tag:\"project:*a\\*b\\[1\\]*\""
    );
    assert_eq!(tag_definition_query(&spaced), "tag:\"project:two words\"");
    assert_eq!(
        type_definition_query(&TagType::from("project")),
        "type:project"
    );
    assert_eq!(
        type_definition_query(&TagType::from("two words")),
        "type:\"two words\""
    );
}

#[test]
fn item_title_and_definition_key_prefer_user_name_and_skip_null() {
    let mut file = Item::new_empty(ItemId::Stored(5), ItemKind::File);
    file.tags
        .push(TypedTag::new(SType::Name, "disk.md"), Origin::File);
    assert_eq!(item_title(&file), "disk.md");
    file.tags
        .push(TypedTag::new(SType::Name, "Display Title"), Origin::User);
    assert_eq!(item_title(&file), "Display Title");

    let mut null_tag = Item::new_empty(ItemId::Stored(10), ItemKind::Tag);
    null_tag
        .tags
        .push(TypedTag::new(SType::Name, "NULL"), Origin::User);
    null_tag.tags.push(
        TypedTag::new(SType::Definition, "project:beta"),
        Origin::User,
    );
    assert_eq!(definition_key(&null_tag), "project:beta");
    assert_eq!(item_title(&null_tag), "project:beta");

    let item = Item::new_empty(ItemId::Stored(1), ItemKind::Item);
    assert_eq!(icon_name(&item), "ttfm-item-symbolic");
    let tag_def = Item::new_empty(ItemId::Stored(2), ItemKind::Tag);
    assert_eq!(icon_name(&tag_def), "typedtag-symbolic");
    let type_def = Item::new_empty(ItemId::Stored(3), ItemKind::Type);
    assert_eq!(icon_name(&type_def), "typedtag-type-symbolic");
    let mut vol_tag = Item::new_empty(ItemId::Volatile(4), ItemKind::Volatile);
    vol_tag
        .tags
        .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
    assert_eq!(icon_name(&vol_tag), "typedtag-symbolic");
    let mut vol_type = Item::new_empty(ItemId::Volatile(5), ItemKind::Volatile);
    vol_type
        .tags
        .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);
    assert_eq!(icon_name(&vol_type), "typedtag-type-symbolic");
    let vol_plain = Item::new_empty(ItemId::Volatile(6), ItemKind::Volatile);
    assert_eq!(icon_name(&vol_plain), "text-x-generic-symbolic");
}

#[test]
fn format_tag_display_and_id_query_use_registry_and_origin_forms() {
    let kb = TypedTag::new(SType::Size, 1500_i64);
    assert_eq!(format_tag_label(&kb), "1.50KB");
    assert_eq!(format_tag_display(&kb), "size:1.50KB");

    let raw = Origin::User.block_lo() + 2;
    let tag = TypedTag::new(SType::ItemId, raw);
    assert_eq!(tag_text(&tag), "item_id:User(2)");
    assert_eq!(id_query(&[ItemId::Stored(raw)]), "item_id:User(2)");
}

#[test]
fn replace_tag_helpers_validate_strategies_and_queries() {
    assert!(can_replace_tag(&TagType::from("project")));
    assert!(!can_replace_tag(&TagType::Base(SType::Size)));
    assert!(can_change_tag_type(&TagType::from("project")));
    assert!(!can_change_tag_type(&TagType::Base(SType::Name)));
    assert!(!can_untag(&TagType::Base(SType::ItemfileType)));

    let old = parse_tag("status:todo").unwrap();
    assert_eq!(build_replace_old_query(&old, None), "status:todo");
    assert_eq!(
        build_replace_old_query(
            &old,
            Some(&[ItemId::Stored(1), ItemId::Stored(2)])
        ),
        "(item_id:User(1) | item_id:User(2)) & status:todo"
    );
    assert_eq!(
        build_replace_new_tag("project", "done").unwrap(),
        parse_tag("project:done").unwrap()
    );
    assert!(build_replace_new_tag("size", "10").is_err());
}

#[test]
fn item_path_and_meta_wildcards_and_all_tags_behave_as_expected() {
    use std::path::PathBuf;

    let mut housed = Item::new_empty(ItemId::Stored(10), ItemKind::File);
    housed.tags.push(
        TypedTag::new(SType::Itemfile, "/home/user/.ttfm/itemfile/10/a.png"),
        Origin::File,
    );
    housed
        .tags
        .push(TypedTag::new(SType::Path, "/a/b/real.png"), Origin::File);
    assert_eq!(
        item_path(&housed),
        Some(PathBuf::from("/home/user/.ttfm/itemfile/10/a.png"))
    );

    let [tag_all, type_all] = meta_wildcard_tags();
    assert!(is_meta_wildcard_tag(&tag_all));
    assert!(is_meta_wildcard_tag(&type_all));
    assert!(!is_editable(&tag_all.tag_type()));
    let mut tag_item = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
    tag_item.tags.push(
        TypedTag::new(SType::Definition, tag_all.to_string()),
        Origin::Builtin,
    );
    assert!(is_meta_wildcard_item(&tag_item));
    assert!(meta_wildcard_hint(&tag_item).is_some());

    let mut file = Item::new_empty(ItemId::Stored(30), ItemKind::File);
    file.representative = vec![TypedTag::new(SType::Name, "main.rs")].into();
    assert!(
        item_all_tags(&file).contains(&TypedTag::new(SType::Name, "main.rs"))
    );
}

#[cfg(test)]
mod definable_tag_tests {
    use super::super::{definable_tag, definable_type};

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
        for text in [
            "project:",
            "project",
            "size:1MB",
            "project:a*",
            "pro*:x",
            "9lives:x",
            "",
        ] {
            assert!(definable_tag(text).is_err(), "{text}");
        }
    }
}
