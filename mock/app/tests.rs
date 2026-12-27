use std::fs;
use std::os::unix::fs::PermissionsExt;

use relm4::gtk::gdk;
use ttfm::types::ItemId;
use ttfm::TagType;

use super::focus::{
    copy_image_to_clipboard, inspector_targets_for, refresh_focus_items_from,
    resolve_focused_items,
};
use super::query::commit_draft_into;
use super::routing::{
    blocked_by_delete_preview, blocked_by_focus, focus_key_action,
    is_click_inside_preview_area, is_click_inside_side, key_action,
    should_auto_clear_finder, KeyAction,
};
use super::startup::startup_in;
use super::{
    delete_preview_banner_icon, delete_preview_banner_texts,
    delete_preview_query, AllSelection, ChipTarget, DeleteTargetKind,
    LeftPaneMsg, Msg, QueryApplyMode, SingleChip,
};
use crate::model::db::{Db, DeleteSummary, PAGE_SIZE};
use crate::model::favorites::{FavoritesStore, FAVORITES_FILE};
use crate::model::history::HISTORY_FILE;
use crate::model::pane_layout::{PaneArea, PaneSplit};
use crate::model::query::{ChipQueryRole, QueryBar, QueryFunc, STAR_QUERY};
use crate::model::tags::{parse_tag, virtual_type_item};
use crate::model::ui_prefs::{ClickMode, UiPrefsStore, UI_PREFS_FILE};
use crate::test_support::TempHome;
use crate::ui::dnd::{Payload, Zone};
use crate::ui::items::DeleteBannerIcon;

#[test]
fn invalid_home_keeps_history_persistence() {
    let dir = TempHome::new("startup-invalid-home");
    fs::write(dir.join(FAVORITES_FILE), "home = \"a:1 |\"\n").unwrap();
    fs::write(dir.join(HISTORY_FILE), "status:todo\n").unwrap();

    let mut started = startup_in(Ok(dir.to_path_buf()));
    assert!(!started.problems.is_empty());
    assert_eq!(started.query.committed, STAR_QUERY);
    assert!(started.query.submit("project:selector").unwrap());

    let saved = fs::read_to_string(dir.join(HISTORY_FILE)).unwrap();
    assert!(saved.ends_with("project:selector\n"), "{saved}");
}

#[test]
fn commit_draft_resets_whitespace_only_draft_and_startup_keeps_home() {
    let mut bar = QueryBar::new(STAR_QUERY);
    bar.set_draft("   ");
    assert!(commit_draft_into(&mut bar).is_none());
    assert_eq!(bar.history_slice().entries[0].text, STAR_QUERY);

    bar.set_draft("  status:todo  ");
    assert_eq!(
        commit_draft_into(&mut bar).as_deref(),
        Some("  status:todo  ")
    );

    let dir = TempHome::new("startup-ro-history");
    fs::write(dir.join(FAVORITES_FILE), "home = \"status:todo\"\n").unwrap();
    fs::set_permissions(&*dir, fs::Permissions::from_mode(0o555)).unwrap();
    let started = startup_in(Ok(dir.to_path_buf()));
    fs::set_permissions(&*dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!started.problems.is_empty());
    assert_eq!(started.query.committed, "status:todo");
}

#[test]
fn startup_loads_ui_prefs_and_falls_back_on_corrupt_file() {
    let dir = TempHome::new("startup-ui-prefs");
    let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    let split = PaneSplit {
        pinned_rows: Some(4),
        fav_rows: Some(6),
    };
    prefs.set_split(split).unwrap();
    prefs.set_show_headers(false).unwrap();

    let started = startup_in(Ok(dir.to_path_buf()));
    assert!(started.problems.is_empty(), "{:?}", started.problems);
    assert!(!started.ui_prefs.data.show_headers);
    assert_eq!(started.ui_prefs.data.split, split);

    fs::write(dir.join(UI_PREFS_FILE), "show_headers = [").unwrap();
    let broken = startup_in(Ok(dir.to_path_buf()));
    assert!(!broken.problems.is_empty());
    assert!(broken.ui_prefs.data.show_headers);
    assert!(!broken.ui_prefs.data.split.is_custom());
}

#[test]
fn startup_syncs_and_clamps_active_pin_set_from_ui_prefs() {
    let dir = TempHome::new("startup-pin-set");
    let mut favs = FavoritesStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(favs.create_pin_set().unwrap(), 1);
    let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    prefs.set_active_pin_set(1).unwrap();

    let started = startup_in(Ok(dir.to_path_buf()));
    assert!(started.problems.is_empty(), "{:?}", started.problems);
    assert_eq!(started.favorites.active_pin_set(), 1);
    assert_eq!(started.ui_prefs.data.active_pin_set, 1);

    prefs.set_active_pin_set(9).unwrap();
    let clamped = startup_in(Ok(dir.to_path_buf()));
    assert!(clamped.problems.is_empty(), "{:?}", clamped.problems);
    assert_eq!(clamped.favorites.active_pin_set(), 1);
    assert_eq!(clamped.ui_prefs.data.active_pin_set, 1);
}

#[test]
fn key_action_routes_undo_redo_only_when_not_typing_or_overlaid() {
    let none = gdk::ModifierType::empty();
    let ctrl = gdk::ModifierType::CONTROL_MASK;
    let ctrl_shift = ctrl | gdk::ModifierType::SHIFT_MASK;
    let ctrl_alt = ctrl | gdk::ModifierType::ALT_MASK;

    assert!(matches!(
        key_action(gdk::Key::z, ctrl, false, false),
        Some(KeyAction::Emit(Msg::UndoQuery))
    ));
    assert!(matches!(
        key_action(gdk::Key::Z, ctrl, false, false),
        Some(KeyAction::Emit(Msg::UndoQuery))
    ));
    assert!(matches!(
        key_action(gdk::Key::y, ctrl, false, false),
        Some(KeyAction::Emit(Msg::RedoQuery))
    ));
    assert!(matches!(
        key_action(gdk::Key::Z, ctrl_shift, false, false),
        Some(KeyAction::Emit(Msg::RedoQuery))
    ));

    assert!(key_action(gdk::Key::z, none, false, false).is_none());
    assert!(key_action(gdk::Key::z, ctrl_alt, false, false).is_none());
    assert!(key_action(gdk::Key::y, ctrl_shift, false, false).is_none());
    assert!(key_action(gdk::Key::z, ctrl, true, false).is_none());
    assert!(key_action(gdk::Key::z, ctrl, false, true).is_none());
    assert!(matches!(
        key_action(gdk::Key::c, ctrl, false, false),
        Some(KeyAction::Emit(Msg::CopySelection))
    ));
    assert!(matches!(
        key_action(gdk::Key::a, ctrl, false, false),
        Some(KeyAction::Emit(Msg::SelectAll))
    ));
    assert!(matches!(
        key_action(gdk::Key::A, ctrl, false, false),
        Some(KeyAction::Emit(Msg::SelectAll))
    ));
    assert!(key_action(gdk::Key::a, ctrl_shift, false, false).is_none());
    assert!(key_action(gdk::Key::a, ctrl, true, false).is_none());
    assert!(key_action(gdk::Key::a, ctrl, false, true).is_none());
    assert!(key_action(gdk::Key::c, ctrl_shift, false, false).is_none());
    assert!(key_action(gdk::Key::c, ctrl, true, false).is_none());
    assert!(key_action(gdk::Key::c, ctrl, false, true).is_none());
    assert!(key_action(gdk::Key::Escape, none, false, false).is_some());
    assert!(key_action(gdk::Key::Escape, none, true, false).is_none());
}

#[test]
fn focus_key_action_routes_arrows_when_focused_and_defers_text_copy() {
    let none = gdk::ModifierType::empty();
    let ctrl = gdk::ModifierType::CONTROL_MASK;

    assert!(matches!(
        focus_key_action(gdk::Key::Left, none, true, false, false, false),
        Some(KeyAction::Emit(Msg::StepFocus(-1)))
    ));
    assert!(matches!(
        focus_key_action(gdk::Key::Right, none, true, false, false, false),
        Some(KeyAction::Emit(Msg::StepFocus(1)))
    ));
    assert!(
        focus_key_action(gdk::Key::Left, none, false, false, false, false)
            .is_none()
    );
    assert!(
        focus_key_action(gdk::Key::Left, ctrl, true, false, false, false)
            .is_none()
    );
    assert!(
        focus_key_action(gdk::Key::c, ctrl, true, true, false, false).is_none()
    );
    assert!(matches!(
        focus_key_action(gdk::Key::c, ctrl, true, false, false, false),
        Some(KeyAction::Emit(Msg::CopySelection))
    ));
    assert!(matches!(
        focus_key_action(gdk::Key::p, none, true, false, false, false),
        Some(KeyAction::Emit(Msg::ToggleFocusedStagePin))
    ));
    assert!(matches!(
        focus_key_action(gdk::Key::P, none, true, false, false, false),
        Some(KeyAction::Emit(Msg::ToggleFocusedStagePin))
    ));
    assert!(matches!(
        focus_key_action(gdk::Key::Delete, none, true, false, false, false),
        Some(KeyAction::Emit(Msg::DeleteFocused))
    ));
    for (k, st, focused, typing, overlaid) in [
        (gdk::Key::p, none, false, false, false),
        (gdk::Key::p, ctrl, true, false, false),
        (gdk::Key::p, none, true, true, false),
        (gdk::Key::p, none, true, false, true),
        (gdk::Key::Delete, none, false, false, false),
        (gdk::Key::Delete, ctrl, true, false, false),
        (gdk::Key::Delete, none, true, true, false),
        (gdk::Key::Delete, none, true, false, true),
    ] {
        assert!(
            focus_key_action(k, st, focused, false, typing, overlaid).is_none()
        );
    }
}

#[test]
fn copy_image_to_clipboard_writes_texture_and_file_list() {
    crate::on_gtk_thread(|| {
        use relm4::gtk::prelude::*;

        let dir = TempHome::new("app-copy-image");
        let path = dir.join("dot.png");
        let tex = gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &relm4::gtk::glib::Bytes::from_static(&[0, 128, 255, 255]),
            4,
        );
        fs::write(&path, tex.save_to_png_bytes()).unwrap();
        let display = gdk::Display::default().expect("display");
        copy_image_to_clipboard(&display, &path).unwrap();
        let content = display.clipboard().content().expect("content");
        assert!(content.formats().contains_type(gdk::Texture::static_type()));
        assert!(content
            .formats()
            .contains_type(gdk::FileList::static_type()));
    });
}

#[test]
fn resolve_focused_items_keeps_stored_type_and_tag_with_only_file_list() {
    let db = Db::with_samples().unwrap();
    let files = db.items("item_kind:file").unwrap();
    assert!(!files.is_empty());

    let mood = TagType::from("mood");
    assert!(db.create_type(&mood).unwrap());
    let stored_type = db.find_type_item(&mood).unwrap();
    assert_eq!(
        resolve_focused_items(
            &db,
            &files,
            &[stored_type.id],
            std::slice::from_ref(&stored_type),
        ),
        vec![stored_type]
    );

    let beta = parse_tag("project:beta").unwrap();
    assert!(db.create_tag(&beta).unwrap());
    let stored_tag = db.find_tag_item(&beta).unwrap();
    assert_eq!(
        resolve_focused_items(
            &db,
            &files,
            &[stored_tag.id],
            std::slice::from_ref(&stored_tag),
        ),
        vec![stored_tag.clone()]
    );

    let todo = parse_tag("status:todo").unwrap();
    assert!(db.create_tag(&todo).unwrap());
    let stored_todo = db.find_tag_item(&todo).unwrap();
    assert_eq!(
        resolve_focused_items(
            &db,
            &files,
            &[stored_tag.id, stored_todo.id],
            &[stored_tag.clone(), stored_todo.clone()],
        ),
        vec![stored_tag, stored_todo]
    );

    let virtual_type = virtual_type_item(&TagType::from("unregistered"));
    assert_eq!(
        resolve_focused_items(
            &db,
            &files,
            &[],
            std::slice::from_ref(&virtual_type)
        ),
        vec![virtual_type]
    );

    let file_id = files[0].id;
    assert_eq!(
        resolve_focused_items(&db, &files, &[file_id], &[]),
        vec![files[0].clone()]
    );
}

#[test]
fn blocked_by_focus_guards_only_query_bar_edits_and_drops() {
    let blocked = [
        Msg::ReplaceBlock(0, "status:todo".into()),
        Msg::DeleteBlock(0),
        Msg::SelectBlock(0, false),
        Msg::WrapBlocks,
        Msg::ToggleRawMode,
        Msg::UpdateDraft("status:".into()),
        Msg::CommitDraft,
        Msg::Dropped(Payload::Query("a:1".into()), Zone::Query),
        Msg::Dropped(Payload::Func(QueryFunc::Sum), Zone::QueryBlock(0)),
    ];
    for msg in &blocked {
        assert!(blocked_by_focus(msg, true), "must block {msg:?}");
        assert!(!blocked_by_focus(msg, false), "must allow {msg:?}");
    }

    let allowed = [
        Msg::SetQuery("a:1".into()),
        Msg::AppendQuery("&".into(), "b:2".into()),
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Or,
            target: ChipTarget::Tags(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Or,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::And,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: None,
            chip: SingleChip::Tag(parse_tag("a:1").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: None,
            chip: SingleChip::Type(TagType::from("a")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::And,
            func: None,
            chip: SingleChip::Tag(parse_tag("a:1").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::And,
            func: None,
            chip: SingleChip::Type(TagType::from("a")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Not,
            func: None,
            chip: SingleChip::Tag(parse_tag("a:1").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Not,
            func: None,
            chip: SingleChip::Type(TagType::from("a")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Nest,
            func: None,
            chip: SingleChip::Type(TagType::from("a")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: Some(QueryFunc::Count),
            chip: SingleChip::Tag(parse_tag("a:1").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: Some(QueryFunc::Sum),
            chip: SingleChip::Type(TagType::from("a")),
        },
        Msg::ClearSideQuery,
        Msg::LeftPane(LeftPaneMsg::SelectHistory(1)),
        Msg::UndoQuery,
        Msg::RedoQuery,
        Msg::StagedClicked(1),
        Msg::Dropped(Payload::Query("a:1".into()), Zone::Center),
        Msg::Dropped(Payload::Query("a:1".into()), Zone::Stage),
        Msg::DemoteStage(1),
        Msg::RemoveCutType(1),
        Msg::ClearUnpinnedFinder,
        Msg::ToggleView,
        Msg::SetViewMenuCollapsed(true),
        Msg::SetGridCardSize(crate::model::view_prefs::CardSize::Thumb4),
        Msg::SetListCardSize(crate::model::view_prefs::CardSize::Thumb3),
        Msg::SetThumbTextFontSize(14),
        Msg::SetItemIconMode(crate::model::view_prefs::ItemIconMode::Top),
        Msg::SetDefaultItemIcon(
            crate::model::view_prefs::DefaultItemKind::Folder,
            Some("folder-open-symbolic".into()),
        ),
        Msg::SetDefaultItemSymbol(
            crate::model::view_prefs::DefaultItemKind::File,
            "📄".into(),
        ),
        Msg::SetListColumns(vec!["name".into(), "status".into()]),
        Msg::SetListColumnWidth("parentdir".into(), Some(320)),
        Msg::ResetListColumnWidths,
        Msg::Escape,
    ];
    for msg in &allowed {
        assert!(!blocked_by_focus(msg, true), "must allow {msg:?}");
        assert!(!blocked_by_focus(msg, false), "must allow {msg:?}");
    }
}

#[test]
fn should_auto_clear_finder_classifies_outside_and_inside_msgs() {
    let outside = [
        Msg::ClickItem {
            id: ItemId::Stored(1),
            ctrl: false,
            shift: false,
        },
        Msg::ClickBackground,
        Msg::Enter,
        Msg::StagedClicked(1),
        Msg::ReplaceBlock(0, "a:1".into()),
        Msg::UpdateDraft("a:".into()),
        Msg::LeftPane(LeftPaneMsg::SelectHistory(0)),
        Msg::LeftPane(LeftPaneMsg::TogglePaneFocus(PaneArea::Favorites)),
        Msg::LeftPane(LeftPaneMsg::SetLeftPaneSplit(PaneSplit::default())),
        Msg::SetViewMenuCollapsed(true),
        Msg::SetThumbTextFontSize(14),
        Msg::SetItemIconMode(crate::model::view_prefs::ItemIconMode::Top),
        Msg::SetDefaultItemIcon(
            crate::model::view_prefs::DefaultItemKind::Folder,
            None,
        ),
        Msg::SetDefaultItemSymbol(
            crate::model::view_prefs::DefaultItemKind::File,
            "📄".into(),
        ),
        Msg::SetListColumnWidth("parentdir".into(), Some(320)),
        Msg::ResetListColumnWidths,
    ];
    for msg in &outside {
        assert!(should_auto_clear_finder(msg), "must clear on {msg:?}");
    }

    let keep = [
        Msg::SelectionChanged,
        Msg::Refresh,
        Msg::MoreTags(crate::ui::side::TagList::User),
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Tags(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Or,
            target: ChipTarget::Tags(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Or,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::And,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Diff,
            target: ChipTarget::Tags(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Diff,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Nest,
            target: ChipTarget::Types(Vec::new()),
        },
        Msg::ApplyFuncQuery {
            mode: ClickMode::Replace,
            operands: Vec::new(),
        },
        Msg::UpdateClickModePrefs(Default::default()),
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: None,
            chip: SingleChip::Tag(parse_tag("status:todo").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: None,
            chip: SingleChip::Type(TagType::from("status")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::And,
            func: None,
            chip: SingleChip::Tag(parse_tag("status:todo").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::And,
            func: None,
            chip: SingleChip::Type(TagType::from("status")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: Some(QueryFunc::Count),
            chip: SingleChip::Tag(parse_tag("status:todo").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Or,
            func: Some(QueryFunc::Sum),
            chip: SingleChip::Type(TagType::from("status")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Not,
            func: None,
            chip: SingleChip::Tag(parse_tag("status:todo").unwrap()),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Not,
            func: None,
            chip: SingleChip::Type(TagType::from("status")),
        },
        Msg::RemoveChipQuery {
            role: ChipQueryRole::Nest,
            func: None,
            chip: SingleChip::Type(TagType::from("status")),
        },
        Msg::ClearSideQuery,
        Msg::TagSelectionChanged(Vec::new()),
        Msg::TypeSelectionChanged(Vec::new()),
        Msg::FocusTag(parse_tag("status:todo").unwrap()),
        Msg::FocusType(TagType::from("status")),
        Msg::ClearUnpinnedFinder,
        Msg::Dropped(Payload::Query("a:1".into()), Zone::SideFinder),
    ];
    for msg in &keep {
        assert!(!should_auto_clear_finder(msg), "must keep on {msg:?}");
    }
}

#[test]
fn click_inside_side_checks_inspector_and_anchored_panel() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use crate::ui::overlay::Panel;

        let overlay = gtk::Overlay::new();
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let center = gtk::Button::with_label("Center");
        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let side_btn = gtk::Button::with_label("SideTag");
        inspector.append(&side_btn);
        root.append(&center);
        root.append(&inspector);
        overlay.set_child(Some(&root));
        let panel = Panel::new(&overlay);
        let _win = crate::test_window(600, 300, &overlay);

        assert!(is_click_inside_side(
            Some(side_btn.upcast_ref()),
            &inspector,
            &panel
        ));
        assert!(is_click_inside_side(
            Some(inspector.upcast_ref()),
            &inspector,
            &panel
        ));
        assert!(!is_click_inside_side(
            Some(center.upcast_ref()),
            &inspector,
            &panel
        ));
        assert!(!is_click_inside_side(None, &inspector, &panel));

        let menu_btn = gtk::Button::with_label("Copy");
        panel.open(&side_btn, 0.0, 0.0, &menu_btn);
        assert!(is_click_inside_side(
            Some(menu_btn.upcast_ref()),
            &inspector,
            &panel
        ));

        let other_menu_btn = gtk::Button::with_label("Other");
        panel.open(&center, 0.0, 0.0, &other_menu_btn);
        assert!(!is_click_inside_side(
            Some(other_menu_btn.upcast_ref()),
            &inspector,
            &panel
        ));
    });
}

#[test]
fn inspector_targets_for_returns_focus_only_when_focused() {
    let a = ItemId::Stored(1);
    let b = ItemId::Stored(2);
    assert!(inspector_targets_for(false, &[a, b]).is_empty());
    assert!(inspector_targets_for(true, &[]).is_empty());
    assert_eq!(inspector_targets_for(true, &[a, b]), vec![a, b]);
}

#[test]
fn delete_preview_helpers_format_queries_banners_blocks_and_area() {
    assert_eq!(delete_preview_query(&DeleteTargetKind::Items), None);
    assert_eq!(
        delete_preview_banner_icon(&DeleteTargetKind::Items),
        DeleteBannerIcon::Items
    );
    let (item_zero_btn, item_zero_detail, item_zero_ok) =
        delete_preview_banner_texts(
            &DeleteTargetKind::Items,
            DeleteSummary::default(),
            0,
        );
    assert_eq!(item_zero_btn, "選択した 0 件のアイテムを削除する");
    assert_eq!(item_zero_detail, "削除対象: 0 件");
    assert!(!item_zero_ok);

    let (item_btn, item_detail, item_ok) = delete_preview_banner_texts(
        &DeleteTargetKind::Items,
        DeleteSummary::default(),
        2,
    );
    assert_eq!(item_btn, "選択した 2 件のアイテムを削除する");
    assert_eq!(item_detail, "削除対象: 2 件");
    assert!(item_ok);

    let tags = vec![
        parse_tag("project:alpha").unwrap(),
        parse_tag("status:todo").unwrap(),
    ];
    let tag_target = DeleteTargetKind::Tags(tags);
    assert_eq!(
        delete_preview_query(&tag_target).as_deref(),
        Some("project:alpha | status:todo")
    );
    assert_eq!(
        delete_preview_banner_icon(&tag_target),
        DeleteBannerIcon::Tags
    );
    let tag_sum = DeleteSummary {
        affected_items: 3,
        stored_tag_defs: 1,
        stored_type_defs: 0,
    };

    let (btn, detail, ok) =
        delete_preview_banner_texts(&tag_target, tag_sum, 3);
    assert_eq!(
        btn,
        "選択した 3 件のアイテムからタグ project:alpha, status:todo を除去"
    );
    assert!(ok);
    assert!(detail.contains("3 件"), "{detail}");
    assert!(detail.contains("1 件"), "{detail}");
    assert!(detail.contains("完全に消去されます"), "{detail}");

    let (part_btn, part_detail, part_ok) =
        delete_preview_banner_texts(&tag_target, tag_sum, 2);
    assert_eq!(
        part_btn,
        "選択した 2 件のアイテムからタグ project:alpha, status:todo を除去"
    );
    assert!(part_ok);
    assert!(part_detail.contains("2 / 3 件"), "{part_detail}");
    assert!(part_detail.contains("タグ定義は残ります"), "{part_detail}");
    assert!(!part_detail.contains("完全に消去されます"), "{part_detail}");

    let (_, none_detail, none_ok) =
        delete_preview_banner_texts(&tag_target, tag_sum, 0);
    assert!(!none_ok);
    assert!(none_detail.contains("0 / 3 件"), "{none_detail}");

    let (empty_tag_btn, _, empty_tag_ok) =
        delete_preview_banner_texts(&tag_target, DeleteSummary::default(), 0);
    assert_eq!(empty_tag_btn, "タグ project:alpha, status:todo を削除する");
    assert!(empty_tag_ok);

    let types = vec![TagType::from("project"), TagType::from("status")];
    let type_target = DeleteTargetKind::Types(types);
    assert_eq!(
        delete_preview_query(&type_target).as_deref(),
        Some("project:* | status:*")
    );
    assert_eq!(
        delete_preview_banner_icon(&type_target),
        DeleteBannerIcon::Types
    );
    let type_sum = DeleteSummary {
        affected_items: 5,
        stored_tag_defs: 2,
        stored_type_defs: 1,
    };
    let (type_btn, type_detail, type_ok) =
        delete_preview_banner_texts(&type_target, type_sum, 5);
    assert_eq!(
        type_btn,
        "選択した 5 件のアイテムからタイプ project:, status: を除去"
    );
    assert!(type_ok);
    assert!(type_detail.contains("5 件"), "{type_detail}");
    assert!(type_detail.contains("2 件"), "{type_detail}");
    assert!(type_detail.contains("1 件"), "{type_detail}");
    assert!(
        type_detail.contains("タイプは完全に消去されます"),
        "{type_detail}"
    );

    let (_, part_type_detail, part_type_ok) =
        delete_preview_banner_texts(&type_target, type_sum, 2);
    assert!(part_type_ok);
    assert!(part_type_detail.contains("2 / 5 件"), "{part_type_detail}");
    assert!(
        part_type_detail.contains("Type 定義は残ります"),
        "{part_type_detail}"
    );

    let (empty_type_btn, _, empty_type_ok) =
        delete_preview_banner_texts(&type_target, DeleteSummary::default(), 0);
    assert_eq!(empty_type_btn, "タイプ project:, status: を削除する");
    assert!(empty_type_ok);

    assert!(!blocked_by_delete_preview(&Msg::ConfirmDeletePreview, true));
    assert!(!blocked_by_delete_preview(&Msg::CancelDeletePreview, true));
    assert!(!blocked_by_delete_preview(&Msg::ToggleTrash, true));
    assert!(!blocked_by_delete_preview(&Msg::ToggleView, true));
    assert!(!blocked_by_delete_preview(
        &Msg::SetViewMenuCollapsed(true),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetGridCardSize(crate::model::view_prefs::CardSize::Thumb2),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetListCardSize(crate::model::view_prefs::CardSize::Thumb4),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetThumbTextFontSize(14),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetListColumns(vec!["name".into(), "status".into()]),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetListColumnWidth("parentdir".into(), Some(320)),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::ResetListColumnWidths,
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetItemIconMode(crate::model::view_prefs::ItemIconMode::Top),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetDefaultItemIcon(
            crate::model::view_prefs::DefaultItemKind::Folder,
            None,
        ),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetDefaultItemSymbol(
            crate::model::view_prefs::DefaultItemKind::File,
            "📄".into(),
        ),
        true
    ));
    assert!(!blocked_by_delete_preview(&Msg::SelectAll, true));
    assert!(blocked_by_delete_preview(
        &Msg::SetQuery("a:1".into()),
        true
    ));
    assert!(blocked_by_delete_preview(&Msg::DeleteFocused, true));
    assert!(!blocked_by_delete_preview(&Msg::DeleteFocused, false));

    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use crate::ui::overlay::Panel;

        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let inspector = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let left_btn = gtk::Button::with_label("left");
        let center_btn = gtk::Button::with_label("center");
        let side_btn = gtk::Button::with_label("side");
        left.append(&left_btn);
        center.append(&center_btn);
        inspector.append(&side_btn);
        root.append(&left);
        root.append(&center);
        root.append(&inspector);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&root));
        let panel = Panel::new(&overlay);
        let _win = crate::test_window(640, 320, &overlay);

        assert!(is_click_inside_preview_area(
            Some(center_btn.upcast_ref()),
            &center,
            &inspector,
            &panel,
        ));
        assert!(is_click_inside_preview_area(
            Some(side_btn.upcast_ref()),
            &center,
            &inspector,
            &panel,
        ));
        assert!(!is_click_inside_preview_area(
            Some(left_btn.upcast_ref()),
            &center,
            &inspector,
            &panel,
        ));
        assert!(!is_click_inside_preview_area(
            None, &center, &inspector, &panel,
        ));

        let panel_btn = gtk::Button::with_label("panel");
        panel.open(&center_btn, 0.0, 0.0, &panel_btn);
        assert!(is_click_inside_preview_area(
            Some(panel_btn.upcast_ref()),
            &center,
            &inspector,
            &panel,
        ));
        panel.close();
    });
}

#[test]
fn all_selection_tracks_total_and_excluded_across_partial_unloads() {
    use ttfm::{Item, ItemKind};

    let item = |id| Item::new_empty(ItemId::Stored(id), ItemKind::File);
    let loaded = [item(1), item(2)];
    let mut all = AllSelection::default();
    assert_eq!(all.effective_count(1), 1);

    all.activate(5);
    assert!(all.active);
    assert_eq!(all.effective_count(2), 5);
    assert!(all.is_unexcluded_all());

    all.sync_loaded(&loaded, &[ItemId::Stored(2)]);
    assert_eq!(all.effective_count(1), 4);
    assert!(!all.is_unexcluded_all());
    assert!(all.excluded.contains(&ItemId::Stored(1)));

    all.sync_loaded(&loaded, &[ItemId::Stored(1), ItemId::Stored(2)]);
    assert_eq!(all.effective_count(2), 5);
    assert!(all.is_unexcluded_all());

    all.clear();
    assert!(!all.active);
    assert_eq!(all.effective_count(0), 0);

    all.activate(2);
    all.sync_loaded(&loaded, &[]);
    assert!(!all.active);
    assert_eq!(all.effective_count(0), 0);
}

#[test]
fn refresh_focus_items_reloads_stored_definition_from_db() {
    use crate::model::tags::item_title;

    let db = Db::with_samples().unwrap();
    let tag = parse_tag("project:focus_tag").unwrap();
    db.create_tag(&tag).unwrap();
    let stale = db.find_tag_item(&tag).expect("created tag item must exist");

    db.edit_noconfirm(
        "tag:\"project:focus_tag\"",
        Some("name:FocusDisplay"),
        ttfm::edit::QueryType::Tag,
    )
    .unwrap();

    let (ids, refreshed) = refresh_focus_items_from(&db, &[stale.clone()]);
    assert_eq!(ids, vec![stale.id]);
    assert_eq!(refreshed.len(), 1);
    assert_eq!(item_title(&refreshed[0]), "FocusDisplay");
}

fn test_app(dir: &std::path::Path) -> super::App {
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::routing::layout;
    use super::AppMode;
    use crate::model::stage::StageShelf;
    use crate::ui::bar::Bar;
    use crate::ui::dialogs::Settings;
    use crate::ui::items::Items;
    use crate::ui::left_pane::LeftPane;
    use crate::ui::overlay::{Modal, Panel};
    use crate::ui::side::Side;
    use crate::ui::Ctx;

    let db = Rc::new(Db::with_samples().unwrap());
    let (tx, _rx) = relm4::channel::<Msg>();
    let window = gtk::ApplicationWindow::builder().build();
    let status = gtk::Label::new(Some("準備完了"));
    let overlay = gtk::Overlay::new();
    let panel = Panel::new(&overlay);
    let ctx = Ctx {
        tx: tx.clone(),
        db: db.clone(),
        panel: panel.clone(),
    };
    let list = Items::new(&ctx);
    let side = Side::new(&ctx);
    let bar = Bar::new(&ctx);
    let left_pane = LeftPane::new(&ctx);
    let content = layout(&list, &side, &left_pane, &status);
    overlay.set_child(Some(&content));
    window.set_child(Some(&overlay));
    let modal = Modal::new(&overlay, &bar.controls);
    let started = startup_in(Ok(dir.to_path_buf()));
    let list_view = started.ui_prefs.data.list_view;
    let mut app = super::App {
        db,
        window,
        bar,
        list,
        side,
        left_pane,
        modal,
        panel,
        tx,
        status,
        query: started.query,
        items: Vec::new(),
        has_more: false,
        loaded_query: None,
        focus: Vec::new(),
        focus_items: Vec::new(),
        selected_tags: Vec::new(),
        list_view,
        staged: StageShelf::default(),
        favorites: started.favorites,
        ui_prefs: started.ui_prefs,
        drafts: started.drafts,
        missing: None,
        tags_epoch: 0,
        settings: Settings::default(),
        delete_preview: None,
        all_selection: AllSelection::default(),
        mode: AppMode::default(),
        templates_dir_override: None,
    };
    app.reload().unwrap();
    app.refresh();
    app
}

fn focus_dimmer_visible(app: &super::App) -> bool {
    use relm4::gtk::prelude::*;

    crate::widget_descendants(app.list.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-dimmer"))
        .expect(".focus-dimmer must exist")
        .property::<bool>("visible")
}

#[test]
fn open_focused_with_external_app_keeps_focus_card_open() {
    use crate::model::open_apps::ResolvedOpenApp;

    crate::on_gtk_thread(|| {
        let dir = TempHome::new("open-focused-with-keeps-focus");
        let mut app = test_app(&dir);
        let readme = app.db.items("name:README.md").unwrap().remove(0);

        app.focus_on(vec![readme.id]);
        app.refresh();
        assert!(app.has_focus());
        assert!(focus_dimmer_visible(&app));

        app.handle(Msg::OpenFocusedWith(ResolvedOpenApp::Command(
            "gedit".into(),
        )))
        .unwrap();
        app.refresh();
        assert!(app.has_focus(), "gedit launch must keep focus open");
        assert!(focus_dimmer_visible(&app));
        let focused_ids: Vec<ItemId> =
            app.focused_items().iter().map(|i| i.id).collect();
        assert_eq!(focused_ids, vec![readme.id]);
        assert!(
            app.status.text().contains("gedit"),
            "status={}",
            app.status.text()
        );

        app.handle(Msg::OpenFocusedWith(ResolvedOpenApp::OsDefault))
            .unwrap();
        app.refresh();
        assert!(app.has_focus(), "OS default launch must keep focus open");
        assert!(focus_dimmer_visible(&app));
        let focused_ids: Vec<ItemId> =
            app.focused_items().iter().map(|i| i.id).collect();
        assert_eq!(focused_ids, vec![readme.id]);
    });
}

#[test]
fn open_focused_external_and_stack_keep_focus_while_tag_query_closes() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("open-focused-keeps-focus");
        let mut app = test_app(&dir);
        let cat = app.db.items("name:cat.png").unwrap().remove(0);
        let readme = app.db.items("name:README.md").unwrap().remove(0);

        // Single external-default file (cat.png) stays focused.
        app.focus_on(vec![cat.id]);
        app.refresh();
        assert!(app.has_focus());
        assert!(focus_dimmer_visible(&app));

        app.handle(Msg::OpenFocused).unwrap();
        app.refresh();
        assert!(app.has_focus(), "single external open must keep focus open");
        assert!(focus_dimmer_visible(&app));
        let focused_ids: Vec<ItemId> =
            app.focused_items().iter().map(|i| i.id).collect();
        assert_eq!(focused_ids, vec![cat.id]);
        assert!(
            app.status.text().contains("cat.png"),
            "status={}",
            app.status.text()
        );

        // Multi-item stack stays focused.
        app.focus_on(vec![readme.id, cat.id]);
        app.refresh();
        app.handle(Msg::OpenFocused).unwrap();
        app.refresh();
        assert!(app.has_focus(), "stack external open must keep focus open");
        assert!(focus_dimmer_visible(&app));
        let focused_ids: Vec<ItemId> =
            app.focused_items().iter().map(|i| i.id).collect();
        assert_eq!(focused_ids, vec![readme.id, cat.id]);
        assert!(
            app.status.text().contains("外部アプリで開く:"),
            "status={}",
            app.status.text()
        );

        // Tag definition query replacement still closes the focus card.
        let tag = parse_tag("project:selector").unwrap();
        app.focus_tag(&tag);
        app.refresh();
        assert!(app.has_focus());
        app.handle(Msg::OpenFocused).unwrap();
        app.refresh();
        assert!(!app.has_focus(), "tag query replace must close focus");
        assert!(!focus_dimmer_visible(&app));
    });
}

#[test]
fn loaded_query_matches_requires_same_query_order_and_epoch() {
    use ttfm::types::{Order, SType};

    let order = vec![Order::desc(SType::Rank)];
    let loaded = super::LoadedQuery {
        query: "*:*".into(),
        order: order.clone(),
        db_epoch: 3,
    };
    assert!(loaded.matches("*:*", &order, 3));
    assert!(!loaded.matches("status:todo", &order, 3));
    assert!(!loaded.matches("*:*", &[Order::asc(SType::Rank)], 3));
    assert!(!loaded.matches("*:*", &order, 4));
}

#[test]
fn same_query_keeps_loaded_items_while_tidying_ui_and_refreshes_on_db_edit() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("same-query-keep-items");
        let mut app = test_app(&dir);
        assert_eq!(app.items.len(), PAGE_SIZE);

        app.next_page().unwrap();
        assert_eq!(app.items.len(), PAGE_SIZE * 2);

        let first_id = app.items[0].id;
        app.focus_on(vec![first_id]);
        app.list.select_only(0);
        app.query.set_draft("  *:*  ");
        app.refresh();
        assert!(app.has_focus());
        assert!(!app.list.selected().is_empty());

        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        assert_eq!(app.items.len(), PAGE_SIZE * 2);
        assert!(!app.has_focus());
        assert!(app.list.selected().is_empty());
        assert_eq!(app.query.draft, "*:*");

        app.db
            .create_tag(&parse_tag("keepcheck:one").unwrap())
            .unwrap();
        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        assert_eq!(app.items.len(), PAGE_SIZE);

        app.handle(Msg::SetQuery("status:todo".into())).unwrap();
        assert!(app.items.len() < PAGE_SIZE);
    });
}
