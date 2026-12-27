use ttfm::types::{ItemId, SType};
use ttfm::ItemKind;

use super::*;

use super::{
    cache_satisfies, card_display_tags, column_default_width, column_title,
    compute_grid_layout, compute_list_thumb_size, default_list_columns,
    first_icon_grapheme, format_column_cell, item_icon_mode_choices,
    normalize_list_columns, resolve_default_item_icon,
    resolve_default_item_symbol, select_icon_tag, step_view_and_size,
    target_bucket_px, CardSize, DefaultItemIcon, DefaultItemKind, ItemIconMode,
};

#[test]
fn card_size_indices_clamping_and_metadata() {
    assert_eq!(CardSize::GRID_ALL.len(), 9);
    assert_eq!(CardSize::LIST_ALL.len(), 8);
    assert_eq!(CardSize::default(), CardSize::IconLarge);
    for (idx, size) in CardSize::GRID_ALL.iter().enumerate() {
        assert_eq!(size.slider_index(), idx);
        assert_eq!(CardSize::from_grid_index(idx), *size);
    }
    assert_eq!(CardSize::from_grid_index(99), CardSize::Thumb1);
    assert_eq!(CardSize::from_list_index(99), CardSize::Thumb2);
    assert_eq!(CardSize::Thumb1.clamp_for_list(), CardSize::Thumb2);
    assert_eq!(CardSize::Thumb2.clamp_for_list(), CardSize::Thumb2);
    assert_eq!(CardSize::Thumb3.clamp_for_list(), CardSize::Thumb3);
    assert_eq!(CardSize::IconLarge.clamp_for_list(), CardSize::IconLarge);

    assert_eq!(CardSize::IconSmall.max_card_tags(), 0);
    assert_eq!(CardSize::IconMedium.max_card_tags(), 2);
    assert_eq!(CardSize::IconLarge.max_card_tags(), 4);
    assert_eq!(CardSize::Thumb4.max_card_tags(), 4);
    assert!(!CardSize::IconLarge.is_thumbnail());
    assert!(CardSize::Thumb6.is_thumbnail());

    assert_eq!(CardSize::IconSmall.step(false, -1), CardSize::IconSmall);
    assert_eq!(CardSize::IconSmall.step(false, 1), CardSize::IconMedium);
    assert_eq!(CardSize::IconLarge.step(false, 1), CardSize::Thumb6);
    assert_eq!(CardSize::Thumb1.step(false, 1), CardSize::Thumb1);
    assert_eq!(CardSize::Thumb2.step(false, -1), CardSize::Thumb3);
    assert_eq!(CardSize::Thumb4.step(false, 0), CardSize::Thumb4);

    assert_eq!(CardSize::IconSmall.step(true, -1), CardSize::IconSmall);
    assert_eq!(CardSize::Thumb4.step(true, 1), CardSize::Thumb3);
    assert_eq!(CardSize::Thumb3.step(true, 1), CardSize::Thumb2);
    assert_eq!(CardSize::Thumb2.step(true, 1), CardSize::Thumb2);
    assert_eq!(CardSize::Thumb1.step(true, -1), CardSize::Thumb3);
    assert_eq!(CardSize::Thumb1.step(true, 0), CardSize::Thumb2);

    assert_eq!(CardSize::IconSmall.compact_label(), "小");
    assert_eq!(CardSize::IconSmall.kind_icon_name(), "user-home-symbolic");
    assert_eq!(CardSize::IconMedium.compact_label(), "中");
    assert_eq!(CardSize::IconMedium.kind_icon_name(), "user-home-symbolic");
    assert_eq!(CardSize::IconLarge.compact_label(), "大");
    assert_eq!(CardSize::IconLarge.kind_icon_name(), "user-home-symbolic");
    assert_eq!(CardSize::Thumb6.compact_label(), "1/6");
    assert_eq!(
        CardSize::Thumb6.kind_icon_name(),
        "folder-pictures-symbolic"
    );
    assert_eq!(CardSize::Thumb1.compact_label(), "1/1");
    assert_eq!(
        CardSize::Thumb1.kind_icon_name(),
        "folder-pictures-symbolic"
    );
}

#[test]
fn compute_grid_and_list_layouts_follow_plan_b() {
    let icon_s = compute_grid_layout(CardSize::IconSmall, 850, 600);
    let icon_l = compute_grid_layout(CardSize::IconLarge, 850, 600);
    assert_eq!(icon_s.min_columns, 1);
    assert_eq!(icon_s.max_columns, 24);
    assert_eq!(icon_s.card_width, 56);
    assert_eq!(icon_l.card_width, 140);

    let thumb3 = compute_grid_layout(CardSize::Thumb3, 900, 620);
    assert_eq!(thumb3.min_columns, 3);
    assert_eq!(thumb3.max_columns, 3);
    assert!(thumb3.thumb_width > 200);
    assert!(thumb3.thumb_height > 140);

    let narrow = compute_grid_layout(CardSize::Thumb6, 300, 500);
    assert!(narrow.max_columns < 6);
    assert!(narrow.card_width >= 96);

    let thumb1_wide = compute_grid_layout(CardSize::Thumb1, 1600, 400);
    assert_eq!(thumb1_wide.min_columns, 1);
    assert!(thumb1_wide.thumb_height <= 290);

    assert_eq!(
        compute_list_thumb_size(CardSize::IconLarge, 900, 600),
        (0, 0)
    );
    let (lw, lh) = compute_list_thumb_size(CardSize::Thumb1, 900, 600);
    assert_eq!(
        (lw, lh),
        compute_list_thumb_size(CardSize::Thumb2, 900, 600)
    );
    assert!(lw >= 200 && lh >= 140);

    let (w6, h6) = compute_list_thumb_size(CardSize::Thumb6, 1600, 800);
    let (w5, h5) = compute_list_thumb_size(CardSize::Thumb5, 1600, 800);
    let (w4, h4) = compute_list_thumb_size(CardSize::Thumb4, 1600, 800);
    let (w3, h3) = compute_list_thumb_size(CardSize::Thumb3, 1600, 800);
    let (w2, h2) = compute_list_thumb_size(CardSize::Thumb2, 1600, 800);
    assert!(w6 < w5 && w5 < w4 && w4 < w3 && w3 < w2);
    assert!(h6 < h5 && h5 < h4 && h4 < h3 && h3 < h2);
    assert_eq!(
        (w2, h2),
        compute_list_thumb_size(CardSize::Thumb1, 1600, 800)
    );
}

#[test]
fn step_view_and_size_transitions_continuously_and_inverts_in_list() {
    assert_eq!(
        step_view_and_size(false, CardSize::Thumb1, CardSize::IconLarge, 1),
        None
    );
    assert_eq!(
        step_view_and_size(
            false,
            CardSize::IconMedium,
            CardSize::IconLarge,
            -1
        ),
        Some((false, CardSize::IconSmall))
    );
    assert_eq!(
        step_view_and_size(false, CardSize::IconSmall, CardSize::Thumb3, -1),
        Some((true, CardSize::IconSmall))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::IconSmall, -1),
        Some((true, CardSize::IconMedium))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb4, -1),
        Some((true, CardSize::Thumb3))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb3, -1),
        Some((true, CardSize::Thumb2))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb2, -1),
        None
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb2, 1),
        Some((true, CardSize::Thumb3))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::Thumb3, 1),
        Some((true, CardSize::Thumb4))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::IconMedium, 1),
        Some((true, CardSize::IconSmall))
    );
    assert_eq!(
        step_view_and_size(true, CardSize::Thumb1, CardSize::IconSmall, 1),
        Some((false, CardSize::IconSmall))
    );
    assert_eq!(
        step_view_and_size(false, CardSize::Thumb3, CardSize::Thumb4, 0),
        None
    );
}

#[test]
fn item_icon_mode_roundtrip_choices_and_tag_selection() {
    assert_eq!(ItemIconMode::default(), ItemIconMode::Default);
    assert_eq!(ItemIconMode::Default.as_key(), "default");
    assert_eq!(ItemIconMode::Top.as_key(), "top");
    assert_eq!(
        ItemIconMode::ByType("status".into()).as_key(),
        "type:status"
    );
    assert_eq!(ItemIconMode::from_key("default"), ItemIconMode::Default);
    assert_eq!(ItemIconMode::from_key("top"), ItemIconMode::Top);
    assert_eq!(
        ItemIconMode::from_key("type: Status "),
        ItemIconMode::ByType("status".into())
    );
    assert_eq!(ItemIconMode::from_key("type:"), ItemIconMode::Default);
    assert_eq!(ItemIconMode::from_key("unknown"), ItemIconMode::Default);
    assert_eq!(ItemIconMode::Default.menu_label(), "デフォルト");
    assert_eq!(ItemIconMode::Top.menu_label(), "top (rank最上位)");
    assert_eq!(ItemIconMode::ByType("status".into()).menu_label(), "status");

    let choices = item_icon_mode_choices(&[
        "removed_file".into(),
        "status".into(),
        "name".into(),
        "extension".into(),
        "project".into(),
        "album".into(),
        "null".into(),
        "Status".into(),
    ]);
    assert_eq!(
        choices,
        vec![
            ItemIconMode::Default,
            ItemIconMode::Top,
            ItemIconMode::ByType("name".into()),
            ItemIconMode::ByType("album".into()),
            ItemIconMode::ByType("project".into()),
            ItemIconMode::ByType("status".into()),
            ItemIconMode::ByType("extension".into()),
            ItemIconMode::ByType("removed_file".into()),
        ]
    );

    let empty = Item::new_empty(ItemId::Stored(1), ItemKind::File);
    assert_eq!(
        select_icon_tag(&empty, &ItemIconMode::Default, |_| None),
        None
    );
    assert_eq!(select_icon_tag(&empty, &ItemIconMode::Top, |_| None), None);
    assert_eq!(
        select_icon_tag(&empty, &ItemIconMode::ByType("status".into()), |_| {
            None
        }),
        None
    );

    let mut item = Item::new_empty(ItemId::Stored(2), ItemKind::File);
    item.tags
        .push(TypedTag::new(SType::Name, "doc.txt"), Origin::Builtin);
    item.tags.push(TypedTag::new("status", "low"), Origin::User);
    item.tags
        .push(TypedTag::new("status", "high"), Origin::User);
    item.tags
        .push(TypedTag::new("project", "top_proj"), Origin::User);

    assert_eq!(
        select_icon_tag(&item, &ItemIconMode::Default, |_| Some(99)),
        None
    );
    let rank_of = |tag: &TypedTag| -> Option<i64> {
        match tag.to_string().as_str() {
            "status:low" => Some(5),
            "status:high" => Some(20),
            "project:top_proj" => Some(50),
            _ => None,
        }
    };
    assert_eq!(
        select_icon_tag(&item, &ItemIconMode::Top, rank_of),
        Some(TypedTag::new("project", "top_proj"))
    );
    assert_eq!(
        select_icon_tag(&item, &ItemIconMode::ByType("status".into()), rank_of),
        Some(TypedTag::new("status", "high"))
    );
    assert_eq!(
        select_icon_tag(&item, &ItemIconMode::ByType("name".into()), |_| None),
        Some(TypedTag::new(SType::Name, "doc.txt"))
    );
    assert_eq!(
        select_icon_tag(
            &item,
            &ItemIconMode::ByType("item_kind".into()),
            |_| None
        ),
        Some(TypedTag::new(SType::ItemKind, "file"))
    );

    let mut tie_item = Item::new_empty(ItemId::Stored(3), ItemKind::File);
    tie_item
        .tags
        .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
    tie_item
        .tags
        .push(TypedTag::new("status", "user_first"), Origin::User);
    assert_eq!(
        select_icon_tag(&tie_item, &ItemIconMode::Top, |_| Some(10)),
        Some(TypedTag::new("status", "user_first"))
    );
}

#[test]
fn default_item_kind_and_icon_roundtrip_and_resolution() {
    let mut dir_item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
    dir_item
        .tags
        .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
    assert_eq!(
        DefaultItemKind::for_item(&dir_item),
        DefaultItemKind::Folder
    );
    assert_eq!(
        DefaultItemKind::for_item(&Item::new_empty(
            ItemId::Stored(11),
            ItemKind::File
        )),
        DefaultItemKind::File
    );
    assert_eq!(
        DefaultItemKind::for_item(&Item::new_empty(
            ItemId::Stored(12),
            ItemKind::Item
        )),
        DefaultItemKind::Item
    );
    assert_eq!(
        DefaultItemKind::for_item(&Item::new_empty(
            ItemId::Stored(13),
            ItemKind::Tag
        )),
        DefaultItemKind::Tag
    );
    assert_eq!(
        DefaultItemKind::for_item(&Item::new_empty(
            ItemId::Stored(14),
            ItemKind::Type
        )),
        DefaultItemKind::Type
    );
    assert_eq!(
        DefaultItemKind::for_item(&Item::new_empty(
            ItemId::Volatile(15),
            ItemKind::Volatile
        )),
        DefaultItemKind::File
    );

    assert_eq!(DefaultItemKind::Folder.key(), "folder");
    assert_eq!(DefaultItemKind::Folder.label(), "フォルダ");
    assert_eq!(
        DefaultItemKind::Folder.builtin_icon_name(),
        "folder-symbolic"
    );
    assert_eq!(
        DefaultItemKind::from_key("file"),
        Some(DefaultItemKind::File)
    );
    assert_eq!(DefaultItemKind::Item.key(), "item");
    assert_eq!(DefaultItemKind::Item.label(), "アイテム");
    assert_eq!(
        DefaultItemKind::Item.builtin_icon_name(),
        "ttfm-item-symbolic"
    );
    assert_eq!(
        DefaultItemKind::File.builtin_icon_name(),
        "text-x-generic-symbolic"
    );
    assert_eq!(
        DefaultItemKind::from_key("item"),
        Some(DefaultItemKind::Item)
    );
    assert_eq!(DefaultItemKind::from_key("note"), None);
    assert_eq!(DefaultItemKind::from_key("unknown"), None);

    assert_eq!(
        DefaultItemIcon::Theme("folder-open-symbolic".into()).as_key(),
        "theme:folder-open-symbolic"
    );
    assert_eq!(DefaultItemIcon::Symbol("📁".into()).as_key(), "symbol:📁");
    assert_eq!(
        DefaultItemIcon::from_key("theme:folder-open-symbolic"),
        Some(DefaultItemIcon::Theme("folder-open-symbolic".into()))
    );
    assert_eq!(
        DefaultItemIcon::from_key("symbol:📁abc"),
        Some(DefaultItemIcon::Symbol("📁".into()))
    );
    assert_eq!(DefaultItemIcon::from_key("theme:"), None);
    assert_eq!(DefaultItemIcon::from_key("bad:x"), None);
    assert_eq!(first_icon_grapheme("  "), None);
    assert_eq!(first_icon_grapheme(" 📄x ").as_deref(), Some("📄"));

    let mut map = BTreeMap::new();
    assert_eq!(
        resolve_default_item_icon(&map, DefaultItemKind::Folder, |_| true),
        FavoriteIcon::Theme("folder-symbolic".into())
    );
    assert_eq!(
        resolve_default_item_symbol(&map, DefaultItemKind::Folder),
        None
    );

    map.insert(
        "folder".into(),
        DefaultItemIcon::Theme("folder-open-symbolic".into()),
    );
    assert_eq!(
        resolve_default_item_icon(&map, DefaultItemKind::Folder, |n| n
            == "folder-open-symbolic"),
        FavoriteIcon::Theme("folder-open-symbolic".into())
    );
    assert_eq!(
        resolve_default_item_icon(&map, DefaultItemKind::Folder, |_| false),
        FavoriteIcon::Theme("folder-symbolic".into())
    );

    map.insert("file".into(), DefaultItemIcon::Symbol("📄".into()));
    assert_eq!(
        resolve_default_item_icon(&map, DefaultItemKind::File, |_| true),
        FavoriteIcon::Symbol("📄".into())
    );
    assert_eq!(
        resolve_default_item_symbol(&map, DefaultItemKind::File),
        Some("📄")
    );
}

#[test]
fn bucket_selection_never_upscales_and_cache_satisfies_downscale() {
    assert_eq!(target_bucket_px(100, 90, 1), 128);
    assert_eq!(target_bucket_px(130, 90, 1), 256);
    assert_eq!(target_bucket_px(200, 150, 2), 512);
    assert_eq!(target_bucket_px(2400, 1200, 1), 2400);

    assert!(cache_satisfies(512, false, 384));
    assert!(cache_satisfies(512, false, 512));
    assert!(!cache_satisfies(256, false, 512));
    assert!(cache_satisfies(96, true, 512));
}

#[test]
fn list_column_widths_normalize_clamp_and_resolve() {
    assert_eq!(normalize_list_column_width(0), None);
    assert_eq!(normalize_list_column_width(-1), None);
    assert_eq!(normalize_list_column_width(10), Some(LIST_COLUMN_WIDTH_MIN));
    assert_eq!(
        normalize_list_column_width(5000),
        Some(LIST_COLUMN_WIDTH_MAX)
    );
    assert_eq!(normalize_list_column_width(280), Some(280));

    let raw = BTreeMap::from([
        (" ".to_string(), 200),
        (" ParentDir ".to_string(), 320),
        ("bad".to_string(), -5),
        ("tiny".to_string(), 12),
        ("huge".to_string(), 9999),
    ]);
    let norm = normalize_list_column_widths(&raw);
    assert_eq!(
        norm,
        BTreeMap::from([
            ("parentdir".to_string(), 320),
            ("tiny".to_string(), LIST_COLUMN_WIDTH_MIN),
            ("huge".to_string(), LIST_COLUMN_WIDTH_MAX),
        ])
    );
    assert_eq!(resolve_list_column_width("parentdir", &norm), 320);
    assert_eq!(resolve_list_column_width("name", &norm), -1);
    assert_eq!(resolve_list_column_width("size", &norm), 90);
    assert_eq!(resolve_list_column_width("mtime", &norm), 150);
}

#[test]
fn list_columns_normalize_and_format_custom_type_values() {
    assert_eq!(
        default_list_columns(),
        vec!["name", "size", "mtime", "parentdir"]
    );
    assert_eq!(
        normalize_list_columns(&[
            " ".into(),
            "Status".into(),
            "name".into(),
            "status".into(),
            "project".into(),
        ]),
        vec!["name", "status", "project"]
    );
    assert_eq!(column_title("name"), "名前");
    assert_eq!(column_title("status"), "status");
    assert_eq!(column_default_width("name"), -1);
    assert_eq!(column_default_width("size"), 90);
    assert_eq!(column_default_width("mtime"), 150);
    assert_eq!(column_default_width("parentdir"), -1);
    assert_eq!(column_default_width("status"), -1);

    let mut item = Item::new_empty(ItemId::Stored(1), ItemKind::File);
    item.tags
        .push(TypedTag::new(SType::Name, "main.rs"), Origin::Builtin);
    item.tags
        .push(TypedTag::new("status", "todo"), Origin::User);
    item.tags.push(TypedTag::new("status", "wip"), Origin::User);
    item.tags
        .push(TypedTag::new("status", "todo"), Origin::User);
    assert_eq!(format_column_cell(&item, "name"), "main.rs");
    assert_eq!(format_column_cell(&item, "status"), "todo, wip");
    assert_eq!(format_column_cell(&item, "project"), "");
}

#[test]
fn list_label_max_lines_scales_from_single_line_small_to_thumb_height() {
    assert_eq!(list_label_max_lines(CardSize::IconSmall, 960, 600), 1);
    assert_eq!(list_label_max_lines(CardSize::IconMedium, 960, 600), 2);
    assert_eq!(list_label_max_lines(CardSize::IconLarge, 960, 600), 2);
    let mut prev = 2;
    for size in [
        CardSize::Thumb6,
        CardSize::Thumb5,
        CardSize::Thumb4,
        CardSize::Thumb3,
        CardSize::Thumb2,
    ] {
        let lines = list_label_max_lines(size, 960, 600);
        assert!(
            (2..=6).contains(&lines),
            "unexpected line count {lines} for {size:?}"
        );
        assert!(lines >= prev, "{size:?} shrank lines: {lines} < {prev}");
        prev = lines;
    }
}

#[test]
fn compute_auto_column_width_caps_long_text_and_adds_name_click_margin() {
    assert_eq!(
        compute_auto_column_width(
            "size",
            40,
            200,
            CardSize::IconSmall,
            960,
            600,
            false
        ),
        90
    );
    assert_eq!(
        compute_auto_column_width(
            "mtime",
            60,
            200,
            CardSize::IconSmall,
            960,
            600,
            false
        ),
        150
    );

    let short_name = compute_auto_column_width(
        "name",
        30,
        50,
        CardSize::IconSmall,
        960,
        600,
        false,
    );
    // 20 (hpad) + 16 (icon) + 8 (gap) + 50 (text) + 24 (click margin)
    assert_eq!(short_name, 20 + 16 + 8 + 50 + NAME_CLICK_MARGIN_PX);

    let trash_name = compute_auto_column_width(
        "name",
        30,
        50,
        CardSize::IconSmall,
        960,
        600,
        true,
    );
    assert_eq!(trash_name, short_name + 28);

    let capped_name = compute_auto_column_width(
        "name",
        30,
        999,
        CardSize::IconSmall,
        960,
        600,
        false,
    );
    assert_eq!(
        capped_name,
        20 + 16 + 8 + NAME_AUTO_TEXT_MAX_PX + NAME_CLICK_MARGIN_PX
    );

    let capped_other = compute_auto_column_width(
        "parentdir",
        30,
        999,
        CardSize::IconSmall,
        960,
        600,
        false,
    );
    assert_eq!(capped_other, 20 + OTHER_AUTO_COL_MAX_PX + 4);

    let header_bound = compute_auto_column_width(
        "query",
        80,
        0,
        CardSize::IconSmall,
        960,
        600,
        false,
    );
    assert_eq!(header_bound, 80 + 36);
}

#[test]
fn card_display_tags_prioritizes_user_tags_and_fills_with_system_tags() {
    let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
    item.tags
        .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
    item.tags
        .push(TypedTag::new(SType::Name, "main.rs"), Origin::Builtin);
    item.tags
        .push(TypedTag::new("status", "todo"), Origin::User);

    assert!(card_display_tags(&item, 0).is_empty());

    let top2 = card_display_tags(&item, 2);
    assert_eq!(top2.len(), 2);
    assert_eq!(top2[0], TypedTag::new("status", "todo"));
    assert_eq!(top2[1], TypedTag::new(SType::Parentdir, "/tmp"));

    let top4 = card_display_tags(&item, 4);
    assert_eq!(top4.len(), 4);
    assert_eq!(top4[0], TypedTag::new("status", "todo"));
    assert_eq!(top4[1], TypedTag::new(SType::Parentdir, "/tmp"));
    assert_eq!(top4[2], TypedTag::new(SType::Name, "main.rs"));

    let mut sys_only = Item::new_empty(ItemId::Stored(11), ItemKind::File);
    sys_only
        .tags
        .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::Builtin);
    sys_only
        .tags
        .push(TypedTag::new(SType::Name, "a.txt"), Origin::Builtin);
    assert_eq!(card_display_tags(&sys_only, 4).len(), 4);
}

#[test]
fn user_display_tags_exclude_base_and_selector_system_tags() {
    let mut item = Item::new_empty(ItemId::Stored(20), ItemKind::Item);
    item.tags
        .push(TypedTag::new("selector_rank_boost", "2"), Origin::User);
    item.tags
        .push(TypedTag::new(SType::Name, "memo"), Origin::User);
    item.tags
        .push(TypedTag::new(SType::ItemKind, "item"), Origin::User);
    item.tags
        .push(TypedTag::new("project", "visible"), Origin::User);

    let top2 = card_display_tags(&item, 2);
    assert_eq!(
        top2,
        vec![
            TypedTag::new("project", "visible"),
            TypedTag::new(SType::Name, "memo"),
        ]
    );
    assert_eq!(
        select_icon_tag(&item, &ItemIconMode::Top, |_| Some(10)),
        Some(TypedTag::new("project", "visible"))
    );

    let choices =
        item_icon_mode_choices(&["selector_rank_boost".into(), "zebra".into()]);
    assert_eq!(
        choices,
        vec![
            ItemIconMode::Default,
            ItemIconMode::Top,
            ItemIconMode::ByType("name".into()),
            ItemIconMode::ByType("zebra".into()),
            ItemIconMode::ByType("selector_rank_boost".into()),
        ]
    );
}

#[test]
fn thumb_item_kind_and_display_mode_resolve_and_serialize() {
    let mut img = Item::new_empty(ItemId::Stored(1), ItemKind::File);
    img.tags
        .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::File);
    img.tags
        .push(TypedTag::new(SType::Filename, "cat.png"), Origin::File);

    let mut txt = Item::new_empty(ItemId::Stored(2), ItemKind::File);
    txt.tags
        .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::File);
    txt.tags
        .push(TypedTag::new(SType::Filename, "main.rs"), Origin::File);

    let mut dir = Item::new_empty(ItemId::Stored(3), ItemKind::File);
    dir.tags
        .push(TypedTag::new(SType::IsDir, "true"), Origin::File);
    dir.tags
        .push(TypedTag::new(SType::Parentdir, "/tmp"), Origin::File);
    dir.tags
        .push(TypedTag::new(SType::Filename, "docs"), Origin::File);

    let item = Item::new_empty(ItemId::Stored(4), ItemKind::Item);

    let mut gz_txt = Item::new_empty(ItemId::Stored(7), ItemKind::File);
    gz_txt.tags.push(
        TypedTag::new(SType::Itemfile, "/tmp/memo.txt.gz"),
        Origin::File,
    );
    gz_txt
        .tags
        .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);

    let tag_item = Item::new_empty(ItemId::Stored(5), ItemKind::Tag);
    let type_item = Item::new_empty(ItemId::Stored(6), ItemKind::Type);

    assert_eq!(
        ThumbItemKind::ALL
            .iter()
            .map(|k| (k.key(), k.label()))
            .collect::<Vec<_>>(),
        vec![
            ("image", "画像"),
            ("text", "テキスト"),
            ("folder", "フォルダ"),
        ]
    );
    assert_eq!(ThumbItemKind::for_item(&img), Some(ThumbItemKind::Image));
    assert_eq!(ThumbItemKind::for_item(&txt), Some(ThumbItemKind::Text));
    assert_eq!(ThumbItemKind::for_item(&gz_txt), Some(ThumbItemKind::Text));
    assert_eq!(ThumbItemKind::for_item(&dir), Some(ThumbItemKind::Folder));
    assert_eq!(ThumbItemKind::for_item(&item), None);
    assert_eq!(ThumbItemKind::for_item(&tag_item), None);
    assert_eq!(ThumbItemKind::for_item(&type_item), None);

    assert_eq!(ThumbDisplayMode::default(), ThumbDisplayMode::Thumbnail);
    assert_eq!(ThumbDisplayMode::Thumbnail.label(), "サムネイル");
    assert_eq!(ThumbDisplayMode::Icon.label(), "アイコン");

    let mut modes = BTreeMap::new();
    assert_eq!(
        thumb_display_mode_in(&modes, ThumbItemKind::Image),
        ThumbDisplayMode::Thumbnail
    );
    assert_eq!(
        thumb_display_mode_for(&modes, &img),
        ThumbDisplayMode::Thumbnail
    );
    modes.insert("image".to_string(), ThumbDisplayMode::Icon);
    assert_eq!(thumb_display_mode_for(&modes, &img), ThumbDisplayMode::Icon);
    assert_eq!(
        thumb_display_mode_for(&modes, &txt),
        ThumbDisplayMode::Thumbnail
    );
    assert_eq!(
        thumb_display_mode_for(&modes, &tag_item),
        ThumbDisplayMode::Thumbnail
    );
}

#[test]
fn thumb_text_font_size_clamps_and_steps_within_bounds() {
    assert_eq!(THUMB_TEXT_FONT_SIZE_DEFAULT, 12);
    assert_eq!(THUMB_TEXT_FONT_SIZE_MIN, 6);
    assert_eq!(THUMB_TEXT_FONT_SIZE_MAX, 24);
    assert_eq!(clamp_thumb_text_font_size(0), 6);
    assert_eq!(clamp_thumb_text_font_size(12), 12);
    assert_eq!(clamp_thumb_text_font_size(99), 24);
    assert_eq!(step_thumb_text_font_size(6, -1), 6);
    assert_eq!(step_thumb_text_font_size(12, -1), 11);
    assert_eq!(step_thumb_text_font_size(12, 1), 13);
    assert_eq!(step_thumb_text_font_size(24, 1), 24);
}
