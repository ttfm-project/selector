use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};
use ttfm::types::SType;
use ttfm::{ItemKind, TypedTag};

use super::helpers::{descendants, drain, listen, pump_once, AlwaysConfirm};
use crate::app::{blocked_by_delete_preview, blocked_by_focus, Msg};
use crate::browser::Items;
use crate::domain::db::Db;
use crate::domain::tags::{
    id_query, item_path, tag_definition_query, tag_value, type_definition_query,
};
use crate::focus::preview::load_full_editable_text;
use crate::kit::overlay::Panel;
use crate::kit::UiShell;
use crate::operations::new_item::{
    build_create_spec, creation_menu_header, creation_menu_items,
    parse_tag_or_type_input, plan_creation_branches, tag_or_type_mode_for,
    unwritable_file_notice, validate_branch_dirs, CreateChoice, CreateExecPlan,
    ParsedTagOrType, TagOrTypeMode, PROVISIONAL_ITEM_NAME,
};
use crate::operations::templates::discover_templates_in;
use crate::test_support::TempHome;

fn setup_items(db: Rc<Db>) -> (Items, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let shell = UiShell {
        tx,
        panel: Panel::new(&overlay),
    };
    let items = Items::new(&shell, db.clone());
    overlay.set_child(Some(&items.root));
    (items, overlay, listen(rx))
}

fn find_secondary_gesture(stack: &gtk::Widget) -> gtk::GestureClick {
    let ctrls = stack.observe_controllers();
    (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .find_map(|obj| {
            let g = obj.downcast::<gtk::GestureClick>().ok()?;
            (g.button() == gdk::BUTTON_SECONDARY).then_some(g)
        })
        .expect("center stack must have secondary GestureClick")
}

fn execute_plan(db: &Db, plan: &CreateExecPlan) -> Vec<ttfm::types::ItemId> {
    let mut prompt = AlwaysConfirm;
    let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
    match plan {
        CreateExecPlan::Single { search, edit } => {
            let resp = db
                .edit_with_options(
                    search,
                    edit.as_deref(),
                    QueryType::Tag,
                    opts,
                    &mut prompt,
                )
                .unwrap();
            resp.edited_items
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
            let moved = db
                .edit_with_options(
                    &id_query(&[id]),
                    Some(&format!("path:\"{escaped}\"")),
                    QueryType::Tag,
                    opts,
                    &mut prompt,
                )
                .unwrap();
            assert!(moved.fs_ops > 0 || moved.updated > 0);
            vec![id]
        }
    }
}

#[test]
fn star_query_and_parentdir_build_expected_menus_with_templates() {
    let tpl_dir = TempHome::new("tpl-menu");
    fs::write(tpl_dir.join("Memo.md"), "# Memo\n").unwrap();
    fs::write(tpl_dir.join("Sheet.csv"), "a,b\n").unwrap();
    fs::write(tpl_dir.join(".hidden"), "skip").unwrap();
    fs::create_dir(tpl_dir.join("subdir")).unwrap();

    let templates = discover_templates_in(&tpl_dir);
    let tpl_names: Vec<&str> =
        templates.iter().map(|t| t.filename.as_str()).collect();
    assert_eq!(tpl_names, vec!["Memo.md", "Sheet.csv"]);

    let star_branches = plan_creation_branches("*:*").unwrap();
    let star_menu = creation_menu_items(&star_branches, &templates);
    let star_labels: Vec<&str> =
        star_menu.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(
        star_labels,
        vec![
            "アイテム",
            "テキストファイル",
            "タグ / タイプ",
            "Memo.md",
            "Sheet.csv",
        ]
    );
    assert_eq!(star_menu[0].choice, CreateChoice::Item);
    assert_eq!(star_menu[1].choice, CreateChoice::TextFile);
    assert_eq!(star_menu[2].choice, CreateChoice::TagOrType);
    assert!(!star_menu[0].is_template);
    assert!(!star_menu[1].is_template);
    assert!(!star_menu[2].is_template);
    assert!(star_menu[3].is_template);
    assert!(star_menu[4].is_template);
    assert_eq!(creation_menu_header(&star_branches), "+新規作成");

    let target_dir = TempHome::new("parent-menu");
    let query =
        format!("parentdir:\"{}\" & project:demo", target_dir.display());
    let dir_branches = plan_creation_branches(&query).unwrap();
    let dir_menu = creation_menu_items(&dir_branches, &templates);
    let dir_labels: Vec<&str> =
        dir_menu.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(dir_labels, vec!["テキストファイル", "Memo.md", "Sheet.csv"]);
    assert_eq!(
        creation_menu_header(&dir_branches),
        format!("+新規作成 ({})", target_dir.display())
    );
}

#[test]
fn creation_executes_item_itemfile_template_and_parentdir_flows() {
    let db = Db::with_samples().unwrap();
    let tpl_dir = TempHome::new("create-tpls");
    let tpl_path = tpl_dir.join("note.md");
    fs::write(&tpl_path, "# Template\nhello").unwrap();
    let templates = discover_templates_in(&tpl_dir);
    let tpl = templates[0].clone();

    let out_dir = TempHome::new("create-out");
    let _ = db.register(&[out_dir.to_path_buf()]).unwrap();

    // 1. new:: (ItemKind::Item) with blank name -> _new_ttfm_item
    let star = plan_creation_branches("*:* & project:created").unwrap();
    let item_plan = build_create_spec(&star[0], &CreateChoice::Item, "");
    let item_ids = execute_plan(&db, &item_plan);
    let created_item = db.items(&id_query(&item_ids)).unwrap().pop().unwrap();
    assert_eq!(created_item.item_kind, ItemKind::Item);
    assert_eq!(
        tag_value(&created_item, SType::Name).as_deref(),
        Some(PROVISIONAL_ITEM_NAME)
    );
    assert!(created_item
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("project", "created")));

    // 2. new::: (Itemfile)
    let if_plan =
        build_create_spec(&star[0], &CreateChoice::TextFile, "memo.txt");
    let if_ids = execute_plan(&db, &if_plan);
    let created_if = db.items(&id_query(&if_ids)).unwrap().pop().unwrap();
    assert_eq!(created_if.item_kind, ItemKind::File);
    assert!(tag_value(&created_if, SType::Itemfile).is_some());

    // 3. new::: itemdata:::"<tpl>" (Itemfile from template)
    let tpl_plan = build_create_spec(
        &star[0],
        &CreateChoice::Template(tpl.clone()),
        "copied.md",
    );
    let tpl_ids = execute_plan(&db, &tpl_plan);
    let created_tpl = db.items(&id_query(&tpl_ids)).unwrap().pop().unwrap();
    assert_eq!(created_tpl.item_kind, ItemKind::File);
    assert!(tag_value(&created_tpl, SType::Itemfile).is_some());
    assert_eq!(
        load_full_editable_text(&created_tpl).unwrap(),
        "# Template\nhello"
    );

    // 4. parentdir: + text file
    let dir_q =
        format!("parentdir:\"{}\" & project:diritem", out_dir.display());
    let dir_b = plan_creation_branches(&dir_q).unwrap();
    let file_plan =
        build_create_spec(&dir_b[0], &CreateChoice::TextFile, "hello.txt");
    let file_ids = execute_plan(&db, &file_plan);
    let file_path = out_dir.join("hello.txt");
    assert!(file_path.is_file());
    let created_file = db.items(&id_query(&file_ids)).unwrap().pop().unwrap();
    assert!(created_file
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("project", "diritem")));

    // 5. parentdir: + template (2-step create + move)
    let dir_tpl_plan = build_create_spec(
        &dir_b[0],
        &CreateChoice::Template(tpl),
        "from_tpl.md",
    );
    let dir_tpl_ids = execute_plan(&db, &dir_tpl_plan);
    let moved_path = out_dir.join("from_tpl.md");
    assert_eq!(
        fs::read_to_string(&moved_path).unwrap(),
        "# Template\nhello"
    );
    let moved_item = db.items(&id_query(&dir_tpl_ids)).unwrap().pop().unwrap();
    assert_eq!(item_path(&moved_item), Some(moved_path));
    assert!(moved_item
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("project", "diritem")));
}

#[test]
fn uncreatable_queries_reject_definitions_wildcards_and_syntax_errors() {
    let tag_branches = plan_creation_branches("tag:*").unwrap();
    let tag_menu = creation_menu_items(&tag_branches, &[]);
    assert_eq!(
        tag_menu
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["タグ / タイプ"]
    );
    assert_eq!(tag_or_type_mode_for(&tag_branches), TagOrTypeMode::TagOnly);

    let type_branches = plan_creation_branches("type:*").unwrap();
    let type_menu = creation_menu_items(&type_branches, &[]);
    assert_eq!(
        type_menu
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["タグ / タイプ"]
    );
    assert_eq!(
        tag_or_type_mode_for(&type_branches),
        TagOrTypeMode::TypeOnly
    );

    for q in [
        "type:tag",
        "type:type",
        "parentdir:\"/tmp/*\"",
        "path:\"/tmp/*\"",
        "tag:* & path:\"/tmp/a.txt\"",
        "type:* & parentdir:\"/tmp\"",
        "item_kind:tag & item_kind:file",
        "is_dir:true",
        "item_id:5",
    ] {
        let branches = plan_creation_branches(q).unwrap();
        assert!(
            creation_menu_items(&branches, &[]).is_empty(),
            "query {q} must not allow creation"
        );
    }
    assert!(plan_creation_branches("a:1 &").is_err());
}

#[test]
fn query_filters_creation_kinds_and_templates_end_to_end() {
    let tpl_dir = TempHome::new("tpl-filter-ext");
    fs::write(tpl_dir.join("Note.md"), "# Note\n").unwrap();
    fs::write(tpl_dir.join("Blank.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    let templates = discover_templates_in(&tpl_dir);

    let path_branches =
        plan_creation_branches("path:\"/tmp/dir/a.txt\"").unwrap();
    assert_eq!(
        creation_menu_items(&path_branches, &templates)
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["テキストファイル", "Blank.png", "Note.md"]
    );

    let ext_branches = plan_creation_branches("extension:md").unwrap();
    assert_eq!(
        creation_menu_items(&ext_branches, &templates)
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["テキストファイル", "Note.md"]
    );

    let item_branches = plan_creation_branches("item_kind:item").unwrap();
    assert_eq!(
        creation_menu_items(&item_branches, &templates)
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["アイテム"]
    );

    let tag_branches = plan_creation_branches("item_kind:tag").unwrap();
    assert_eq!(
        creation_menu_items(&tag_branches, &templates)
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["タグ / タイプ"]
    );
    assert_eq!(tag_or_type_mode_for(&tag_branches), TagOrTypeMode::TagOnly);

    let type_branches = plan_creation_branches("item_kind:type").unwrap();
    assert_eq!(
        creation_menu_items(&type_branches, &templates)
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["タグ / タイプ"]
    );
    assert_eq!(
        tag_or_type_mode_for(&type_branches),
        TagOrTypeMode::TypeOnly
    );

    let or_branches =
        plan_creation_branches("parentdir:\"/tmp/dir\" | type:*").unwrap();
    assert_eq!(
        creation_menu_items(&or_branches, &[])
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["テキストファイル", "タグ / タイプ"]
    );
}

#[test]
fn unwritable_parentdir_reports_notice_and_keeps_other_or_branch() {
    let mut ro = plan_creation_branches("parentdir:\"/ro/dir\"").unwrap();
    validate_branch_dirs(&mut ro, |_| Err("書き込み権限がありません"));
    assert!(creation_menu_items(&ro, &[]).is_empty());
    assert_eq!(
        unwritable_file_notice(&ro).as_deref(),
        Some("書き込み権限がありません")
    );

    let mut mixed =
        plan_creation_branches("parentdir:\"/ro/dir\" | parentdir:\"/rw/dir\"")
            .unwrap();
    validate_branch_dirs(&mut mixed, |dir| {
        if dir == std::path::Path::new("/ro/dir") {
            Err("書き込み権限がありません")
        } else {
            Ok(())
        }
    });
    assert_eq!(
        creation_menu_items(&mixed, &[])
            .iter()
            .map(|m| m.label.as_str())
            .collect::<Vec<_>>(),
        vec!["テキストファイル"]
    );
    assert_eq!(unwritable_file_notice(&mixed), None);
}

#[test]
fn tag_and_type_definitions_can_be_created_with_inherited_tags() {
    let db = Db::with_samples().unwrap();
    let branches = plan_creation_branches("tag:* & group:ui").unwrap();
    let mode = tag_or_type_mode_for(&branches);
    let parsed_tag = parse_tag_or_type_input("project:newtag", mode).unwrap();
    let ParsedTagOrType::Tag(tag) = parsed_tag else {
        panic!("expected tag definition");
    };
    assert!(db.create_tag(&tag).unwrap());
    let mut prompt = AlwaysConfirm;
    let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
    db.edit_with_options(
        &tag_definition_query(&tag),
        Some("group:ui"),
        QueryType::Tag,
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    let found_tag = db.find_tag_item(&tag).expect("created tag item");
    assert!(found_tag
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("group", "ui")));

    let type_branches = plan_creation_branches("type:* & group:ui").unwrap();
    let type_mode = tag_or_type_mode_for(&type_branches);
    let ParsedTagOrType::Type(new_type) =
        parse_tag_or_type_input("newtype", type_mode).unwrap()
    else {
        panic!("expected type definition");
    };
    assert!(db.create_type(&new_type).unwrap());
    db.edit_with_options(
        &type_definition_query(&new_type),
        Some("group:ui"),
        QueryType::Tag,
        opts,
        &mut prompt,
    )
    .unwrap();
    let found_type = db.find_type_item(&new_type).expect("created type item");
    assert!(found_type
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("group", "ui")));
}

#[test]
fn blank_area_right_click_respects_cards_trash_and_focus_modes() {
    assert!(blocked_by_delete_preview(
        &Msg::OpenCreateMenu { x: 10.0, y: 10.0 },
        true
    ));
    assert!(blocked_by_delete_preview(
        &Msg::CreateNewItem(CreateChoice::Item),
        true
    ));
    assert!(blocked_by_focus(
        &Msg::OpenCreateMenu { x: 10.0, y: 10.0 },
        true
    ));
    assert!(blocked_by_focus(
        &Msg::CreateNewItem(CreateChoice::Item),
        true
    ));

    let db = Db::with_samples().unwrap();
    crate::on_gtk_thread(move || {
        let db = Rc::new(db);
        let (items, overlay, seen) = setup_items(db.clone());
        let _win = crate::test_window(900, 600, &overlay);
        let one = db.items("name:cat.png").unwrap();
        items.set_items(&one, false);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let stack = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.is::<gtk::Stack>())
            .expect("center stack must exist");
        let secondary = find_secondary_gesture(&stack);

        // Blank area at bottom-right emits OpenCreateMenu.
        drain(&seen);
        let bx = (stack.width() - 20).max(20) as f64;
        let by = (stack.height() - 20).max(20) as f64;
        secondary.emit_by_name::<()>("pressed", &[&1i32, &bx, &by]);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::OpenCreateMenu { .. })),
            "expected OpenCreateMenu on blank area, got {msgs:?}"
        );

        // Clicking on a card does NOT emit OpenCreateMenu.
        let card = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("item-card"))
            .expect("item card must exist");
        let pt = card
            .compute_point(&stack, &gtk::graphene::Point::new(20.0, 20.0))
            .unwrap();
        drain(&seen);
        secondary.emit_by_name::<()>(
            "pressed",
            &[&1i32, &(pt.x() as f64), &(pt.y() as f64)],
        );
        let msgs = drain(&seen);
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::OpenCreateMenu { .. })),
            "card right-click must not open create menu: {msgs:?}"
        );

        // Trash / delete preview mode does NOT emit OpenCreateMenu.
        items.show(false, true, &[], None, &[], None);
        pump_once();
        drain(&seen);
        secondary.emit_by_name::<()>("pressed", &[&1i32, &bx, &by]);
        let msgs = drain(&seen);
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::OpenCreateMenu { .. })),
            "trash mode must not open create menu: {msgs:?}"
        );
    });
}

#[test]
fn empty_create_card_and_uncreatable_right_click_menu() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("empty-create-card");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        let empty_card = descendants(app.list.root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "empty-create-card")
            .and_downcast::<gtk::Button>()
            .expect("empty-create-card button must exist");

        // Non-empty query hides empty-create-card.
        app.handle(Msg::SetQuery("name:cat.png".into())).unwrap();
        app.refresh();
        pump_once();
        assert!(!app.items.is_empty());
        assert!(!empty_card.get_visible());

        // Uncreatable 0-hit query hides card and still opens menu with reason.
        app.handle(Msg::SetQuery("size:999999999".into())).unwrap();
        app.refresh();
        pump_once();
        assert!(app.items.is_empty());
        assert!(!empty_card.get_visible());
        app.handle(Msg::OpenCreateMenu { x: 10.0, y: 10.0 })
            .unwrap();
        pump_once();
        let notice = descendants(app.window.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "create-menu-disabled")
            .and_downcast::<gtk::Label>()
            .expect("uncreatable query must open menu with reason label");
        assert!(!notice.text().is_empty());
        app.panel.close();

        // Creatable 0-hit query with 1 choice shows empty-create-card.
        app.handle(Msg::SetQuery(
            "item_kind:item & project:no_such_item_99".into(),
        ))
        .unwrap();
        app.refresh();
        pump_once();
        assert!(app.items.is_empty());
        assert!(empty_card.get_visible());

        // Creatable 0-hit query with multiple choices opens menu on click.
        app.handle(Msg::SetQuery("project:no_such_tag_xyz_99".into()))
            .unwrap();
        app.refresh();
        pump_once();
        assert!(app.items.is_empty());
        assert!(empty_card.get_visible());
        app.handle(Msg::ClickEmptyCreateCard { x: 20.0, y: 20.0 })
            .unwrap();
        pump_once();
        let header = descendants(app.window.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "create-menu-header");
        assert!(header.is_some(), "multi-choice click must open menu");
        app.panel.close();
    });
}

#[test]
fn volatile_tag_def_stages_as_tag_and_registers_in_db() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("volatile-tag-def");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        let tag =
            crate::domain::tags::parse_tag("project:vol_demo_99").unwrap();
        let mut vol = ttfm::Item::new_empty(
            ttfm::types::ItemId::Volatile(7),
            ItemKind::Volatile,
        );
        vol.tags
            .push(TypedTag::new("type", "tag"), ttfm::Origin::Builtin);
        vol.tags.push(
            TypedTag::new(SType::Name, "project:vol_demo_99"),
            ttfm::Origin::Builtin,
        );
        app.items = vec![vol.clone()];
        let def = crate::browser::def_drag_item(&vol)
            .expect("volatile tag def must yield DefDragItem::Tag");
        assert!(matches!(
            def,
            crate::domain::dnd::DefDragItem::Tag { ref tag, .. }
                if *tag == crate::domain::tags::parse_tag("project:vol_demo_99").unwrap()
        ));
        app.handle(Msg::Dropped(
            crate::kit::dnd::Payload::DefItems(vec![def]),
            crate::kit::dnd::Zone::Stage,
        ))
        .unwrap();
        assert!(app
            .staged
            .explicit()
            .iter()
            .chain(app.staged.temp().iter())
            .any(|e| matches!(
                &e.staged,
                crate::stage::Staged::Tags(ts) if ts == std::slice::from_ref(&tag)
            )));

        app.handle(Msg::RegisterVolatileDef(
            crate::domain::tags::VolatileDefTarget::Tag(tag.clone()),
        ))
        .unwrap();
        assert!(
            db.find_tag_item(&tag).is_some_and(|it| it.id.is_stored()),
            "registered volatile tag def must be stored in DB"
        );
    });
}
