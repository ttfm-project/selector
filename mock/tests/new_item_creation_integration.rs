use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};
use ttfm::types::SType;
use ttfm::{ItemKind, TypedTag};

use super::helpers::{descendants, drain, listen, pump, AlwaysConfirm};
use crate::app::{blocked_by_delete_preview, blocked_by_focus, Msg};
use crate::model::db::Db;
use crate::model::new_item::{
    build_create_spec, creation_menu_items, plan_creation_branches,
    CreateChoice, CreateExecPlan, PROVISIONAL_ITEM_NAME,
};
use crate::model::preview::load_full_editable_text;
use crate::model::tags::{id_query, item_path, tag_value};
use crate::model::templates::discover_templates_in;
use crate::test_support::TempHome;
use crate::ui::items::Items;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

fn setup_items(db: Rc<Db>) -> (Items, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let items = Items::new(&ctx);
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
            "新規アイテム",
            "新規テキストファイル",
            "Memo.md",
            "Sheet.csv",
        ]
    );
    assert!(!star_menu[0].is_template);
    assert!(!star_menu[1].is_template);
    assert!(star_menu[2].is_template);
    assert!(star_menu[3].is_template);

    let target_dir = TempHome::new("parent-menu");
    let query =
        format!("parentdir:\"{}\" & project:demo", target_dir.display());
    let dir_branches = plan_creation_branches(&query).unwrap();
    let dir_menu = creation_menu_items(&dir_branches, &templates);
    let dir_labels: Vec<&str> =
        dir_menu.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(
        dir_labels,
        vec![
            format!("新規テキストファイル ({})", target_dir.display()),
            "Memo.md".into(),
            "Sheet.csv".into(),
        ]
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
    for q in ["tag:*", "type:*", "type:tag", "type:type"] {
        let branches = plan_creation_branches(q).unwrap();
        assert!(
            creation_menu_items(&branches, &[]).is_empty(),
            "query {q} must not allow creation"
        );
    }
    let wildcard = plan_creation_branches("parentdir:\"/tmp/*\"").unwrap();
    assert!(creation_menu_items(&wildcard, &[]).is_empty());
    assert!(plan_creation_branches("a:1 &").is_err());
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

    crate::on_gtk_thread(|| {
        let db = Rc::new(Db::with_samples().unwrap());
        let (items, overlay, seen) = setup_items(db.clone());
        let _win = crate::test_window(900, 600, &overlay);
        let one = db.items("name:cat.png").unwrap();
        items.set_items(&one, false);
        items.show(false, false, &[], None, None);
        pump(Duration::from_millis(40));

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
        items.show(false, true, &[], None, None);
        pump(Duration::from_millis(20));
        drain(&seen);
        secondary.emit_by_name::<()>("pressed", &[&1i32, &bx, &by]);
        let msgs = drain(&seen);
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::OpenCreateMenu { .. })),
            "trash mode must not open create menu: {msgs:?}"
        );
    });
}
