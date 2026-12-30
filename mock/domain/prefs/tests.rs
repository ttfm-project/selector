use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::{
    focus_preview_enabled_in, ClickMode, ClickModePrefs, OpenAppPref,
    UiPrefsStore, UI_PREFS_FILE,
};
use crate::browser::prefs::{
    CardSize, DefaultItemIcon, DefaultItemKind, ItemIconMode, ThumbDisplayMode,
    ThumbItemKind,
};
use crate::focus::preview::PreviewKind;
use crate::navigation::layout::PaneSplit;
use crate::test_support::TempHome;

#[test]
fn loads_defaults_when_missing_and_roundtrips_split_and_headers() {
    let dir = TempHome::new("ui-prefs-roundtrip");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.show_headers);
    assert_eq!(store.data.active_pin_set, 0);
    assert!(!store.data.keep_zero_rank_stage);
    assert!(!store.data.split.is_custom());
    assert!(!dir.join(UI_PREFS_FILE).exists());

    let split = PaneSplit {
        pinned_rows: Some(4),
        fav_rows: Some(6),
    };
    store.set_split(split).unwrap();
    store.set_show_headers(false).unwrap();
    store.set_active_pin_set(2).unwrap();
    store.set_keep_zero_rank_stage(true).unwrap();
    assert!(dir.join(UI_PREFS_FILE).exists());

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!reloaded.data.show_headers);
    assert_eq!(reloaded.data.active_pin_set, 2);
    assert!(reloaded.data.keep_zero_rank_stage);
    assert_eq!(reloaded.data.split, split);

    store.reset_split().unwrap();
    let after_reset = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!after_reset.data.show_headers);
    assert_eq!(after_reset.data.active_pin_set, 2);
    assert!(!after_reset.data.split.is_custom());

    fs::write(dir.join(UI_PREFS_FILE), "show_headers = false\n").unwrap();
    let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!legacy.data.show_headers);
    assert_eq!(legacy.data.active_pin_set, 0);

    fs::write(dir.join(UI_PREFS_FILE), "show_headers = [").unwrap();
    assert!(UiPrefsStore::load(dir.to_path_buf()).is_err());

    let ro = TempHome::new("ui-prefs-ro");
    let mut ro_store = UiPrefsStore::load(ro.to_path_buf()).unwrap();
    fs::set_permissions(&*ro, fs::Permissions::from_mode(0o555)).unwrap();
    let err = ro_store.set_split(split);
    let pin_err = ro_store.set_active_pin_set(3);
    fs::set_permissions(&*ro, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(err.is_err());
    assert!(pin_err.is_err());
    assert!(!ro_store.data.split.is_custom());
    assert_eq!(ro_store.data.active_pin_set, 0);
}

#[test]
fn focus_preview_enabled_persists_and_legacy_modes_are_ignored() {
    let dir = TempHome::new("ui-prefs-preview-modes");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    let mut enabled = BTreeMap::new();
    enabled.insert(PreviewKind::Text.key().to_string(), false);
    store.set_focus_preview_enabled(enabled).unwrap();
    let raw = fs::read_to_string(dir.join(UI_PREFS_FILE)).unwrap();
    assert!(!raw.contains("focus_preview_modes"), "{raw}");

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(focus_preview_enabled_in(
        &reloaded.data.focus_preview_enabled,
        PreviewKind::Image
    ));
    assert!(!focus_preview_enabled_in(
        &reloaded.data.focus_preview_enabled,
        PreviewKind::Text
    ));

    fs::write(
        dir.join(UI_PREFS_FILE),
        "[focus_preview_modes]\nimage = \"icon\"\n",
    )
    .unwrap();
    let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(legacy.data.focus_text_font_size, 13);

    let mut font_store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    font_store.set_focus_text_font_size(2).unwrap();
    assert_eq!(font_store.data.focus_text_font_size, 9);
    font_store.set_focus_text_font_size(99).unwrap();
    assert_eq!(font_store.data.focus_text_font_size, 28);
    font_store.set_focus_text_font_size(18).unwrap();
    let reloaded_font = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded_font.data.focus_text_font_size, 18);

    fs::write(dir.join(UI_PREFS_FILE), "focus_text_font_size = 999\n").unwrap();
    let clamped_font = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(clamped_font.data.focus_text_font_size, 28);
}

#[test]
fn click_mode_prefs_normalize_roundtrip_and_preserve_legacy_toml() {
    let dir = TempHome::new("ui-prefs-click-mode");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        store.data.click_mode,
        ClickModePrefs {
            cycle: vec![ClickMode::Replace, ClickMode::Or, ClickMode::And],
            ctrl: ClickMode::Or,
            alt: ClickMode::And,
        }
    );
    assert!(!ClickMode::Replace.requires_type());
    assert!(!ClickMode::Or.requires_type());
    assert!(!ClickMode::And.requires_type());
    assert!(!ClickMode::Diff.requires_type());
    assert!(ClickMode::Nest.requires_type());

    let dirty = ClickModePrefs {
        cycle: vec![
            ClickMode::Nest,
            ClickMode::Or,
            ClickMode::Nest,
            ClickMode::Replace,
        ],
        ctrl: ClickMode::Diff,
        alt: ClickMode::Nest,
    };
    assert_eq!(
        dirty.clone().normalized().cycle,
        vec![ClickMode::Replace, ClickMode::Or, ClickMode::Nest]
    );
    let empty = ClickModePrefs {
        cycle: Vec::new(),
        ctrl: ClickMode::Or,
        alt: ClickMode::And,
    };
    assert_eq!(empty.normalized().cycle, vec![ClickMode::Replace]);

    store.set_click_mode(dirty).unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.click_mode.cycle,
        vec![ClickMode::Replace, ClickMode::Or, ClickMode::Nest]
    );
    assert_eq!(reloaded.data.click_mode.ctrl, ClickMode::Diff);
    assert_eq!(reloaded.data.click_mode.alt, ClickMode::Nest);

    fs::write(
        dir.join(UI_PREFS_FILE),
        "show_headers = false\n[click_mode]\ncycle = []\n",
    )
    .unwrap();
    let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(legacy.data.click_mode.cycle, vec![ClickMode::Replace]);
    assert_eq!(legacy.data.click_mode.ctrl, ClickMode::Or);
    assert_eq!(legacy.data.click_mode.alt, ClickMode::And);
}

#[test]
fn view_mode_sizes_and_columns_normalize_and_roundtrip() {
    let dir = TempHome::new("ui-prefs-view-sizes");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!store.data.list_view);
    assert!(!store.data.view_menu_collapsed);
    assert_eq!(store.data.grid_card_size, CardSize::IconLarge);
    assert_eq!(store.data.list_card_size, CardSize::IconLarge);
    assert_eq!(store.data.item_icon_mode, ItemIconMode::Default);
    assert_eq!(
        store.data.list_columns,
        vec!["name", "size", "mtime", "parentdir"]
    );

    store.set_list_view(true).unwrap();
    store.set_view_menu_collapsed(true).unwrap();
    store.set_grid_card_size(CardSize::Thumb1).unwrap();
    store.set_list_card_size(CardSize::Thumb1).unwrap();
    assert_eq!(store.data.list_card_size, CardSize::Thumb2);
    store
        .set_item_icon_mode(ItemIconMode::ByType(" Status ".into()))
        .unwrap();
    assert_eq!(
        store.data.item_icon_mode,
        ItemIconMode::ByType("status".into())
    );
    store
        .set_list_columns(vec!["status".into(), "size".into()])
        .unwrap();
    assert_eq!(store.data.list_columns, vec!["name", "status", "size"]);

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(reloaded.data.list_view);
    assert!(reloaded.data.view_menu_collapsed);
    assert_eq!(reloaded.data.grid_card_size, CardSize::Thumb1);
    assert_eq!(reloaded.data.list_card_size, CardSize::Thumb2);
    assert_eq!(
        reloaded.data.item_icon_mode,
        ItemIconMode::ByType("status".into())
    );
    assert_eq!(reloaded.data.list_columns, vec!["name", "status", "size"]);

    store.set_item_icon_mode(ItemIconMode::Top).unwrap();
    let reloaded_top = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded_top.data.item_icon_mode, ItemIconMode::Top);

    fs::write(
        dir.join(UI_PREFS_FILE),
        "list_card_size = \"thumb1\"\nlist_columns = [\"project\"]\n",
    )
    .unwrap();
    let clamped = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!clamped.data.view_menu_collapsed);
    assert_eq!(clamped.data.list_card_size, CardSize::Thumb2);
    assert_eq!(clamped.data.item_icon_mode, ItemIconMode::Default);
    assert_eq!(clamped.data.list_columns, vec!["name", "project"]);
    assert!(clamped.data.default_item_icons.is_empty());
}

#[test]
fn default_item_icons_roundtrip_normalize_and_clear() {
    let dir = TempHome::new("ui-prefs-default-item-icons");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.default_item_icons.is_empty());

    store
        .set_default_item_theme_icon(
            DefaultItemKind::Folder,
            Some("folder-open-symbolic".into()),
        )
        .unwrap();
    store
        .set_default_item_symbol(DefaultItemKind::File, " 📄abc ")
        .unwrap();
    assert!(store
        .set_default_item_symbol(DefaultItemKind::File, "   ")
        .is_err());

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.default_item_icons.get("folder"),
        Some(&DefaultItemIcon::Theme("folder-open-symbolic".into()))
    );
    assert_eq!(
        reloaded.data.default_item_icons.get("file"),
        Some(&DefaultItemIcon::Symbol("📄".into()))
    );

    store
        .set_default_item_theme_icon(DefaultItemKind::Folder, None)
        .unwrap();
    let cleared = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!cleared.data.default_item_icons.contains_key("folder"));
    assert_eq!(
        cleared.data.default_item_icons.get("file"),
        Some(&DefaultItemIcon::Symbol("📄".into()))
    );
}

#[test]
fn ui_prefs_persists_thumb_display_modes_per_kind() {
    use crate::browser::prefs::thumb_display_mode_in;

    let dir = TempHome::new("ui-prefs-thumb-display-modes");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.thumb_display_modes.is_empty());

    store
        .set_thumb_display_mode(ThumbItemKind::Image, ThumbDisplayMode::Icon)
        .unwrap();
    store
        .set_thumb_display_mode(ThumbItemKind::Folder, ThumbDisplayMode::Icon)
        .unwrap();

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        thumb_display_mode_in(
            &reloaded.data.thumb_display_modes,
            ThumbItemKind::Image
        ),
        ThumbDisplayMode::Icon
    );
    assert_eq!(
        thumb_display_mode_in(
            &reloaded.data.thumb_display_modes,
            ThumbItemKind::Folder
        ),
        ThumbDisplayMode::Icon
    );
    assert_eq!(
        thumb_display_mode_in(
            &reloaded.data.thumb_display_modes,
            ThumbItemKind::Text
        ),
        ThumbDisplayMode::Thumbnail
    );

    store
        .set_thumb_display_mode(
            ThumbItemKind::Image,
            ThumbDisplayMode::Thumbnail,
        )
        .unwrap();
    let cleared = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        thumb_display_mode_in(
            &cleared.data.thumb_display_modes,
            ThumbItemKind::Image
        ),
        ThumbDisplayMode::Thumbnail
    );
    assert_eq!(
        thumb_display_mode_in(
            &cleared.data.thumb_display_modes,
            ThumbItemKind::Folder
        ),
        ThumbDisplayMode::Icon
    );
}

#[test]
fn ui_prefs_persists_item_icon_and_drops_legacy_note_key() {
    let dir = TempHome::new("ui-prefs-item-drops-legacy-note");
    std::fs::write(
        dir.join("ui.toml"),
        "[default_item_icons]\nnote = \"symbol:📝\"\n",
    )
    .unwrap();
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!store.data.default_item_icons.contains_key("note"));

    store
        .set_default_item_symbol(DefaultItemKind::Item, "📄")
        .unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.default_item_icons.get("item"),
        Some(&DefaultItemIcon::Symbol("📄".into()))
    );
}

#[test]
fn ui_prefs_persists_and_clamps_thumb_text_font_size() {
    let dir = TempHome::new("ui-prefs-thumb-text-font");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(store.data.thumb_text_font_size, 12);

    store.set_thumb_text_font_size(2).unwrap();
    assert_eq!(store.data.thumb_text_font_size, 6);
    store.set_thumb_text_font_size(99).unwrap();
    assert_eq!(store.data.thumb_text_font_size, 24);
    store.set_thumb_text_font_size(16).unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.data.thumb_text_font_size, 16);

    fs::write(dir.join(UI_PREFS_FILE), "thumb_text_font_size = 999\n").unwrap();
    let clamped = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(clamped.data.thumb_text_font_size, 24);

    fs::write(dir.join(UI_PREFS_FILE), "thumb_text_font_size = 1\n").unwrap();
    let clamped_min = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(clamped_min.data.thumb_text_font_size, 6);
}

#[test]
fn ui_prefs_roundtrips_open_app_overrides_and_keeps_legacy_default() {
    let dir = TempHome::new("ui-prefs-open-apps");
    fs::write(dir.join(UI_PREFS_FILE), "show_headers = true\n").unwrap();
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.open_apps.is_empty());

    store
        .set_open_app_override("MD".into(), Some(OpenAppPref::BuiltinEditor))
        .unwrap();
    store
        .set_open_app_override(
            "png".into(),
            Some(OpenAppPref::DesktopApp("org.example.Viewer.desktop".into())),
        )
        .unwrap();
    store
        .set_open_app_override(
            "txt".into(),
            Some(OpenAppPref::Command("code".into())),
        )
        .unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.open_apps.get("md"),
        Some(&OpenAppPref::BuiltinEditor)
    );
    assert_eq!(
        reloaded.data.open_apps.get("png"),
        Some(&OpenAppPref::DesktopApp(
            "org.example.Viewer.desktop".into()
        ))
    );
    assert_eq!(
        reloaded.data.open_apps.get("txt"),
        Some(&OpenAppPref::Command("code".into()))
    );

    store.set_open_app_override("md".into(), None).unwrap();
    let cleared = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!cleared.data.open_apps.contains_key("md"));
}

#[test]
fn list_column_widths_roundtrip_clamp_and_reset() {
    let dir = TempHome::new("ui-prefs-list-col-widths");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.list_column_widths.is_empty());

    store.set_list_column_width("ParentDir", Some(320)).unwrap();
    store.set_list_column_width("size", Some(10)).unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.list_column_widths.get("parentdir"),
        Some(&320)
    );
    assert_eq!(reloaded.data.list_column_widths.get("size"), Some(&40));

    store.set_list_column_width("parentdir", None).unwrap();
    let removed = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!removed.data.list_column_widths.contains_key("parentdir"));
    assert_eq!(removed.data.list_column_widths.get("size"), Some(&40));

    store.reset_list_column_widths().unwrap();
    let reset = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(reset.data.list_column_widths.is_empty());

    fs::write(
        dir.join(UI_PREFS_FILE),
        "[list_column_widths]\n\"\" = 100\nbad = -5\nhuge = 9999\n",
    )
    .unwrap();
    let norm = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(norm.data.list_column_widths.len(), 1);
    assert_eq!(norm.data.list_column_widths.get("huge"), Some(&2000));
}

#[test]
fn side_type_overrides_normalize_disjoint_and_roundtrip() {
    use super::normalize_side_type_overrides;

    let (exp, col) = normalize_side_type_overrides(
        &[
            " name ".into(),
            "extension".into(),
            "".into(),
            "name".into(),
            "status".into(),
        ],
        &["status".into(), " ".into(), "status".into(), "size".into()],
    );
    assert_eq!(exp, vec!["name", "extension"]);
    assert_eq!(col, vec!["status", "size"]);

    let dir = TempHome::new("ui-prefs-side-type-overrides");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(store.data.side_expanded_types.is_empty());
    assert!(store.data.side_collapsed_types.is_empty());

    store
        .set_side_type_overrides(
            vec![" extension ".into(), "album".into()],
            vec!["album".into(), "status".into()],
        )
        .unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded.data.side_expanded_types, vec!["extension"]);
    assert_eq!(reloaded.data.side_collapsed_types, vec!["album", "status"]);
}

#[test]
fn focus_tag_area_prefs_roundtrip_clamp_and_default_on_legacy() {
    use crate::focus::tag_area::model::{
        FocusTagViewMode, STOWED_DRAWER_MAX_H, STOWED_DRAWER_MIN_H,
        TAG_PANEL_MAX_WIDTH, TAG_PANEL_MIN_WIDTH,
    };

    let dir = TempHome::new("ui-prefs-focus-tag-area");
    fs::write(dir.join(UI_PREFS_FILE), "show_headers = true\n").unwrap();
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(store.data.focus_tag_view_mode, FocusTagViewMode::TagList);
    assert!(!store.data.focus_tag_collapsed);
    assert_eq!(store.data.focus_tag_width, None);
    assert_eq!(store.data.focus_stowed_height, None);
    assert!(store.data.focus_stowed_added.is_empty());
    assert!(store.data.focus_stowed_removed.is_empty());

    store
        .set_focus_tag_view_mode(FocusTagViewMode::TagCloud)
        .unwrap();
    store.set_focus_tag_collapsed(true).unwrap();
    store.set_focus_tag_width(Some(240)).unwrap();
    store.set_focus_stowed_height(Some(180)).unwrap();
    store
        .set_focus_stowed_overrides(
            vec!["project".into(), " Size ".into()],
            vec!["name".into(), "project".into()],
        )
        .unwrap();

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(
        reloaded.data.focus_tag_view_mode,
        FocusTagViewMode::TagCloud
    );
    assert!(reloaded.data.focus_tag_collapsed);
    assert_eq!(reloaded.data.focus_tag_width, Some(240));
    assert_eq!(reloaded.data.focus_stowed_height, Some(180));
    assert_eq!(reloaded.data.focus_stowed_added, vec!["project", "size"]);
    assert_eq!(reloaded.data.focus_stowed_removed, vec!["name"]);

    fs::write(
        dir.join(UI_PREFS_FILE),
        "focus_tag_width = 9999\nfocus_stowed_height = 5\n",
    )
    .unwrap();
    let clamped = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(clamped.data.focus_tag_width, Some(TAG_PANEL_MAX_WIDTH));
    assert_eq!(clamped.data.focus_stowed_height, Some(STOWED_DRAWER_MIN_H));

    fs::write(
        dir.join(UI_PREFS_FILE),
        "focus_tag_width = 10\nfocus_stowed_height = 9999\n",
    )
    .unwrap();
    let clamped2 = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(clamped2.data.focus_tag_width, Some(TAG_PANEL_MIN_WIDTH));
    assert_eq!(clamped2.data.focus_stowed_height, Some(STOWED_DRAWER_MAX_H));
}
