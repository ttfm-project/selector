use std::fs;
use std::os::unix::fs::PermissionsExt;

use relm4::gtk::gdk;
use ttfm::types::ItemId;
use ttfm::TagType;

use super::msg::{
    blocked_by_delete_preview, blocked_by_focus, focus_key_action, key_action,
    should_auto_clear_finder, KeyAction,
};
use super::query::commit_draft_into;
use super::selection::{
    copy_image_to_clipboard, inspector_targets_for, resolve_focused_items,
};
use super::startup::startup_in;
use super::{
    delete_preview_banner_icon, delete_preview_banner_texts,
    delete_preview_query, AllSelection, ChipTarget, DeleteTargetKind,
    LeftPaneMsg, Msg, QueryApplyMode, SingleChip,
};
use crate::browser::DeleteBannerIcon;
use crate::domain::db::refresh_focus_items_from;
use crate::domain::db::{Db, DeleteSummary, PAGE_SIZE};
use crate::domain::prefs::{ClickMode, UiPrefsStore, UI_PREFS_FILE};
use crate::domain::tags::parse_tag;
use crate::focus::model::virtual_type_item;
use crate::kit::dnd::{Payload, Zone};
use crate::kit::window::{is_click_inside_preview_area, is_click_inside_side};
use crate::navigation::favorites::{FavoritesStore, FAVORITES_FILE};
use crate::navigation::history::HISTORY_FILE;
use crate::navigation::layout::{PaneArea, PaneSplit};
use crate::query_bar::{ChipQueryRole, QueryBar, QueryFunc, STAR_QUERY};
use crate::test_support::TempHome;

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
        Msg::SetGridCardSize(crate::browser::prefs::CardSize::Thumb4),
        Msg::SetListCardSize(crate::browser::prefs::CardSize::Thumb3),
        Msg::SetThumbTextFontSize(14),
        Msg::SetItemIconMode(crate::browser::prefs::ItemIconMode::Top),
        Msg::SetDefaultItemIcon(
            crate::browser::prefs::DefaultItemKind::Folder,
            Some("folder-open-symbolic".into()),
        ),
        Msg::SetDefaultItemSymbol(
            crate::browser::prefs::DefaultItemKind::File,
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
        Msg::SetItemIconMode(crate::browser::prefs::ItemIconMode::Top),
        Msg::SetDefaultItemIcon(
            crate::browser::prefs::DefaultItemKind::Folder,
            None,
        ),
        Msg::SetDefaultItemSymbol(
            crate::browser::prefs::DefaultItemKind::File,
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
        Msg::MoreTags(crate::inspector::TagList::User),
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

        use crate::kit::overlay::Panel;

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
        &Msg::SetGridCardSize(crate::browser::prefs::CardSize::Thumb2),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetListCardSize(crate::browser::prefs::CardSize::Thumb4),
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
        &Msg::SetItemIconMode(crate::browser::prefs::ItemIconMode::Top),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetDefaultItemIcon(
            crate::browser::prefs::DefaultItemKind::Folder,
            None,
        ),
        true
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetDefaultItemSymbol(
            crate::browser::prefs::DefaultItemKind::File,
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

        use crate::kit::overlay::Panel;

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
fn fetch_items_by_ids_skips_volatile_and_chunks_stored_ids() {
    let db = Db::shared_samples();

    // Volatile-only input returns empty without issuing an invalid TTQL query.
    let vol_only =
        crate::domain::db::fetch_items_by_ids(&db, &[ItemId::Volatile(734)])
            .expect("volatile-only fetch must not fail");
    assert!(vol_only.is_empty());

    // Mix > 50 stored file IDs with volatile IDs across chunks.
    let mut stored_ids: Vec<ItemId> = db
        .items("item_kind:file")
        .unwrap()
        .into_iter()
        .map(|i| i.id)
        .collect();
    assert!(stored_ids.len() > 50);
    stored_ids.sort_by_key(|id| id.as_i64());

    let mut mixed = stored_ids.clone();
    mixed.insert(0, ItemId::Volatile(734));
    mixed.push(ItemId::Volatile(735));
    let mut found_ids: Vec<ItemId> =
        crate::domain::db::fetch_items_by_ids(&db, &mixed)
            .expect("mixed stored+volatile fetch must succeed")
            .into_iter()
            .map(|i| i.id)
            .collect();
    found_ids.sort_by_key(|id| id.as_i64());
    assert_eq!(found_ids, stored_ids);
}

#[test]
fn refresh_focus_items_reloads_stored_definition_from_db() {
    use crate::domain::tags::item_title;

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

    let (ids, refreshed) = refresh_focus_items_from(&db, &[stale.clone()], &[]);
    assert_eq!(ids, vec![stale.id]);
    assert_eq!(refreshed.len(), 1);
    assert_eq!(item_title(&refreshed[0]), "FocusDisplay");
}

fn test_app_with_db(db: Db, dir: &std::path::Path) -> super::App {
    super::App::new_for_test(std::rc::Rc::new(db), dir)
}

fn test_app_shared(dir: &std::path::Path) -> super::App {
    super::App::new_for_test(Db::shared_samples(), dir)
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
fn app_focus_open_draft_and_delete_preview_state_transitions() {
    use crate::focus::drafts::content_hash;
    use crate::focus::open_apps::ResolvedOpenApp;

    crate::on_gtk_thread(|| {
        let dir = TempHome::new("app-shared-lifecycle");
        let mut app = test_app_shared(&dir);
        let readme = app.db.items("name:README.md").unwrap().remove(0);
        let cat = app.db.items("name:cat.png").unwrap().remove(0);
        let design = app.db.items("name:design.md").unwrap().remove(0);

        // Phase 1: open_focused_with_external_app_keeps_focus_card_open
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
        app.clear_focus();
        app.refresh();

        // Phase 2: open_focused_external_and_stack_keep_focus_while_tag_query_closes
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

        let tag = parse_tag("project:selector").unwrap();
        app.focus_tag(&tag);
        app.refresh();
        assert!(app.has_focus());
        app.handle(Msg::OpenFocused).unwrap();
        app.refresh();
        assert!(!app.has_focus(), "tag query replace must close focus");
        assert!(!focus_dimmer_visible(&app));
        app.clear_focus();
        app.clear_selection();

        // Phase 3: delete_preview_blocks_inline_edit_and_draft_restore_without_panic
        app.drafts
            .save(readme.id, content_hash("old"), "draft text", None)
            .unwrap();

        app.handle(Msg::ToggleTrash).unwrap();
        app.refresh();
        app.focus_on(vec![readme.id]);
        app.refresh();
        app.handle(Msg::OpenFocused).unwrap();
        app.handle(Msg::OpenFocusedWith(ResolvedOpenApp::BuiltinEditor))
            .unwrap();
        app.handle(Msg::StartInlineEdit).unwrap();
        app.refresh();
        assert!(app.list.active_editor_text().is_none());
        app.handle(Msg::CancelDeletePreview).unwrap();
        app.clear_focus();
        app.drafts.remove(readme.id).unwrap();
        app.refresh();

        // Phase 4: draft_restore_ignores_mismatched_fingerprint_and_rename_checks_id
        app.drafts
            .save(readme.id, 123, "foreign draft", Some("path:/other/file"))
            .unwrap();
        app.focus_on(vec![readme.id]);
        app.refresh();
        assert!(app.list.active_editor_text().is_none());

        let before = crate::domain::tags::item_title(&design);
        app.focus_on(vec![design.id]);
        app.refresh();
        app.handle(Msg::RenameFocusedItem(readme.id, "WrongName".into()))
            .unwrap();
        let after = app.db.items("name:design.md").unwrap();
        assert_eq!(crate::domain::tags::item_title(&after[0]), before);
        app.drafts.remove(readme.id).unwrap();
        app.clear_focus();
        app.refresh();

        // Phase 5: confirm_delete_preview_clears_mode_flag_synchronously
        app.handle(Msg::ToggleTrash).unwrap();
        app.refresh();
        assert!(app.mode.delete_preview.get());
        app.handle(Msg::CancelDeletePreview).unwrap();
        assert!(!app.mode.delete_preview.get());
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
fn app_selection_query_and_delete_preview_lifecycle() {
    use super::delete_preview::{DeletePreview, DeleteTargetKind};
    use crate::domain::db::DeleteSummary;
    use crate::kit::dnd::{Payload, Zone};

    let db = Db::with_samples().unwrap();
    crate::on_gtk_thread(move || {
        let dir = TempHome::new("app-selection-lifecycle");
        let mut app = test_app_with_db(db, &dir);

        // Phase 1: same_query_keeps_loaded_items_while_tidying_ui_and_refreshes_on_db_edit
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

        // Phase 2: all_selection_clears_on_history_stage_and_db_edit_and_covers_drops
        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        app.clear_focus();
        app.clear_selection();
        let total = app.db.items("*:*").unwrap().len();
        assert!(total > PAGE_SIZE);

        app.handle(Msg::SelectAll).unwrap();
        assert_eq!(app.effective_selected_count(), total);

        let loaded_sel = app.list.selected();
        assert!(loaded_sel.len() < total);
        app.handle(Msg::Dropped(Payload::Items(loaded_sel), Zone::Stage))
            .unwrap();
        assert!(!app.all_selection.active);
        assert_eq!(app.staged.staged_item_ids().len(), total);

        app.handle(Msg::SetQuery("status:todo".into())).unwrap();
        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        app.handle(Msg::SelectAll).unwrap();
        assert!(app.all_selection.active);
        app.focus_on(vec![app.items[0].id]);
        app.handle(Msg::UndoQuery).unwrap();
        assert!(!app.all_selection.active);

        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        app.handle(Msg::SelectAll).unwrap();
        app.db
            .create_tag(&parse_tag("selcheck:new").unwrap())
            .unwrap();
        app.reload().unwrap();
        assert!(!app.all_selection.active);

        app.handle(Msg::SelectAll).unwrap();
        assert!(app.all_selection.active);
        app.handle(Msg::ClearAllSelection).unwrap();
        assert!(!app.all_selection.active);
        app.staged = super::StageShelf::default();

        // Phase 3: bulk_focus_over_page_size + tag rename + unfocused definition query
        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        app.clear_focus();
        app.clear_selection();
        let all_ids: Vec<ItemId> = app
            .db
            .items("item_kind:file")
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect();
        assert!(all_ids.len() > PAGE_SIZE);

        app.focus_on(all_ids.clone());
        app.reload().unwrap();
        assert_eq!(app.focused_items().len(), all_ids.len());

        let tag = parse_tag("project:rename_me").unwrap();
        app.db.create_tag(&tag).unwrap();
        app.focus_tag(&tag);
        let tag_item = app.focused_items().remove(0);
        app.handle(Msg::RenameFocusedItem(tag_item.id, "Renamed Tag".into()))
            .unwrap();
        let refreshed = app.focused_items();
        assert_eq!(refreshed.len(), 1);
        assert_eq!(
            crate::domain::tags::item_title(&refreshed[0]),
            "Renamed Tag"
        );

        let def_tag = parse_tag("defcheck:item").unwrap();
        assert!(app.db.create_tag(&def_tag).unwrap());
        app.clear_focus();
        app.handle(Msg::SetQuery("item_kind:tag".into())).unwrap();
        assert!(app.focus_items.is_empty());
        let created_tag_item = app
            .items
            .iter()
            .find(|i| i.item_kind == ttfm::ItemKind::Tag)
            .expect("created Tag definition must appear in app.items");
        let query = app.search_query_for_targets(&[created_tag_item.id]);
        assert!(
            !query.contains("item_id:"),
            "expected definition query instead of item_id:, got: {query}"
        );

        // Phase 4: failed_confirm_delete_preview_clears_loaded_and_all_selection
        app.handle(Msg::SetQuery("*:*".into())).unwrap();
        app.clear_focus();
        app.clear_selection();
        app.handle(Msg::SelectAll).unwrap();
        assert!(app.all_selection.active);
        assert!(!app.list.selected().is_empty());

        app.delete_preview = Some(DeletePreview {
            target: DeleteTargetKind::Types(vec![TagType::Base(
                ttfm::types::SType::Name,
            )]),
            summary: DeleteSummary {
                affected_items: 1,
                stored_tag_defs: 0,
                stored_type_defs: 0,
            },
            preview_query: None,
        });
        assert!(app.handle(Msg::ConfirmDeletePreview).is_err());
        assert!(!app.all_selection.active);
        assert!(app.list.selected().is_empty());

        app.handle(Msg::SelectAll).unwrap();
        let before_tags_epoch = app.tags_epoch;
        app.delete_preview = Some(DeletePreview {
            target: DeleteTargetKind::Types(vec![TagType::Base(
                ttfm::types::SType::Name,
            )]),
            summary: DeleteSummary {
                affected_items: 1,
                stored_tag_defs: 0,
                stored_type_defs: 0,
            },
            preview_query: Some("name:*".into()),
        });
        assert!(app.handle(Msg::ConfirmDeletePreview).is_err());
        assert!(app.tags_epoch > before_tags_epoch);
        assert!(!app.has_focus());
        assert!(!app.side.has_tag_selection());
    });
}

#[test]
fn set_query_succeeds_even_when_history_file_is_unwritable() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("app-history-write-fail");
        std::fs::create_dir_all(
            dir.join(crate::navigation::history::HISTORY_FILE),
        )
        .unwrap();
        let mut app = test_app_shared(&dir);
        app.handle(Msg::SetQuery("status:todo".into())).unwrap();
        assert_eq!(app.query.committed, "status:todo");
        assert!(!app.items.is_empty());
        assert!(app.items.len() < PAGE_SIZE);
    });
}

#[test]
fn canceling_confirm_dialog_keeps_db_epoch_and_all_selection() {
    use std::path::{Path, PathBuf};

    use ttfm::edit::confirm::{
        ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
        IncludeDirChoice, NonEmptyDirChoice, ReplaceChoice, TargetConflict,
    };
    use ttfm::edit::{FsMove, QueryType, WriteOptions};
    use ttfm::itemfile::PlannedVilla;
    use ttfm::types::Label;

    struct CancelPrompt;
    impl ConfirmPrompt for CancelPrompt {
        fn ask_confirmation(
            &mut self,
            _: &ConfirmSummary,
        ) -> anyhow::Result<bool> {
            Ok(false)
        }
        fn ask_replace_resolution(
            &mut self,
            _: &ItemId,
            _: &TagType,
            c: &[Label],
        ) -> anyhow::Result<ReplaceChoice> {
            Ok(ReplaceChoice {
                label: c[0].clone(),
                for_all: true,
            })
        }
        fn ask_conflict_resolution(
            &mut self,
            _: &ItemId,
            _: &Path,
            _: TargetConflict,
        ) -> anyhow::Result<ConflictChoice> {
            Ok(ConflictChoice::Skip)
        }
        fn ask_hardlink_resolution(
            &mut self,
            _: &ItemId,
            _: &[FsMove],
        ) -> anyhow::Result<HardlinkChoice> {
            Ok(HardlinkChoice::All)
        }
        fn ask_mkdir_confirmation(&mut self, _: &Path) -> anyhow::Result<bool> {
            Ok(false)
        }
        fn ask_index_confirmation(&mut self, _: &Path) -> anyhow::Result<bool> {
            Ok(false)
        }
        fn ask_villa_confirmation(
            &mut self,
            _: &PlannedVilla,
        ) -> anyhow::Result<bool> {
            Ok(false)
        }
        fn ask_non_empty_dir_delete(
            &mut self,
            _: &ItemId,
            _: &Path,
            _: usize,
        ) -> anyhow::Result<NonEmptyDirChoice> {
            Ok(NonEmptyDirChoice::Cancel)
        }
        fn ask_include_dir(
            &mut self,
            _: &[PathBuf],
        ) -> anyhow::Result<IncludeDirChoice> {
            Ok(IncludeDirChoice::Cancel)
        }
    }

    let db = Db::with_samples().unwrap();
    let before = db.epoch();
    let mut cancel = CancelPrompt;
    let res = db
        .edit_with_options(
            "name:README.md",
            Some("epochcancel:nope"),
            QueryType::Tag,
            WriteOptions::interactive(),
            &mut cancel,
        )
        .unwrap();
    assert_eq!(res.updated, 0);
    assert_eq!(db.epoch(), before);
}

#[test]
fn app_inline_editor_drafts_and_regressions_lifecycle() {
    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    use ttfm::edit::QueryType;
    use ttfm::TypedTag;

    use super::delete_preview::{delete_preview_query, DeleteTargetKind};
    use crate::focus::drafts::content_hash;
    use crate::focus::preview::FocusPreviewMode;
    use crate::kit::dnd::{Payload, Zone};

    let db = Db::with_samples().unwrap();
    crate::on_gtk_thread(move || {
        let dir = TempHome::new("app-editor-lifecycle");
        let mut app = test_app_with_db(db, &dir);
        let flush = app.list.draft_flusher();

        // Phase 1: post_fix_review_regressions_hold_end_to_end
        let bracket = TypedTag::new("project", "a[1]");
        assert_eq!(
            delete_preview_query(&DeleteTargetKind::Tags(vec![bracket])),
            Some("project:\"a\\[1\\]\"".into())
        );

        app.handle(Msg::SelectAll).unwrap();
        assert!(app.all_selection.active);
        assert!(app.all_selection.resolved_items().is_some());
        let first_id = app.items[0].id;
        app.focus_on(vec![first_id]);
        app.handle(Msg::Dropped(Payload::Items(vec![first_id]), Zone::Stage))
            .unwrap();
        let explicit = app.staged.explicit();
        assert_eq!(explicit.len(), 1);
        match &explicit[0].staged {
            super::Staged::Items(items) => {
                let ids: Vec<ItemId> =
                    items.iter().map(|item| item.id).collect();
                assert_eq!(ids, vec![first_id]);
            }
            other => panic!("expected staged items, got {other:?}"),
        }
        app.clear_focus();
        app.clear_selection();

        let resp = app
            .db
            .edit_noconfirm("new::", Some("name:InitialNote"), QueryType::Tag)
            .unwrap();
        let note_id = resp.edited_items[0];
        app.focus_on(vec![note_id]);
        app.refresh();
        app.handle(Msg::StartInlineEdit).unwrap();
        app.refresh();
        let tv = crate::widget_descendants(app.list.root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-preview-text")
            .and_then(|w| w.downcast::<gtk::TextView>().ok())
            .expect("editor text view must exist");
        tv.buffer().set_text("unsaved note body");
        app.handle(Msg::RenameFocusedItem(note_id, "RenamedNote".into()))
            .unwrap();
        app.refresh();
        let (_, _, restored) = app
            .list
            .active_editor_text()
            .expect("draft must restore after renaming Item");
        assert_eq!(restored, "unsaved note body");

        let moved_path = dir.join("moved_doc.txt");
        let body = "stable body content\n";
        std::fs::write(&moved_path, body).unwrap();
        let moved_id =
            app.db.register(std::slice::from_ref(&moved_path)).unwrap()[0];
        app.drafts
            .save(
                moved_id,
                content_hash(body),
                "edited after move",
                Some("path:/old/location/moved_doc.txt"),
            )
            .unwrap();
        app.focus_on(vec![moved_id]);
        app.refresh();
        let (_, _, rescued) = app
            .list
            .active_editor_text()
            .expect("moved file draft with matching base_hash must restore");
        assert_eq!(rescued, "edited after move");

        let tag = parse_tag("project:selector").unwrap();
        app.clear_focus();
        app.start_delete_library_tags(&[tag]).unwrap();
        assert!(app.all_selection.active);
        assert!(app.all_selection.resolved_items().is_some());
        app.handle(Msg::CancelDeletePreview).unwrap();
        app.list.end_inline_edit();
        app.clear_focus();
        app.clear_selection();
        app.staged = super::StageShelf::default();
        app.refresh();

        // Phase 2: inline_editor_preserves_text_and_base_hash_across_card_rebuilds
        let doc_path = dir.join("isolated_edit.txt");
        let orig = "initial isolated text\n";
        std::fs::write(&doc_path, orig).unwrap();
        let orig_hash = content_hash(orig);
        let doc_id =
            app.db.register(std::slice::from_ref(&doc_path)).unwrap()[0];

        app.focus_on(vec![doc_id]);
        app.refresh();
        app.handle(Msg::StartInlineEdit).unwrap();
        app.refresh();

        let tv = crate::widget_descendants(app.list.root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-preview-text")
            .and_then(|w| w.downcast::<gtk::TextView>().ok())
            .expect("editor text view must exist");
        tv.buffer().set_text("unsaved live edit");

        app.handle(Msg::ToggleFocusedStagePin).unwrap();
        app.refresh();
        app.handle(Msg::SetFocusPreviewMode(FocusPreviewMode::Large))
            .unwrap();
        app.refresh();
        let (_, hash_after, text_after) = app
            .list
            .active_editor_text()
            .expect("editor must stay active");
        assert_eq!(text_after, "unsaved live edit");
        assert_eq!(hash_after, orig_hash);

        std::fs::write(&doc_path, "external modification").unwrap();
        let (_, hash_before_save, _) = app
            .list
            .active_editor_text()
            .expect("editor must stay active");
        assert_eq!(hash_before_save, orig_hash);
        assert_ne!(content_hash("external modification"), hash_before_save);
        app.list.end_inline_edit();
        app.clear_focus();
        app.refresh();

        // Phase 3: draft_flusher_saves_editor_started_after_flusher_creation
        let flush_path = dir.join("flush_me.txt");
        std::fs::write(&flush_path, "original\n").unwrap();
        let flush_id =
            app.db.register(std::slice::from_ref(&flush_path)).unwrap()[0];
        app.focus_on(vec![flush_id]);
        app.refresh();
        app.handle(Msg::StartInlineEdit).unwrap();
        app.refresh();

        let tv = crate::widget_descendants(app.list.root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-preview-text")
            .and_then(|w| w.downcast::<gtk::TextView>().ok())
            .expect("editor text view must exist");
        tv.buffer().set_text("flushed on close");
        flush();

        let draft = app
            .drafts
            .load(flush_id)
            .expect("draft load must succeed")
            .expect("draft flusher must persist edits started after creation");
        assert_eq!(draft.text, "flushed on close");
        app.list.end_inline_edit();
        app.clear_focus();
        app.staged = super::StageShelf::default();
        app.refresh();

        // Phase 4: deleting_item_removes_its_saved_draft
        app.window.set_default_size(600, 400);
        app.window.present();
        crate::pump_until(std::time::Duration::from_millis(500), || {
            app.window.is_mapped()
        });

        let del_path = dir.join("delete_me.txt");
        std::fs::write(&del_path, "bye\n").unwrap();
        let del_id =
            app.db.register(std::slice::from_ref(&del_path)).unwrap()[0];
        let survivor_id = app
            .items
            .iter()
            .find(|i| i.id.is_stored() && i.id != del_id)
            .expect("stored survivor item must exist")
            .id;
        app.staged.push_explicit(super::Staged::Items(vec![
            crate::stage::StagedItem::new(survivor_id, "keep".into(), false),
            crate::stage::StagedItem::new(del_id, "del".into(), false),
            crate::stage::StagedItem::new(
                ItemId::Volatile(734),
                "vol".into(),
                false,
            ),
        ]));
        app.staged.push_explicit(super::Staged::Items(vec![
            crate::stage::StagedItem::new(
                ItemId::Volatile(735),
                "vol_only".into(),
                false,
            ),
        ]));
        app.drafts
            .save(del_id, content_hash("bye\n"), "stale draft", None)
            .unwrap();
        assert!(app.drafts.load(del_id).unwrap().is_some());

        let modal_cb = app.modal.downgrade();
        glib::timeout_add_local(
            std::time::Duration::from_millis(20),
            move || {
                let Some(modal) = modal_cb.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                if modal.is_open() {
                    modal.submit(0);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            },
        );
        app.delete(&[del_id]).unwrap();
        assert!(
            app.db
                .items(&crate::domain::tags::id_query(&[del_id]))
                .unwrap()
                .is_empty(),
            "test setup must actually delete the item"
        );
        assert!(
            app.drafts.load(del_id).unwrap().is_none(),
            "deleting an item must remove its saved draft"
        );
        assert_eq!(app.staged.staged_item_ids(), vec![survivor_id]);
        app.window.close();
    });
}

#[test]
fn update_refresh_strategy_skips_redundant_full_refresh() {
    use super::{classify_refresh, RefreshPlan};

    assert_eq!(
        classify_refresh(&Msg::StageTempItems(vec![ItemId::Stored(1)])),
        RefreshPlan::StageOnly
    );
    assert_eq!(
        classify_refresh(&Msg::StageTempTags(vec![])),
        RefreshPlan::StageOnly
    );
    assert_eq!(
        classify_refresh(&Msg::StageTempTypes(vec![])),
        RefreshPlan::StageOnly
    );
    assert_eq!(
        classify_refresh(&Msg::ClickItem {
            id: ItemId::Stored(1),
            ctrl: false,
            shift: false,
        }),
        RefreshPlan::Full
    );
    assert_eq!(
        classify_refresh(&Msg::ClearUnpinnedFinder),
        RefreshPlan::None
    );

    crate::on_gtk_thread(|| {
        let dir = TempHome::new("app-refresh-plan");
        let db = Db::shared_samples();
        let mut app = super::App::new_for_test(db.clone(), &dir);
        let main_rs = db.items("name:main.rs").unwrap()[0].clone();

        // No active finder filter -> no refresh.
        assert_eq!(
            app.apply_update(Msg::ClearUnpinnedFinder),
            RefreshPlan::None
        );

        // Active unpinned finder filter -> clears and refreshes.
        app.side.apply_finder_filter("status");
        assert!(app.side.has_finder_filter());
        assert_eq!(
            app.apply_update(Msg::ClearUnpinnedFinder),
            RefreshPlan::Full
        );
        assert!(!app.side.has_finder_filter());

        // StageTempItems updates only the stage shelf without altering focus.
        let before_items = app.items.clone();
        assert!(!app.has_focus());
        assert_eq!(
            app.apply_update(Msg::StageTempItems(vec![main_rs.id])),
            RefreshPlan::StageOnly
        );
        assert!(!app.has_focus());
        assert_eq!(app.items, before_items);
        assert!(app
            .staged
            .temp()
            .iter()
            .any(|e| matches!(&e.staged, super::Staged::Items(pairs)
                if pairs.iter().any(|item| item.id == main_rs.id))));
    });
}

#[test]
fn should_clear_after_edit_keeps_focus_on_tag_untag() {
    use super::edit::should_clear_after_edit;
    assert!(!should_clear_after_edit(false, false, true));
    assert!(should_clear_after_edit(true, false, true));
    assert!(should_clear_after_edit(false, true, true));
    assert!(should_clear_after_edit(false, false, false));
}

#[test]
fn confirm_mode_for_tag_edit_skips_confirm_only_for_custom_tags() {
    use ttfm::config::ConfirmMode;

    use super::edit::confirm_mode_for_tag_edit;

    let custom_a = parse_tag("status:todo").unwrap();
    let custom_b = parse_tag("project:a").unwrap();
    let builtin_name = parse_tag("name:foo.txt").unwrap();
    let builtin_path = parse_tag("path:/tmp/foo.txt").unwrap();

    assert_eq!(
        confirm_mode_for_tag_edit(std::slice::from_ref(&custom_a), &[]),
        ConfirmMode::Never
    );
    assert_eq!(
        confirm_mode_for_tag_edit(&[], std::slice::from_ref(&custom_a)),
        ConfirmMode::Never
    );
    assert_eq!(
        confirm_mode_for_tag_edit(
            std::slice::from_ref(&custom_b),
            std::slice::from_ref(&custom_a),
        ),
        ConfirmMode::Never
    );
    assert_eq!(
        confirm_mode_for_tag_edit(std::slice::from_ref(&builtin_name), &[]),
        ConfirmMode::Always
    );
    assert_eq!(
        confirm_mode_for_tag_edit(&[], std::slice::from_ref(&builtin_path)),
        ConfirmMode::Always
    );
    assert_eq!(
        confirm_mode_for_tag_edit(&[], std::slice::from_ref(&builtin_name)),
        ConfirmMode::Always
    );
    assert_eq!(
        confirm_mode_for_tag_edit(
            std::slice::from_ref(&custom_a),
            std::slice::from_ref(&builtin_name),
        ),
        ConfirmMode::Always
    );
    assert_eq!(
        confirm_mode_for_tag_edit(
            std::slice::from_ref(&builtin_name),
            std::slice::from_ref(&custom_a),
        ),
        ConfirmMode::Always
    );
    assert_eq!(confirm_mode_for_tag_edit(&[], &[]), ConfirmMode::Always);
}
