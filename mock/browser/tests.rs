mod view_prefs_tests {
    use crate::navigation::favorites::FavoriteIcon;
    use std::collections::BTreeMap;
    use ttfm::types::{ItemId, SType};
    use ttfm::ItemKind;
    use ttfm::{Item, Origin, TypedTag};

    use super::super::prefs::*;

    use super::super::prefs::{
        cache_satisfies, card_display_tags, column_default_width, column_title,
        compute_grid_layout, compute_list_thumb_size, default_list_columns,
        first_icon_grapheme, format_column_cell, item_icon_mode_choices,
        normalize_list_columns, resolve_default_item_icon,
        resolve_default_item_symbol, select_icon_tag, step_view_and_size,
        target_bucket_px, CardSize, DefaultItemIcon, DefaultItemKind,
        ItemIconMode,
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
            step_view_and_size(
                false,
                CardSize::IconSmall,
                CardSize::Thumb3,
                -1
            ),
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
        assert_eq!(
            ItemIconMode::ByType("status".into()).menu_label(),
            "status"
        );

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
            select_icon_tag(
                &empty,
                &ItemIconMode::ByType("status".into()),
                |_| { None }
            ),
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
            select_icon_tag(
                &item,
                &ItemIconMode::ByType("status".into()),
                rank_of
            ),
            Some(TypedTag::new("status", "high"))
        );
        assert_eq!(
            select_icon_tag(
                &item,
                &ItemIconMode::ByType("name".into()),
                |_| None
            ),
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
        let mut vol_tag =
            Item::new_empty(ItemId::Volatile(16), ItemKind::Volatile);
        vol_tag
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        let mut vol_type =
            Item::new_empty(ItemId::Volatile(17), ItemKind::Volatile);
        vol_type
            .tags
            .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);
        assert_eq!(
            DefaultItemKind::for_item(&Item::new_empty(
                ItemId::Volatile(15),
                ItemKind::Volatile
            )),
            DefaultItemKind::File
        );
        assert_eq!(DefaultItemKind::for_item(&vol_tag), DefaultItemKind::Tag);
        assert_eq!(DefaultItemKind::for_item(&vol_type), DefaultItemKind::Type);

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
            DefaultItemKind::Tag.builtin_icon_name(),
            "typedtag-symbolic"
        );
        assert_eq!(
            DefaultItemKind::Type.builtin_icon_name(),
            "typedtag-type-symbolic"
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
        assert_eq!(
            normalize_list_column_width(10),
            Some(LIST_COLUMN_WIDTH_MIN)
        );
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
        assert_eq!(compute_auto_column_width("size", 40, 200), 90);
        assert_eq!(compute_auto_column_width("mtime", 60, 200), 150);

        let short_name = compute_auto_column_width("name", 30, 50);
        // 20 (hpad) + 50 (text) + 24 (click margin)
        assert_eq!(short_name, 20 + 50 + NAME_CLICK_MARGIN_PX);

        let capped_name = compute_auto_column_width("name", 30, 999);
        assert_eq!(
            capped_name,
            20 + NAME_AUTO_TEXT_MAX_PX + NAME_CLICK_MARGIN_PX
        );

        let capped_other = compute_auto_column_width("parentdir", 30, 999);
        assert_eq!(capped_other, 20 + OTHER_AUTO_COL_MAX_PX + 4);

        let header_bound = compute_auto_column_width("query", 80, 0);
        assert_eq!(header_bound, 80 + 36);
    }

    #[test]
    fn compute_media_column_width_tracks_size_and_trash_mode() {
        assert_eq!(MEDIA_COLUMN_TITLE, "❖");
        assert_eq!(
            compute_media_column_width(CardSize::IconSmall, 960, 600, false),
            40
        );
        assert_eq!(
            compute_media_column_width(CardSize::IconSmall, 960, 600, true),
            12 + 28 + 16
        );
        assert_eq!(
            compute_media_column_width(CardSize::IconLarge, 960, 600, false),
            12 + 32
        );
        let (tw, _) = compute_list_thumb_size(CardSize::Thumb6, 960, 600);
        assert_eq!(
            compute_media_column_width(CardSize::Thumb6, 960, 600, false),
            12 + tw
        );
        assert_eq!(
            compute_media_column_width(CardSize::Thumb6, 960, 600, true),
            12 + 28 + tw
        );
    }

    #[test]
    fn columns_button_rect_centers_above_header_bottom_border() {
        let (x, y, w, h) =
            super::super::columns::columns_button_rect(400, 32, 28, 22);
        assert_eq!((w, h), (28, 22));
        assert_eq!(x, 400 - 28 - 4);
        assert_eq!(y, (31 - 22) / 2);
        assert!(y + h <= 31);

        let (_, y_tight, _, h_tight) =
            super::super::columns::columns_button_rect(400, 20, 28, 22);
        assert_eq!(y_tight, 0);
        assert_eq!(h_tight, 22);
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

        let choices = item_icon_mode_choices(&[
            "selector_rank_boost".into(),
            "zebra".into(),
        ]);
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
        assert_eq!(
            thumb_display_mode_for(&modes, &img),
            ThumbDisplayMode::Icon
        );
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
}

mod thumbnail_tests {
    use std::fs;
    use std::sync::mpsc;
    use std::time::Duration;

    use relm4::gtk::gdk_pixbuf::{Colorspace, Pixbuf};
    use ttfm::types::{FileTimestamp, ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    use super::super::thumbnail::{
        decode_image_thumb, load_dir_thumb, load_gztext_thumb, load_text_thumb,
        pop_next_request, thumb_source_for, ThumbCache, ThumbData,
        ThumbQueueState, ThumbRequest, ThumbSource, ThumbWorker,
        DIR_THUMB_LIMIT, TEXT_THUMB_BYTES, TEXT_THUMB_LINES,
    };
    use crate::test_support::TempHome;

    fn req(pos: u32, gen: u64) -> ThumbRequest {
        ThumbRequest {
            position: pos,
            item_id: ItemId::Stored(pos as i64 + 1),
            mtime: None,
            generation: gen,
            target_px: 256,
            source: ThumbSource::None,
        }
    }

    fn write_png(path: &std::path::Path, w: i32, h: i32) {
        let pb = Pixbuf::new(Colorspace::Rgb, true, 8, w, h).unwrap();
        pb.fill(0x2266_aaff);
        pb.savev(path, "png", &[]).unwrap();
    }

    #[test]
    fn queue_prioritizes_visible_top_to_bottom_and_updates_on_scroll() {
        let mut state = ThumbQueueState {
            generation: 1,
            visible_range: Some((10, 14)),
            ..Default::default()
        };
        for pos in [2, 13, 11, 16, 8] {
            state.pending.insert(pos, req(pos, 1));
        }
        state.pending.insert(10, req(10, 0));

        assert_eq!(pop_next_request(&mut state).unwrap().position, 11);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 13);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 16);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 8);
        assert_eq!(pop_next_request(&mut state).unwrap().position, 2);
        assert!(pop_next_request(&mut state).is_none());
    }

    #[test]
    fn cache_serves_downscales_misses_upscales_and_respects_mtime() {
        let mut cache = ThumbCache::default();
        let id = ItemId::Stored(7);
        cache.insert(
            id,
            Some(100),
            ThumbData::RgbaImage {
                width: 512,
                height: 384,
                pixels: vec![0; 512 * 384 * 4],
                rowstride: 512 * 4,
                max_dim: 512,
                is_original: false,
            },
        );
        assert!(cache.get(id, Some(100), 256).is_some());
        assert!(cache.get(id, Some(100), 512).is_some());
        assert!(cache.get(id, Some(100), 768).is_none());
        assert!(cache.get(id, Some(101), 256).is_none());

        cache.insert(
            id,
            Some(100),
            ThumbData::RgbaImage {
                width: 256,
                height: 192,
                pixels: vec![0; 256 * 192 * 4],
                rowstride: 256 * 4,
                max_dim: 256,
                is_original: false,
            },
        );
        assert!(cache.get(id, Some(100), 512).is_some());

        let small_id = ItemId::Stored(8);
        cache.insert(
            small_id,
            None,
            ThumbData::RgbaImage {
                width: 64,
                height: 48,
                pixels: vec![0; 64 * 48 * 4],
                rowstride: 64 * 4,
                max_dim: 64,
                is_original: true,
            },
        );
        assert!(cache.get(small_id, None, 1024).is_some());
    }

    #[test]
    fn thumb_cache_invalidate_removes_entry_and_updates_bytes() {
        let mut cache = ThumbCache::default();
        let id_a = ItemId::Stored(10);
        let id_b = ItemId::Stored(11);
        cache.insert(
            id_a,
            Some(50),
            ThumbData::TextSnippet {
                lines: vec!["old line".to_string()],
                truncated: false,
            },
        );
        cache.insert(
            id_b,
            Some(50),
            ThumbData::TextSnippet {
                lines: vec!["keep me".to_string()],
                truncated: false,
            },
        );
        cache.invalidate(ItemId::Stored(999));
        assert!(cache.get(id_a, Some(50), 64).is_some());
        assert!(cache.get(id_b, Some(50), 64).is_some());

        cache.invalidate(id_a);
        assert!(cache.get(id_a, Some(50), 64).is_none());
        assert!(cache.get(id_b, Some(50), 64).is_some());

        cache.insert(
            id_a,
            Some(50),
            ThumbData::TextSnippet {
                lines: vec!["new line".to_string()],
                truncated: false,
            },
        );
        assert_eq!(
            cache.get(id_a, Some(50), 64),
            Some(&ThumbData::TextSnippet {
                lines: vec!["new line".to_string()],
                truncated: false,
            })
        );
    }

    #[test]
    fn decoders_scale_large_images_preserve_small_images_and_read_snippets() {
        let dir = TempHome::new("thumb-decoders");
        let big = dir.join("big.png");
        let small = dir.join("small.png");
        write_png(&big, 800, 400);
        write_png(&small, 96, 64);

        match decode_image_thumb(&big, 256) {
            ThumbData::RgbaImage {
                width,
                height,
                is_original,
                ..
            } => {
                assert!(!is_original);
                assert_eq!(width, 256);
                assert_eq!(height, 128);
            }
            other => panic!("unexpected: {other:?}"),
        }

        match decode_image_thumb(&small, 512) {
            ThumbData::RgbaImage {
                width,
                height,
                is_original,
                ..
            } => {
                assert!(is_original);
                assert_eq!(width, 96);
                assert_eq!(height, 64);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let txt = dir.join("lines.txt");
        let body: String = (0..60).map(|i| format!("line {i}\n")).collect();
        fs::write(&txt, body).unwrap();
        match load_text_thumb(&txt) {
            ThumbData::TextSnippet { lines, truncated } => {
                assert_eq!(lines.len(), TEXT_THUMB_LINES);
                assert!(truncated);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let sub = dir.join("sub");
        fs::create_dir_all(&sub).unwrap();
        for i in 0..12 {
            fs::write(sub.join(format!("f{i}.txt")), "x").unwrap();
        }
        match load_dir_thumb(&sub) {
            ThumbData::DirSnippet { entries, truncated } => {
                assert_eq!(entries.len(), DIR_THUMB_LIMIT);
                assert!(truncated);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let gz = dir.join("memo.txt.gz");
        crate::test_support::write_gz(&gz, "alpha\nbeta");
        match load_gztext_thumb(&gz) {
            ThumbData::TextSnippet { lines, truncated } => {
                assert_eq!(lines, vec!["alpha", "beta"]);
                assert!(!truncated);
            }
            other => panic!("unexpected: {other:?}"),
        }

        let big_gz = dir.join("big.txt.gz");
        let big_body = "あ".repeat(TEXT_THUMB_BYTES);
        crate::test_support::write_gz(&big_gz, &big_body);
        match load_gztext_thumb(&big_gz) {
            ThumbData::TextSnippet { truncated, .. } => assert!(truncated),
            other => panic!("unexpected: {other:?}"),
        }

        let mut gz_item = Item::new_empty(ItemId::Stored(11), ItemKind::File);
        gz_item.tags.push(
            TypedTag::new(SType::Itemfile, gz.to_string_lossy().as_ref()),
            Origin::File,
        );
        gz_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
        assert_eq!(
            thumb_source_for(&gz_item),
            ThumbSource::TextFile {
                path: gz,
                mtime: None,
                is_gz: true,
            }
        );

        let generic = Item::new_empty(ItemId::Stored(12), ItemKind::Item);
        assert_eq!(thumb_source_for(&generic), ThumbSource::None);

        let mut item = Item::new_empty(ItemId::Stored(10), ItemKind::File);
        item.intrinsic.mtime = Some(FileTimestamp(42));
        item.tags.push(
            TypedTag::new(SType::Parentdir, dir.to_string_lossy().as_ref()),
            Origin::Builtin,
        );
        item.tags
            .push(TypedTag::new(SType::Filename, "big.png"), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, "big.png"), Origin::Builtin);
        assert_eq!(
            thumb_source_for(&item),
            ThumbSource::Image {
                path: big,
                mtime: Some(42)
            }
        );
    }

    #[test]
    fn worker_runs_serially_and_jumps_to_updated_visible_range() {
        let (tx, rx) = mpsc::channel();
        let worker = ThumbWorker::with_sink(move |res| {
            let _ = tx.send(res.position);
        });
        worker.set_visible_range(Some((0, 2)));
        for pos in [2, 0, 1, 20, 21] {
            worker.enqueue(req(pos, 0));
        }
        let first = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(first, 0);
        worker.set_visible_range(Some((20, 22)));

        let mut rest = Vec::new();
        for _ in 0..4 {
            rest.push(rx.recv_timeout(Duration::from_secs(1)).unwrap());
        }
        assert!(rest.contains(&20) && rest.contains(&21));
    }
}

mod items_tests {
    use relm4::gtk::gio;
    use relm4::gtk::glib;
    use ttfm::types::ItemId;
    use ttfm::{Item, ItemKind};

    use super::super::{
        same_prefix_in_store, should_handle_scroller_page,
        should_page_near_end, step_page_check_wait,
    };

    fn sample_item(id: i64) -> Item {
        Item::new_empty(ItemId::Stored(id), ItemKind::File)
    }

    #[test]
    fn near_end_pages_only_when_enabled_and_within_one_page() {
        assert!(!should_page_near_end(false, 900.0, 100.0, 1000.0));
        assert!(!should_page_near_end(true, 500.0, 0.0, 1000.0));
        assert!(!should_page_near_end(true, 799.0, 100.0, 1000.0));
        assert!(should_page_near_end(true, 800.0, 100.0, 1000.0));
        assert!(should_page_near_end(true, 900.0, 100.0, 1000.0));
    }

    #[test]
    fn same_prefix_in_store_counts_matching_leading_items() {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let items = [sample_item(1), sample_item(2), sample_item(3)];
        for item in &items[..2] {
            store.append(&glib::BoxedAnyObject::new(item.clone()));
        }
        assert_eq!(same_prefix_in_store(&store, &items), 2);

        let replaced = [sample_item(1), sample_item(9), sample_item(3)];
        assert_eq!(same_prefix_in_store(&store, &replaced), 1);
    }

    #[test]
    fn show_focus_disables_stack_target_and_dimmer_accepts_drops() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());

            assert!(items.stack.can_target());
            let controllers = items.focus.dimmer.observe_controllers();
            let has_drop_target = (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .any(|obj| obj.is::<gtk::DropTarget>());
            assert!(has_drop_target);

            let item = sample_item(1);
            items.show(false, false, &[item], Some(false), &[], None);
            assert!(!items.stack.can_target());
            assert!(items.focus.dimmer.is_visible());

            items.show(false, false, &[], None, &[], None);
            assert!(items.stack.can_target());
            assert!(!items.focus.dimmer.is_visible());
        });
    }

    #[test]
    fn show_focus_renders_properties_only_for_single_tag_or_type() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;
            use ttfm::TagType;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::domain::tags::parse_tag;
            use crate::focus::model::{virtual_tag_item, virtual_type_item};
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());

            let find_props = || -> Vec<String> {
                let mut cur = items.focus.card.first_child();
                while let Some(child) = cur {
                    if child.widget_name() == "focus-type-props" {
                        let mut out = Vec::new();
                        let mut inner = child.first_child();
                        while let Some(badge) = inner {
                            if let Some(lbl) =
                                badge.downcast_ref::<gtk::Label>()
                            {
                                out.push(lbl.label().to_string());
                            }
                            inner = badge.next_sibling();
                        }
                        return out;
                    }
                    cur = child.next_sibling();
                }
                Vec::new()
            };

            let tag = virtual_tag_item(&parse_tag("status:todo").unwrap());
            let tag_props = crate::focus::model::type_property_badges(
                &db.type_properties(
                    &crate::focus::model::focus_type_for_definition(&tag)
                        .unwrap(),
                ),
            );
            items.show(false, false, &[tag], None, &tag_props, None);
            assert_eq!(
                find_props(),
                vec!["戦略: Append", "区分: ユーザー定義", "型: string"]
            );

            let builtin = virtual_type_item(&TagType::from("size"));
            let builtin_props = crate::focus::model::type_property_badges(
                &db.type_properties(
                    &crate::focus::model::focus_type_for_definition(&builtin)
                        .unwrap(),
                ),
            );
            items.show(false, false, &[builtin], None, &builtin_props, None);
            assert_eq!(
                find_props(),
                vec!["戦略: 編集不可", "区分: 組み込み", "型: integer"]
            );

            items.show(false, false, &[sample_item(1)], None, &[], None);
            assert!(find_props().is_empty());

            let stack = vec![
                virtual_type_item(&TagType::from("size")),
                virtual_type_item(&TagType::from("name")),
            ];
            items.show(false, false, &stack, None, &[], None);
            assert!(find_props().is_empty());

            let tag_all =
                ttfm::TypedTag::new(ttfm::types::SType::TypedTag, "*");
            items.show(
                false,
                false,
                &[virtual_tag_item(&tag_all)],
                None,
                &[],
                None,
            );
            assert!(find_props().is_empty());
            let mut has_hint = false;
            let mut cur = items.focus.card.first_child();
            while let Some(child) = cur {
                if child.widget_name() == "focus-meta-hint" {
                    has_hint = true;
                }
                cur = child.next_sibling();
            }
            assert!(has_hint);
        });
    }

    #[test]
    fn show_delete_preview_toggles_bar_and_focus_readonly_actions() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::super::{DeleteBannerIcon, Items};
        use crate::app::Msg;
        use crate::domain::db::Db;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    sink.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(640, 480, &overlay);

            let bar = items.preview_bar.clone();
            assert!(!bar.is_visible());
            assert!(bar.margin_start() >= 6);
            assert!(bar.margin_end() >= 8);

            items.show_delete_preview(Some((
                DeleteBannerIcon::Tags,
                "以下のアイテムから work:a を取り除く",
                "対象アイテム: 2 件 / 定義削除: 1 件",
                true,
            )));
            items.show(false, false, &[sample_item(1)], Some(false), &[], None);
            assert!(bar.is_visible());

            let header = bar
                .first_child()
                .and_downcast::<gtk::Box>()
                .expect("preview header row");
            assert_eq!(header.widget_name(), "delete-preview-header");
            let icon = header
                .first_child()
                .and_downcast::<gtk::Box>()
                .expect("target icon box");
            let confirm = icon
                .next_sibling()
                .and_downcast::<gtk::Button>()
                .expect("confirm button");
            let cancel = confirm
                .next_sibling()
                .and_downcast::<gtk::Button>()
                .expect("cancel button");
            let detail = header
                .next_sibling()
                .and_downcast::<gtk::Label>()
                .expect("detail label");
            assert!(detail.wraps());
            assert_eq!(detail.ellipsize(), gtk::pango::EllipsizeMode::None);
            let confirm_lbl = confirm
                .child()
                .and_downcast::<gtk::Label>()
                .expect("confirm inner label");
            assert!(confirm_lbl.wraps());
            assert_eq!(
                visible_preview_icon_name(&icon).as_deref(),
                Some("delete-preview-icon-tags")
            );
            assert!(confirm.has_css_class("destructive-action"));
            assert!(confirm.is_sensitive());
            assert_eq!(detail.text(), "対象アイテム: 2 件 / 定義削除: 1 件");

            items.show_delete_preview(Some((
                DeleteBannerIcon::Items,
                "更新後ラベル",
                "更新後詳細",
                false,
            )));
            assert_eq!(
                visible_preview_icon_name(&icon).as_deref(),
                Some("delete-preview-icon-items")
            );
            assert!(!confirm.is_sensitive());
            assert_eq!(
                confirm.parent().as_ref(),
                Some(header.upcast_ref::<gtk::Widget>())
            );
            assert_eq!(
                cancel.parent().as_ref(),
                Some(header.upcast_ref::<gtk::Widget>())
            );
            assert_eq!(confirm.label().as_deref(), Some("更新後ラベル"));
            assert_eq!(detail.text(), "更新後詳細");

            let card_buttons = || -> Vec<String> {
                let mut names = Vec::new();
                let mut stack =
                    vec![items.focus.card.clone().upcast::<gtk::Widget>()];
                while let Some(w) = stack.pop() {
                    if let Some(b) = w.downcast_ref::<gtk::Button>() {
                        if let Some(l) = b.label() {
                            names.push(l.to_string());
                        } else if let Some(lbl) = b.child().and_then(|c| {
                            let mut cur = c.first_child();
                            while let Some(n) = cur {
                                if let Ok(lbl) =
                                    n.clone().downcast::<gtk::Label>()
                                {
                                    return Some(lbl);
                                }
                                cur = n.next_sibling();
                            }
                            None
                        }) {
                            names.push(lbl.text().to_string());
                        }
                    }
                    let mut child = w.first_child();
                    while let Some(c) = child {
                        stack.push(c.clone());
                        child = c.next_sibling();
                    }
                }
                names
            };
            let has_widget_name = |name: &str| {
                crate::widget_descendants(items.root.upcast_ref())
                    .into_iter()
                    .any(|w| w.widget_name() == name)
            };
            let ro_btns = card_buttons();
            assert!(ro_btns.iter().any(|l| l == "開く"));
            assert!(ro_btns.iter().any(|l| l == "閉じる"));
            assert!(!ro_btns.iter().any(|l| l == "削除"));
            assert!(!ro_btns.iter().any(|l| l == "仮留"));
            assert!(!has_widget_name("focus-more-actions-btn"));

            confirm.emit_clicked();
            cancel.emit_clicked();
            let ctx_main = glib::MainContext::default();
            while ctx_main.iteration(false) {}
            let emitted = seen.borrow().clone();
            assert!(emitted
                .iter()
                .any(|m| matches!(m, Msg::ConfirmDeletePreview)));
            assert!(emitted
                .iter()
                .any(|m| matches!(m, Msg::CancelDeletePreview)));

            items.show_delete_preview(None);
            items.show(false, false, &[sample_item(1)], Some(false), &[], None);
            assert!(!bar.is_visible());
            let rw_btns = card_buttons();
            assert!(!rw_btns.iter().any(|l| l == "削除"));
            assert!(rw_btns.iter().any(|l| l == "仮留"));
            assert!(has_widget_name("focus-more-actions-btn"));
        });
    }

    #[test]
    fn show_focus_applies_preview_modes_nav_and_fallback_classes() {
        crate::on_gtk_thread(|| {
            use std::collections::BTreeMap;
            use std::fs;

            use relm4::gtk;
            use relm4::gtk::prelude::*;
            use ttfm::types::SType;
            use ttfm::{Origin, TypedTag};

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::focus::preview::{
                FocusNav, FocusPreviewMode, PreviewKind,
            };
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;
            use crate::test_support::TempHome;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            let dir = TempHome::new("items-focus-preview");
            fs::write(dir.join("note.txt"), "alpha\nbeta").unwrap();

            let mut item = sample_item(50);
            item.tags.push(
                TypedTag::new(
                    SType::Parentdir,
                    dir.to_string_lossy().to_string(),
                ),
                Origin::Builtin,
            );
            item.tags
                .push(TypedTag::new(SType::Filename, "note.txt"), Origin::File);
            item.tags
                .push(TypedTag::new(SType::Name, "note.txt"), Origin::Builtin);

            items.set_focus_nav(Some(FocusNav {
                index: 0,
                total: 2,
                has_more: true,
            }));
            items.show(
                false,
                false,
                std::slice::from_ref(&item),
                None,
                &[],
                None,
            );
            assert!(items.focus.card.has_css_class("focus-card-medium"));
            assert_eq!(items.focus.card.size_request(), (-1, -1));
            assert!(!items.focus.card.has_css_class("focus-card-large"));
            assert!(items.focus.nav_prev.is_visible());
            assert!(items.focus.nav_next.is_visible());
            assert_eq!(items.focus.nav_prev.valign(), gtk::Align::Fill);
            assert_eq!(items.focus.nav_next.valign(), gtk::Align::Fill);
            assert_eq!(items.focus.nav_prev.margin_top(), 0);
            assert_eq!(items.focus.nav_prev.margin_bottom(), 0);
            assert_eq!(items.focus.nav_prev.margin_start(), 0);
            assert_eq!(items.focus.nav_next.margin_end(), 0);
            let has_scroll = |w: &gtk::Widget| {
                let c = w.observe_controllers();
                (0..c.n_items())
                    .filter_map(|i| c.item(i))
                    .any(|x| x.is::<gtk::EventControllerScroll>())
            };
            assert!(has_scroll(items.focus.dimmer.upcast_ref()));
            assert!(has_scroll(items.focus.card.upcast_ref()));
            assert!(!items.focus.nav_prev.is_sensitive());
            assert!(items.focus.nav_next.is_sensitive());

            items.set_focus_preview_mode(FocusPreviewMode::Large);
            items.show(
                false,
                false,
                std::slice::from_ref(&item),
                None,
                &[],
                None,
            );
            assert!(items.focus.card.has_css_class("focus-card-large"));

            let mut disabled = BTreeMap::new();
            disabled.insert(PreviewKind::Text.key().to_string(), false);
            items.set_focus_preview_enabled(&disabled);
            items.show(false, false, &[item], None, &[], None);
            assert!(!items.focus.card.has_css_class("focus-card-medium"));
            assert!(!items.focus.card.has_css_class("focus-card-large"));

            items.show(false, false, &[], None, &[], None);
            assert!(!items.focus.nav_prev.is_visible());
            assert!(!items.focus.nav_next.is_visible());
        });
    }

    fn visible_preview_icon_name(
        container: &relm4::gtk::Box,
    ) -> Option<String> {
        use relm4::gtk::prelude::*;

        let mut child = container.first_child();
        while let Some(w) = child {
            if w.is_visible() {
                return Some(w.widget_name().to_string());
            }
            child = w.next_sibling();
        }
        None
    }

    fn collect_checkboxes(
        root: &relm4::gtk::Widget,
    ) -> Vec<relm4::gtk::Widget> {
        use relm4::gtk::prelude::*;

        let mut all = vec![root.clone()];
        let mut idx = 0;
        while idx < all.len() {
            let mut child = all[idx].first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                all.push(c);
            }
            idx += 1;
        }
        all.into_iter()
            .filter(|w| w.widget_name() == "trash-checkbox")
            .collect()
    }

    fn pump_once() {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
    }

    #[test]
    fn trash_checkbox_visible_and_checked_sync_in_grid_and_list() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(640, 480, &overlay);

            let list = [sample_item(1), sample_item(2)];
            items.set_items(&list, false);
            items.show(false, false, &[], None, &[], None);
            pump_once();

            let grid_root: gtk::Widget = items.grid.clone().upcast();
            let cbs = collect_checkboxes(&grid_root);
            assert_eq!(cbs.len(), 2);
            assert!(cbs.iter().all(|c| !c.is_visible()));

            items.toggle_selected(0);
            items.show(false, true, &[], None, &[], None);
            pump_once();
            assert!(items.stack.has_css_class("trash-mode"));
            assert!(!crate::widget_descendants(items.root.upcast_ref())
                .into_iter()
                .any(|w| w.has_css_class("floating-action-pill")));
            let checked: Vec<bool> = collect_checkboxes(&grid_root)
                .into_iter()
                .map(|c| c.has_css_class("trash-checkbox-checked"))
                .collect();
            assert_eq!(checked, vec![true, false]);

            items.select_all();
            items.show(true, true, &[], None, &[], None);
            pump_once();
            let col_root: gtk::Widget = items.column.clone().upcast();
            let col_cbs = collect_checkboxes(&col_root);
            assert_eq!(col_cbs.len(), 2);
            assert!(col_cbs
                .iter()
                .all(|c| c.is_visible()
                    && c.has_css_class("trash-checkbox-checked")));
        });
    }

    #[test]
    fn delete_preview_bar_switches_target_icon_and_confirm_sensitivity() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::{DeleteBannerIcon, Items};
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());

            items.show_delete_preview(Some((
                DeleteBannerIcon::Items,
                "削除",
                "0 件",
                false,
            )));
            assert_eq!(
                visible_preview_icon_name(&items.preview_icon).as_deref(),
                Some("delete-preview-icon-items")
            );
            assert!(!items.preview_confirm.is_sensitive());

            items.show_delete_preview(Some((
                DeleteBannerIcon::Tags,
                "除去",
                "1 件",
                true,
            )));
            assert_eq!(
                visible_preview_icon_name(&items.preview_icon).as_deref(),
                Some("delete-preview-icon-tags")
            );
            assert!(items.preview_confirm.is_sensitive());

            items.show_delete_preview(Some((
                DeleteBannerIcon::Types,
                "除去",
                "1 件",
                true,
            )));
            assert_eq!(
                visible_preview_icon_name(&items.preview_icon).as_deref(),
                Some("delete-preview-icon-types")
            );
            assert_eq!(
                preview_icon_pixel_sizes(&items.preview_icon),
                vec![
                    ("delete-preview-icon-items".to_string(), 20),
                    ("delete-preview-icon-tags".to_string(), 24),
                    ("delete-preview-icon-types".to_string(), 24),
                ]
            );
        });
    }

    fn preview_icon_pixel_sizes(
        container: &relm4::gtk::Box,
    ) -> Vec<(String, i32)> {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        let mut out = Vec::new();
        let mut child = container.first_child();
        while let Some(w) = child {
            if let Ok(img) = w.clone().downcast::<gtk::Image>() {
                out.push((img.widget_name().to_string(), img.pixel_size()));
            }
            child = w.next_sibling();
        }
        out
    }

    #[test]
    fn typedtag_symbolic_svg_has_baked_rotation() {
        let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resource/icon/typedtag-symbolic.svg");
        let svg = std::fs::read_to_string(&svg_path)
            .expect("typedtag-symbolic.svg must exist");
        assert!(!svg.contains("transform="), "{svg}");
        assert!(svg.contains("<path"), "{svg}");
    }

    #[test]
    fn trash_mode_rubberband_merges_prior_selection() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(&[sample_item(1), sample_item(2)], false);
            items.toggle_selected(0);
            items.show(false, true, &[], None, &[], None);

            *items.shared.rubberband_base.borrow_mut() =
                Some(items.shared.selection.selection().copy());
            items.shared.selection.select_item(1, true);
            assert_eq!(
                items.selected(),
                vec![ItemId::Stored(1), ItemId::Stored(2)]
            );

            items.shared.rubberband_base.borrow_mut().take();
            items.toggle_selected(0);
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);
        });
    }

    #[test]
    fn trash_mode_rubberband_survives_gesture_click_stopped() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::gdk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(&[sample_item(1), sample_item(2)], false);
            items.toggle_selected(0);
            items.show(false, true, &[], None, &[], None);

            let ctrls = items.stack.observe_controllers();
            let click = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
                .find(|c| {
                    c.button() == gdk::BUTTON_PRIMARY
                        && c.propagation_phase()
                            == gtk::PropagationPhase::Capture
                })
                .expect("stack must have primary capture GestureClick");
            click.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
            click.emit_by_name::<()>("stopped", &[]);

            items.shared.selection.select_item(1, true);
            assert_eq!(
                items.selected(),
                vec![ItemId::Stored(1), ItemId::Stored(2)]
            );

            items.toggle_selected(0);
            assert!(items.shared.rubberband_base.borrow().is_none());
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

            items.clear_selection();
            assert!(items.selected().is_empty());
        });
    }

    #[test]
    fn selecting_items_does_not_create_floating_action_pill() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(&[sample_item(1), sample_item(2)], false);
            items.toggle_selected(0);
            items.toggle_selected(1);
            items.show(false, false, &[], None, &[], None);

            let has_pill = crate::widget_descendants(items.root.upcast_ref())
                .into_iter()
                .any(|w| w.has_css_class("floating-action-pill"));
            assert!(!has_pill);
        });
    }

    #[test]
    fn trash_checkbox_does_not_expand_list_row_horizontally() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::make_trash_checkbox;

            let cb = make_trash_checkbox(
                true,
                false,
                gtk::Align::Start,
                gtk::Align::Center,
                false,
            );
            assert!(!cb.compute_expand(gtk::Orientation::Horizontal));
            assert!(!cb.compute_expand(gtk::Orientation::Vertical));
        });
    }

    #[test]
    fn should_merge_trash_rubberband_requires_trash_and_no_modifiers() {
        use relm4::gtk::gdk::ModifierType;

        use super::super::should_merge_trash_rubberband;

        assert!(should_merge_trash_rubberband(
            true,
            false,
            ModifierType::empty()
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            false,
            ModifierType::CONTROL_MASK
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            false,
            ModifierType::SHIFT_MASK
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            false,
            ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK
        ));
        assert!(!should_merge_trash_rubberband(
            false,
            false,
            ModifierType::empty()
        ));
        assert!(!should_merge_trash_rubberband(
            true,
            true,
            ModifierType::empty()
        ));
    }

    #[test]
    fn shift_deselect_cursor_paints_pointer_and_box_minus() {
        use relm4::gtk::cairo;

        use super::super::{paint_shift_deselect_cursor, SHIFT_CURSOR_SIZE};

        let size = SHIFT_CURSOR_SIZE;
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, size, size)
                .unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        paint_shift_deselect_cursor(&cr, size).unwrap();
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        let alpha_at =
            |x: i32, y: i32| -> u8 { bytes[((y * size + x) * 4 + 3) as usize] };

        let pointer_ink = (12..29)
            .flat_map(|y| (1..13).map(move |x| alpha_at(x, y)))
            .any(|a| a > 0);
        let box_border_ink = (7..18)
            .flat_map(|y| (12..23).map(move |x| alpha_at(x, y)))
            .any(|a| a > 0);
        assert!(pointer_ink);
        assert!(box_border_ink);

        for y in 11..=13 {
            for x in 16..=18 {
                assert_eq!(
                    alpha_at(x, y),
                    0,
                    "box interior must be clear at ({x}, {y})"
                );
            }
        }

        for (cx, cy) in [(12, 7), (22, 7), (12, 17), (22, 17)] {
            assert!(
                alpha_at(cx, cy) > 0,
                "box corner ({cx}, {cy}) must have ink"
            );
        }
        assert!(alpha_at(17, 7) > 0, "top-edge center dash must have ink");
        for x in [14, 15, 19, 20] {
            assert_eq!(
                alpha_at(x, 7),
                0,
                "top edge must have transparent gap at x={x}"
            );
        }

        assert!(alpha_at(27, 4) > 0, "minus bar must be upper-right of box");
        assert_eq!(alpha_at(27, 21), 0, "lower-right area must stay clear");
    }

    #[test]
    fn build_shift_deselect_cursor_has_texture_and_hotspot() {
        crate::on_gtk_thread(|| {
            use super::super::{
                build_shift_deselect_cursor, SHIFT_CURSOR_HOTSPOT_X,
                SHIFT_CURSOR_HOTSPOT_Y,
            };

            let cursor = build_shift_deselect_cursor();
            assert!(cursor.texture().is_some());
            assert_eq!(cursor.hotspot_x(), SHIFT_CURSOR_HOTSPOT_X);
            assert_eq!(cursor.hotspot_y(), SHIFT_CURSOR_HOTSPOT_Y);
        });
    }

    #[test]
    fn shift_after_key_tracks_shift_press_release_and_mask() {
        use relm4::gtk::gdk::{Key, ModifierType};

        use super::super::shift_after_key;

        assert!(shift_after_key(Key::Shift_L, ModifierType::empty(), true));
        assert!(shift_after_key(Key::Shift_R, ModifierType::empty(), true));
        assert!(!shift_after_key(
            Key::Shift_R,
            ModifierType::SHIFT_MASK,
            false
        ));
        assert!(shift_after_key(Key::a, ModifierType::SHIFT_MASK, true));
        assert!(!shift_after_key(Key::a, ModifierType::CONTROL_MASK, true));
    }

    #[test]
    fn trash_shift_cursor_tracks_trash_mode_and_shift_state() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::{column_listview, Items};
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            let listview = column_listview(&items.column)
                .expect("columnview must have listview child");
            let targets: [gtk::Widget; 4] = [
                items.stack.clone().upcast(),
                items.grid.clone().upcast(),
                items.column.clone().upcast(),
                listview,
            ];
            let assert_none = || {
                assert!(targets.iter().all(|w| w.cursor().is_none()));
            };
            let assert_active = || {
                assert!(targets.iter().all(|w| {
                    w.cursor().and_then(|c| c.texture()).is_some()
                }));
            };

            assert_none();

            items.show(false, true, &[], None, &[], None);
            assert_none();

            items.shift_cursor.set_shift(true);
            assert_active();

            items.shift_cursor.set_shift(false);
            assert_none();

            items.shift_cursor.set_shift(true);
            assert_active();
            items.show(false, false, &[], None, &[], None);
            assert_none();
        });
    }

    #[test]
    fn item_drag_handles_do_not_set_grab_cursor() {
        crate::on_gtk_thread(|| {
            use relm4::gtk::{self, glib, prelude::*};

            use super::super::{Items, HANDLE};
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(&[sample_item(1)], false);
            let _win = crate::test_window(600, 400, &items.root);
            let main = glib::MainContext::default();
            for _ in 0..20 {
                main.iteration(false);
            }

            let find_handles = |root: &gtk::Widget| -> Vec<gtk::Widget> {
                crate::widget_descendants(root)
                    .into_iter()
                    .filter(|w| w.has_css_class(HANDLE))
                    .collect()
            };

            let grid_handles = find_handles(items.grid.upcast_ref());
            assert!(!grid_handles.is_empty());
            assert!(grid_handles.iter().all(|w| w.cursor().is_none()));

            items.show(true, false, &[], None, &[], None);
            for _ in 0..20 {
                main.iteration(false);
            }
            let col_handles = find_handles(items.column.upcast_ref());
            assert!(!col_handles.is_empty());
            assert!(col_handles.iter().all(|w| w.cursor().is_none()));
        });
    }

    #[test]
    fn select_all_except_selects_only_non_excluded_items() {
        crate::on_gtk_thread(|| {
            use std::collections::HashSet;

            use relm4::gtk;

            use crate::app::Msg;
            use crate::browser::Items;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(
                &[sample_item(1), sample_item(2), sample_item(3)],
                false,
            );
            let excluded = HashSet::from([ItemId::Stored(2)]);
            items.select_all_except(&excluded);
            assert_eq!(
                items.selected(),
                vec![ItemId::Stored(1), ItemId::Stored(3)]
            );
        });
    }

    #[test]
    fn items_grid_and_list_sizes_preserve_selection_and_update_columns() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::prefs::CardSize;
            use crate::app::Msg;
            use crate::browser::Items;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(&[sample_item(1), sample_item(2)], false);
            items.toggle_selected(1);
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

            items.set_grid_size(CardSize::Thumb2);
            assert_eq!(items.grid.min_columns(), 2);
            assert_eq!(items.grid.max_columns(), 2);
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

            items.set_list_columns(&["status".into(), "size".into()]);
            let ids: Vec<String> = (0..items.column.columns().n_items())
                .filter_map(|i| items.column.columns().item(i))
                .filter_map(|o| o.downcast::<gtk::ColumnViewColumn>().ok())
                .filter_map(|c| c.id().map(|s| s.to_string()))
                .collect();
            assert_eq!(ids, vec!["name", "status", "size"]);
            assert_eq!(items.selected(), vec![ItemId::Stored(2)]);
        });
    }

    #[test]
    fn ctrl_wheel_helper_steps_grid_and_list_sizes_and_emits_msgs() {
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            use relm4::gtk;

            use super::super::prefs::CardSize;
            use super::super::step_card_size_by_wheel;
            use crate::app::Msg;
            use crate::browser::Items;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let seen_c = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    seen_c.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.show(false, false, &[], None, &[], None);

            assert!(step_card_size_by_wheel(
                &items.shared,
                &items.stack,
                &items.grid,
                &items.column,
                &items.grid_scroller,
                &items.column_scroller,
                &items.column_page,
                &items.view_menu,
                1
            ));
            assert_eq!(items.shared.grid_size.get(), CardSize::Thumb6);
            let main = glib::MainContext::default();
            while main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [Msg::SetGridCardSize(CardSize::Thumb6)]
            ));

            items.set_grid_size(CardSize::Thumb1);
            assert!(!step_card_size_by_wheel(
                &items.shared,
                &items.stack,
                &items.grid,
                &items.column,
                &items.grid_scroller,
                &items.column_scroller,
                &items.column_page,
                &items.view_menu,
                1
            ));
            assert_eq!(items.shared.grid_size.get(), CardSize::Thumb1);

            items.show(true, false, &[], None, &[], None);
            items.set_list_size(CardSize::Thumb2);
            assert!(!step_card_size_by_wheel(
                &items.shared,
                &items.stack,
                &items.grid,
                &items.column,
                &items.grid_scroller,
                &items.column_scroller,
                &items.column_page,
                &items.view_menu,
                -1
            ));
            assert!(step_card_size_by_wheel(
                &items.shared,
                &items.stack,
                &items.grid,
                &items.column,
                &items.grid_scroller,
                &items.column_scroller,
                &items.column_page,
                &items.view_menu,
                1
            ));
            assert_eq!(items.shared.list_size.get(), CardSize::Thumb3);
            while main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [Msg::SetListCardSize(CardSize::Thumb3)]
            ));
        });
    }

    #[test]
    fn crisp_identicon_sizes_round_to_grid_multiples_and_scale() {
        use super::super::crisp_identicon_sizes;

        assert_eq!(crisp_identicon_sizes(16, 1), (15, 15));
        assert_eq!(crisp_identicon_sizes(16, 2), (15, 30));
        assert_eq!(crisp_identicon_sizes(24, 2), (20, 40));
        assert_eq!(crisp_identicon_sizes(32, 1), (30, 30));
        assert_eq!(crisp_identicon_sizes(40, 2), (40, 80));
        assert_eq!(crisp_identicon_sizes(0, 0), (5, 5));
        assert_eq!(crisp_identicon_sizes(15, -1), (15, 15));
    }

    #[test]
    fn focus_top_bar_left_margin_clears_inner_id_cutout() {
        use crate::focus::focus_top_bar_left_margin;

        assert_eq!(focus_top_bar_left_margin(0, 18), 0);
        assert_eq!(focus_top_bar_left_margin(60, 18), 46);
        assert_eq!(focus_top_bar_left_margin(60, 14), 50);
        assert_eq!(focus_top_bar_left_margin(10, 18), 0);
    }

    #[test]
    fn select_overflow_indices_drops_lowest_priority_actions_first() {
        use crate::focus::select_overflow_indices;

        // (index, width, priority): 4=primary, 3=pin, 2=append, 1=show_as_item
        let items = [(0, 100, 4), (1, 100, 2), (2, 120, 1), (3, 90, 3)];
        assert!(select_overflow_indices(600, 120, 10, &items).is_empty());
        // Dropping index 2 (120px) leaves 120 + 100+100+90 + 3*10 = 440 <= 450.
        assert_eq!(select_overflow_indices(450, 120, 10, &items), vec![2]);
        // Tighter width drops index 2 (prio 1), then index 1 (prio 2), then 3 (prio 3).
        assert_eq!(select_overflow_indices(340, 120, 10, &items), vec![2, 1]);
        assert_eq!(
            select_overflow_indices(250, 120, 10, &items),
            vec![2, 1, 3]
        );
    }

    #[test]
    fn focus_title_slot_is_homogeneous_stack_and_keeps_card_bounds() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(800, 600, &overlay);

            let mut item = sample_item(77);
            item.tags.push(
                ttfm::TypedTag::new(ttfm::types::SType::Name, "hi"),
                ttfm::Origin::User,
            );
            items.show(false, false, &[item], Some(false), &[], None);
            let main = glib::MainContext::default();
            while main.iteration(false) {}

            let slot = crate::widget_descendants(items.focus.card.upcast_ref())
                .into_iter()
                .find(|w| w.widget_name() == "focus-title-slot")
                .and_then(|w| w.downcast::<gtk::Stack>().ok())
                .expect("focus-title-slot must be a gtk::Stack");
            assert!(slot.is_hhomogeneous());
            assert!(slot.is_vhomogeneous());
            assert_eq!(slot.visible_child_name().as_deref(), Some("label"));

            let before = items
                .focus
                .card
                .compute_bounds(&items.focus.dimmer)
                .unwrap();
            let label = slot.child_by_name("label").unwrap();
            let click = label
                .observe_controllers()
                .into_iter()
                .filter_map(|c| {
                    c.ok().and_then(|o| o.downcast::<gtk::GestureClick>().ok())
                })
                .next()
                .expect("label click controller");
            click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
            while main.iteration(false) {}
            assert_eq!(slot.visible_child_name().as_deref(), Some("entry"));
            let during = items
                .focus
                .card
                .compute_bounds(&items.focus.dimmer)
                .unwrap();
            assert_eq!(
                (before.x(), before.y(), before.width(), before.height()),
                (during.x(), during.y(), during.width(), during.height())
            );

            let entry = slot
                .child_by_name("entry")
                .and_then(|w| w.downcast::<gtk::Entry>().ok())
                .unwrap();
            let keys = entry
                .observe_controllers()
                .into_iter()
                .filter_map(|c| {
                    c.ok().and_then(|o| {
                        o.downcast::<gtk::EventControllerKey>().ok()
                    })
                })
                .next()
                .expect("entry key controller");
            keys.emit_by_name::<bool>(
                "key-pressed",
                &[
                    &relm4::gtk::gdk::Key::Escape,
                    &0u32,
                    &relm4::gtk::gdk::ModifierType::empty(),
                ],
            );
            while main.iteration(false) {}
            assert_eq!(slot.visible_child_name().as_deref(), Some("label"));
            let after = items
                .focus
                .card
                .compute_bounds(&items.focus.dimmer)
                .unwrap();
            assert_eq!(
                (before.x(), before.y(), before.width(), before.height()),
                (after.x(), after.y(), after.width(), after.height())
            );
        });
    }

    #[test]
    fn set_selection_drop_hover_marks_only_selected_bound_cells() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(800, 600, &overlay);
            items.set_items(
                &[sample_item(1), sample_item(2), sample_item(3)],
                false,
            );
            items.toggle_selected(0);
            items.toggle_selected(1);
            let main = relm4::gtk::glib::MainContext::default();
            while main.iteration(false) {}

            items.shared.set_selection_drop_hover(true);
            let grid_active: Vec<_> =
                crate::widget_descendants(items.grid.upcast_ref())
                    .into_iter()
                    .filter(|w| w.has_css_class("item-drop-group-active"))
                    .collect();
            let col_active: Vec<_> =
                crate::widget_descendants(items.column.upcast_ref())
                    .into_iter()
                    .filter(|w| w.has_css_class("item-drop-group-active"))
                    .collect();
            assert_eq!(grid_active.len(), 2);
            // 2 selected items x 2 bound clickable cells (❖ media + name).
            assert_eq!(col_active.len(), 4);

            items.shared.set_selection_drop_hover(false);
            let cleared: Vec<_> =
                crate::widget_descendants(items.root.upcast_ref())
                    .into_iter()
                    .filter(|w| w.has_css_class("item-drop-group-active"))
                    .collect();
            assert!(cleared.is_empty());
        });
    }

    #[test]
    fn list_row_hover_highlights_media_and_name_together_without_metadata() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;
            use relm4::gtk::prelude::*;

            use super::super::state::TrackKind;
            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(800, 600, &overlay);
            let item1 = sample_item(1);
            let item2 = sample_item(2);
            items.set_items(&[item1.clone(), item2.clone()], false);
            items.show(true, false, &[], None, &[], None);
            let main = relm4::gtk::glib::MainContext::default();
            while main.iteration(false) {}

            let hovered_for = |id: ItemId| -> Vec<gtk::Widget> {
                crate::widget_descendants(items.column.upcast_ref())
                    .into_iter()
                    .filter(|w| w.has_css_class("item-row-hover"))
                    .filter(|w| w.widget_name() == id.to_string())
                    .collect()
            };
            let all_hovered = || -> Vec<gtk::Widget> {
                crate::widget_descendants(items.column.upcast_ref())
                    .into_iter()
                    .filter(|w| w.has_css_class("item-row-hover"))
                    .collect()
            };

            items
                .shared
                .set_list_cell_hover(TrackKind::MediaCell, Some(item1.id));
            let row1 = hovered_for(item1.id);
            assert_eq!(row1.len(), 2);
            assert!(row1.iter().any(|w| w.has_css_class("item-media-row")));
            assert!(row1.iter().any(|w| w.has_css_class("item-row")
                && w.has_css_class("item-drag-handle")));
            assert!(hovered_for(item2.id).is_empty());
            assert_eq!(all_hovered().len(), 2);

            // Moving from media cell to name cell on the same row keeps hover.
            items
                .shared
                .set_list_cell_hover(TrackKind::NameCell, Some(item1.id));
            items
                .shared
                .clear_list_cell_hover_if(TrackKind::MediaCell, item1.id);
            assert_eq!(hovered_for(item1.id).len(), 2);

            // Moving to row 2 shifts both cells cleanly.
            items
                .shared
                .set_list_cell_hover(TrackKind::NameCell, Some(item2.id));
            items
                .shared
                .clear_list_cell_hover_if(TrackKind::NameCell, item1.id);
            assert!(hovered_for(item1.id).is_empty());
            assert_eq!(hovered_for(item2.id).len(), 2);

            items
                .shared
                .clear_list_cell_hover_if(TrackKind::NameCell, item2.id);
            assert!(all_hovered().is_empty());
        });
    }

    #[test]
    fn select_only_range_to_and_ids_add_follow_explorer_semantics() {
        crate::on_gtk_thread(|| {
            use relm4::gtk;

            use super::super::Items;
            use crate::app::Msg;
            use crate::domain::db::Db;
            use crate::kit::overlay::Panel;
            use crate::kit::UiShell;

            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            let list = [
                sample_item(1),
                sample_item(2),
                sample_item(3),
                sample_item(4),
            ];
            items.set_items(&list, false);

            items.select_only(1);
            assert_eq!(items.selected(), vec![list[1].id]);

            items.select_range_to(3);
            assert_eq!(
                items.selected(),
                vec![list[1].id, list[2].id, list[3].id]
            );

            // Plain new selection replaces prior multi-selection.
            items.select_only(0);
            assert_eq!(items.selected(), vec![list[0].id]);

            // Stage Shift+Click helper adds matching IDs without dropping existing.
            let added = items.select_ids_add(&[list[2].id, list[3].id]);
            assert_eq!(added, 2);
            assert_eq!(
                items.selected(),
                vec![list[0].id, list[2].id, list[3].id]
            );

            items.clear_selection();
            assert!(items.selected().is_empty());
        });
    }

    #[test]
    fn step_page_check_wait_counts_down_and_triggers_once() {
        assert_eq!(step_page_check_wait(0), (0, false));
        assert_eq!(step_page_check_wait(2), (1, false));
        assert_eq!(step_page_check_wait(1), (0, true));
    }

    #[test]
    fn should_handle_scroller_page_matches_active_view_only() {
        assert!(should_handle_scroller_page(false, false));
        assert!(should_handle_scroller_page(true, true));
        assert!(!should_handle_scroller_page(false, true));
        assert!(!should_handle_scroller_page(true, false));
    }

    #[test]
    fn inactive_scroller_does_not_emit_next_page() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::super::Items;
        use crate::app::Msg;
        use crate::domain::db::Db;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sink = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    sink.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.set_items(&[sample_item(1)], true);
            items.show(false, false, &[], None, &[], None);

            let vadj = items.column_scroller.vadjustment();
            vadj.configure(0.0, 0.0, 400.0, 10.0, 100.0, 400.0);
            pump_once();

            let next_pages = seen
                .borrow()
                .iter()
                .filter(|m| matches!(m, Msg::NextPage))
                .count();
            assert_eq!(next_pages, 0);
            assert!(items.shared.can_page.get());
        });
    }

    #[test]
    fn list_view_columns_auto_size_with_trailing_spacer_and_no_cap() {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::super::Items;
        use crate::app::Msg;
        use crate::domain::db::Db;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            overlay.set_child(Some(&items.root));
            let _win = crate::test_window(960, 600, &overlay);
            items.set_items(&[sample_item(1)], false);
            items.show(true, false, &[], None, &[], None);
            pump_once();

            let cols = items.column.columns();
            let n_cols = cols.n_items();
            assert!(n_cols >= 3);
            let media = cols
                .item(0)
                .and_downcast::<gtk::ColumnViewColumn>()
                .unwrap();
            assert!(media.id().is_none());
            assert_eq!(media.title().as_deref(), Some("❖"));
            assert!(!media.expands());
            assert!(!media.is_resizable());
            assert!(media.sorter().is_none());
            assert!(media.fixed_width() > 0);
            let mut name_fixed = None;
            let mut parentdir_fixed = None;
            for idx in 1..n_cols - 1 {
                let col = cols
                    .item(idx)
                    .and_downcast::<gtk::ColumnViewColumn>()
                    .unwrap();
                assert!(col.id().is_some());
                assert!(
                    !col.expands(),
                    "column {:?} must not expand",
                    col.id()
                );
                assert!(col.is_resizable());
                match col.id().as_deref() {
                    Some("name") => name_fixed = Some(col.fixed_width()),
                    Some("parentdir") => {
                        parentdir_fixed = Some(col.fixed_width())
                    }
                    _ => {}
                }
            }
            assert!(
            name_fixed.is_some_and(|w| w > 0),
            "name column must get auto-computed positive width: {name_fixed:?}"
        );
            assert!(
            parentdir_fixed.is_some_and(|w| w > 0),
            "parentdir column must get auto-computed positive width: {parentdir_fixed:?}"
        );

            let spacer = cols
                .item(n_cols - 1)
                .and_downcast::<gtk::ColumnViewColumn>()
                .unwrap();
            assert!(spacer.id().is_none());
            assert!(spacer.expands());
            assert!(!spacer.is_resizable());
            assert!(spacer.sorter().is_none());

            let find_name_label = || {
                crate::widget_descendants(items.column.upcast_ref())
                    .into_iter()
                    .filter(|w| w.has_css_class("item-row"))
                    .find(|w| w.widget_name() == sample_item(1).id.to_string())
                    .and_then(|row| {
                        crate::widget_descendants(&row)
                            .into_iter()
                            .find_map(|w| w.downcast::<gtk::Label>().ok())
                    })
                    .expect("bound name row label must exist")
            };

            items.set_list_size(crate::browser::prefs::CardSize::IconSmall);
            pump_once();
            let small_lbl = find_name_label();
            assert_eq!(small_lbl.max_width_chars(), -1);
            assert!(!small_lbl.wraps());
            assert_eq!(
                small_lbl.ellipsize(),
                gtk::pango::EllipsizeMode::Middle
            );

            items.set_list_size(crate::browser::prefs::CardSize::IconMedium);
            pump_once();
            let med_lbl = find_name_label();
            assert!(med_lbl.wraps());
            assert!(med_lbl.lines() >= 2);
        });
    }

    #[test]
    fn non_trash_rubberband_clears_even_after_base_gen_advances_unless_repressed(
    ) {
        use relm4::gtk;

        use super::super::Items;
        use crate::app::Msg;
        use crate::domain::db::Db;
        use crate::kit::overlay::Panel;
        use crate::kit::UiShell;

        crate::on_gtk_thread(|| {
            let db = Db::shared_samples();
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let items = Items::new(&shell, db.clone());
            items.shared.non_trash_rubberband.set(true);
            super::super::input::schedule_rubberband_reset(&items.shared);
            // Simulate refresh() calling clear_rubberband_base() before idle runs.
            items.shared.clear_rubberband_base();
            pump_once();
            assert!(!items.shared.non_trash_rubberband.get());

            // A new press bumps non_trash_rb_gen so a stale idle must not clear it.
            items.shared.non_trash_rubberband.set(true);
            super::super::input::schedule_rubberband_reset(&items.shared);
            items
                .shared
                .non_trash_rb_gen
                .set(items.shared.non_trash_rb_gen.get().wrapping_add(1));
            pump_once();
            assert!(items.shared.non_trash_rubberband.get());
        });
    }
}

mod view_menu_tests {
    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use super::super::menus::{add_column, move_column, remove_column};
    use super::super::prefs::CardSize;
    use super::super::view_menu::{
        badge_anchor_ratio, chevron_is_hovered, compute_badge_x,
        mini_indicator_center_y, mini_indicator_shape,
        mini_slider_right_reserve, mini_tick_height, slider_long_mark_index,
        MiniIndicatorShape, ViewMenu,
    };
    use crate::app::Msg;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;

    #[test]
    fn slider_long_mark_index_points_to_icon_large() {
        assert_eq!(
            slider_long_mark_index(),
            CardSize::IconLarge.slider_index()
        );
        assert_eq!(slider_long_mark_index(), 2);
    }

    #[test]
    fn badge_positioning_and_mini_slider_helpers_follow_view_mode() {
        assert!((badge_anchor_ratio(false) - (4.5 / 8.0)).abs() < 1e-6);
        assert!((badge_anchor_ratio(true) - (4.0 / 7.0)).abs() < 1e-6);
        assert!(compute_badge_x(20, 40, 0.5) == 0);
        let grid_x = compute_badge_x(300, 40, badge_anchor_ratio(false));
        let expected_mid = 10.0 + 280.0 * (4.5 / 8.0);
        assert!((f64::from(grid_x) + 20.0 - expected_mid).abs() <= 1.0);
        assert!(
            mini_slider_right_reserve(true) > mini_slider_right_reserve(false)
        );
        assert_eq!(mini_indicator_shape(false), MiniIndicatorShape::Circle);
        assert_eq!(
            mini_indicator_shape(true),
            MiniIndicatorShape::DownTriangle
        );
        assert!((mini_tick_height(false) - 2.5).abs() < 1e-6);
        assert!((mini_tick_height(true) - 4.0).abs() < 1e-6);
        assert!(
            mini_indicator_center_y() + 1.9 <= 7.0 - mini_tick_height(false)
        );
    }

    #[test]
    fn view_menu_starts_expanded_and_toggles_collapsed_state_with_msg() {
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let seen_c = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    seen_c.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let menu = ViewMenu::new(&shell);

            assert!(menu.controls.is_visible());
            assert!(menu.size_badge.is_visible());
            assert!(!menu.size_badge.can_target());
            assert!(!menu.mini_slider.is_visible());
            assert!(!menu.mini_slider.can_target());
            assert_eq!(menu.mini_slider.content_height(), 7);
            assert!(!menu.bar.has_css_class("items-view-menu-collapsed"));
            assert!(menu.toggle_btn.has_css_class("items-view-menu-toggle"));
            assert_eq!(
                menu.size_icon.icon_name().as_deref(),
                Some("user-home-symbolic")
            );
            assert_eq!(menu.size_label.label(), "大");
            let first_ctrl = menu.controls.first_child().unwrap();
            let last_ctrl = menu.controls.last_child().unwrap();
            assert_eq!(first_ctrl.widget_name(), "items-size-slider-overlay");
            assert_eq!(last_ctrl.widget_name(), "items-view-toggle");
            let open_chevron = menu
                .toggle_btn
                .child()
                .and_downcast::<gtk::DrawingArea>()
                .expect("open toggle must use DrawingArea chevron");
            assert_eq!(open_chevron.widget_name(), "items-view-menu-chevron");
            assert_eq!(open_chevron.content_width(), 32);
            assert_eq!(open_chevron.content_height(), 10);

            menu.toggle_btn.emit_clicked();
            assert!(!menu.controls.is_visible());
            assert!(!menu.size_badge.is_visible());
            assert!(menu.mini_slider.is_visible());
            assert!(menu.bar.has_css_class("items-view-menu-collapsed"));
            let chevron = menu
                .toggle_btn
                .child()
                .and_downcast::<gtk::DrawingArea>()
                .expect("collapsed toggle must keep DrawingArea chevron");
            assert_eq!(chevron, open_chevron);
            assert_eq!(chevron.content_width(), 32);
            assert_eq!(chevron.content_height(), 6);
            let ctx_main = glib::MainContext::default();
            while ctx_main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [Msg::SetViewMenuCollapsed(true)]
            ));

            menu.toggle_btn.emit_clicked();
            assert!(menu.controls.is_visible());
            assert!(menu.size_badge.is_visible());
            assert!(!menu.mini_slider.is_visible());
            assert!(!menu.bar.has_css_class("items-view-menu-collapsed"));
            assert_eq!(chevron.content_width(), 32);
            assert_eq!(chevron.content_height(), 10);
            while ctx_main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [Msg::SetViewMenuCollapsed(false)]
            ));

            menu.set_collapsed(true);
            assert!(!menu.controls.is_visible());
            assert!(!menu.size_badge.is_visible());
            while ctx_main.iteration(false) {}
            assert!(seen.take().is_empty());
        });
    }

    #[test]
    fn column_order_helpers_keep_name_first_and_mutate_others() {
        let cols = vec![
            "name".into(),
            "size".into(),
            "status".into(),
            "mtime".into(),
        ];
        assert_eq!(move_column(&cols, 0, 1), cols);
        assert_eq!(move_column(&cols, 1, -1), cols);
        assert_eq!(
            move_column(&cols, 2, -1),
            vec!["name", "status", "size", "mtime"]
        );
        assert_eq!(
            remove_column(&cols, "status"),
            vec!["name", "size", "mtime"]
        );
        assert_eq!(remove_column(&cols, "name"), cols);
        assert_eq!(
            add_column(&cols, "project"),
            vec!["name", "size", "status", "mtime", "project"]
        );
    }

    #[test]
    fn chevron_hover_tracks_whole_bar_only_when_collapsed() {
        assert!(!chevron_is_hovered(false, false, false));
        assert!(!chevron_is_hovered(false, false, true));
        assert!(chevron_is_hovered(false, true, false));
        assert!(chevron_is_hovered(true, false, true));
        assert!(chevron_is_hovered(true, true, false));
        assert!(!chevron_is_hovered(true, false, false));
    }

    #[test]
    fn thumb_font_controls_show_on_thumbnail_sizes_and_emit_steps() {
        use std::cell::RefCell;
        use std::rc::Rc;

        crate::on_gtk_thread(|| {
            let (tx, rx) = relm4::channel::<Msg>();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let seen_c = seen.clone();
            glib::MainContext::default().spawn_local(async move {
                while let Some(msg) = rx.recv().await {
                    seen_c.borrow_mut().push(msg);
                }
            });
            let overlay = gtk::Overlay::new();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let menu = ViewMenu::new(&shell);

            assert!(!menu.thumb_font_box.is_visible());
            menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 12);
            assert!(menu.thumb_font_box.is_visible());
            assert!(menu.thumb_font_dec.is_sensitive());
            assert!(menu.thumb_font_inc.is_sensitive());

            menu.thumb_font_inc.emit_clicked();
            menu.thumb_font_dec.emit_clicked();
            menu.thumb_font_dec.emit_clicked();
            let main = glib::MainContext::default();
            while main.iteration(false) {}
            assert!(matches!(
                seen.take().as_slice(),
                [
                    Msg::SetThumbTextFontSize(13),
                    Msg::SetThumbTextFontSize(12),
                    Msg::SetThumbTextFontSize(11),
                ]
            ));

            menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 6);
            assert!(!menu.thumb_font_dec.is_sensitive());
            assert!(menu.thumb_font_inc.is_sensitive());

            menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 24);
            assert!(menu.thumb_font_dec.is_sensitive());
            assert!(!menu.thumb_font_inc.is_sensitive());

            menu.sync(true, CardSize::Thumb4, CardSize::IconLarge, &[], 12);
            assert!(!menu.thumb_font_box.is_visible());
            menu.sync(true, CardSize::Thumb4, CardSize::Thumb3, &[], 12);
            assert!(menu.thumb_font_box.is_visible());
        });
    }
}
