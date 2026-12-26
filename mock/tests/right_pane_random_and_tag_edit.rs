use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib::translate::IntoGlib;
use relm4::gtk::prelude::*;
use ttfm::edit::QueryType;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TagType, TypedTag};

use super::helpers::{descendants, drain, listen, named, pump, AlwaysConfirm};
use crate::app::{key_action, KeyAction, Msg};
use crate::model::db::{Db, TagCursor, TagFilter, TypeMatch, TAG_PAGE};
use crate::model::tags::{
    build_replace_old_query, can_untag, id_query, item_all_tags, item_path,
    item_title, parse_tag, tag_text,
};
use crate::test_support::TempHome;
use crate::ui::dnd::Origin as DndOrigin;
use crate::ui::items::Items;
use crate::ui::overlay::Panel;
use crate::ui::side::{Side, TagList};
use crate::ui::{build_tag_menu, build_tag_menu_readonly, Ctx};

fn setup_side(db: Rc<Db>) -> (Side, gtk::Overlay, Rc<RefCell<Vec<Msg>>>, Ctx) {
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    (side, overlay, listen(rx), ctx)
}

fn menu_labels(menu: &gtk::Box) -> Vec<String> {
    let mut out = Vec::new();
    let mut child = menu.first_child();
    while let Some(w) = child {
        if let Some(btn) = w.downcast_ref::<gtk::Button>() {
            out.push(btn.label().unwrap_or_default().to_string());
        }
        child = w.next_sibling();
    }
    out
}

fn header_widget_names(side: &Side) -> Vec<String> {
    let func_btn = named(&side.inspector, "side-func-mode");
    let header = func_btn.parent().unwrap();
    let mut names = Vec::new();
    let mut child = header.first_child();
    while let Some(w) = child {
        let name = w.widget_name().to_string();
        if name.starts_with("side-") {
            names.push(name);
        }
        child = w.next_sibling();
    }
    names
}

fn emit_secondary_click(widget: &impl IsA<gtk::Widget>) {
    emit_click(widget, gdk::BUTTON_SECONDARY);
}

fn emit_primary_click(widget: &impl IsA<gtk::Widget>) {
    emit_click(widget, gdk::BUTTON_PRIMARY);
}

fn emit_click(widget: &impl IsA<gtk::Widget>, button: u32) {
    let controllers = widget.observe_controllers();
    let click = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|obj| {
            let g = obj.downcast::<gtk::GestureClick>().ok()?;
            (g.button() == button).then_some(g)
        })
        .expect("GestureClick for button must exist");
    click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

fn press_entry_key(
    entry: &gtk::Entry,
    key: gdk::Key,
    state: gdk::ModifierType,
) {
    let controllers = entry.observe_controllers();
    let keys = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|obj| obj.downcast::<gtk::EventControllerKey>().ok())
        .expect("entry must have EventControllerKey");
    keys.emit_by_name::<bool>(
        "key-pressed",
        &[&key.into_glib(), &0u32, &state],
    );
}

fn collect_all_tags_with_seed(
    db: &Db,
    custom: bool,
    filter: &TagFilter,
    seed: Option<u64>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = Some(TagCursor::default());
    while let Some(at) = cursor {
        let page = if custom {
            db.user_tag_page_with_seed(filter, at, seed)
        } else {
            db.system_tag_page_with_seed(filter, at, seed)
        };
        assert!(page.entries.len() <= TAG_PAGE);
        out.extend(page.entries.iter().map(ToString::to_string));
        cursor = page.next;
    }
    out
}

#[test]
fn itemfile_path_resolves_for_preview_and_thumbnail() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("itemfile-preview-e2e");
        let img_path = dir.join("housed.png");
        fs::write(
            &img_path,
            crate::model::db::sample_file_bytes("photos/cat.png"),
        )
        .unwrap();

        let mut item = Item::new_empty(ItemId::Stored(77), ItemKind::File);
        item.tags.push(
            TypedTag::new(SType::Itemfile, img_path.to_string_lossy().as_ref()),
            Origin::File,
        );
        item.tags
            .push(TypedTag::new(SType::Name, "housed.png"), Origin::File);
        assert_eq!(item_path(&item), Some(img_path));

        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(900, 620, &overlay);
        items.show(false, false, &[item], Some(false), None);
        pump(Duration::from_millis(60));

        let pics: Vec<_> = descendants(items.root.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Picture>().ok())
            .collect();
        assert!(
            !pics.is_empty(),
            "itemfile image must load in focus preview"
        );
    });
}

#[test]
fn dice_button_toggles_rerolls_and_keeps_focus_frame_order() {
    crate::on_gtk_thread(|| {
        let db = Rc::new(Db::with_samples().unwrap());
        for i in 0..24 {
            let tag = parse_tag(&format!("pool{}:v{i:02}", i % 4)).unwrap();
            db.create_tag(&tag).unwrap();
        }
        let (side, overlay, seen, _ctx) = setup_side(db.clone());
        let _win = crate::test_window(420, 640, &overlay);

        assert_eq!(
            header_widget_names(&side),
            vec![
                "side-type-toggle",
                "side-click-mode",
                "side-func-mode",
                "side-random-button",
                "side-clear-button",
                "side-filter-heading",
                "side-trash-button",
            ]
        );

        let attached = vec![
            (parse_tag("status:todo").unwrap(), 1),
            (parse_tag("project:selector").unwrap(), 1),
            (parse_tag("priority:high").unwrap(), 1),
        ];
        side.show_inspector(1, attached, 1);
        side.load_more(TagList::User);
        pump(Duration::from_millis(30));

        let attached_before = side.visible_attached_tag_order_for_test();
        let normal_lib = side.visible_library_tag_order_for_test();
        assert!(normal_lib.len() >= 10);

        let dice = named(&side.inspector, "side-random-button")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!dice.has_css_class("random-mode-active"));

        dice.emit_clicked();
        drain(&seen);
        side.show_inspector(
            1,
            vec![
                (parse_tag("status:todo").unwrap(), 1),
                (parse_tag("project:selector").unwrap(), 1),
                (parse_tag("priority:high").unwrap(), 1),
            ],
            1,
        );
        side.load_more(TagList::User);
        pump(Duration::from_millis(30));

        assert!(dice.has_css_class("random-mode-active"));
        let seed_a = side.random_seed_for_test().unwrap();
        let random_a = side.visible_library_tag_order_for_test();
        assert_eq!(side.visible_attached_tag_order_for_test(), attached_before);
        assert_ne!(random_a, normal_lib);

        emit_secondary_click(&dice);
        drain(&seen);
        side.show_inspector(
            1,
            vec![
                (parse_tag("status:todo").unwrap(), 1),
                (parse_tag("project:selector").unwrap(), 1),
                (parse_tag("priority:high").unwrap(), 1),
            ],
            1,
        );
        side.load_more(TagList::User);
        pump(Duration::from_millis(30));

        assert!(dice.has_css_class("random-mode-active"));
        let seed_b = side.random_seed_for_test().unwrap();
        assert_ne!(seed_a, seed_b);
        let random_b = side.visible_library_tag_order_for_test();
        assert_eq!(side.visible_attached_tag_order_for_test(), attached_before);
        assert_ne!(random_b, random_a);

        dice.emit_clicked();
        drain(&seen);
        side.show_inspector(
            1,
            vec![
                (parse_tag("status:todo").unwrap(), 1),
                (parse_tag("project:selector").unwrap(), 1),
                (parse_tag("priority:high").unwrap(), 1),
            ],
            1,
        );
        side.load_more(TagList::User);
        pump(Duration::from_millis(30));

        assert!(!dice.has_css_class("random-mode-active"));
        assert_eq!(side.random_seed_for_test(), None);
        assert_eq!(side.visible_library_tag_order_for_test(), normal_lib);
    });
}

#[test]
fn random_filter_keeps_exact_first_and_pages_without_duplicates() {
    let db = Db::with_samples().unwrap();
    for i in 0..30 {
        let tag = parse_tag(&format!("alpha{}:item_01_{i:02}", i % 3)).unwrap();
        db.create_tag(&tag).unwrap();
    }
    let exact = parse_tag("kind:item_01").unwrap();
    db.create_tag(&exact).unwrap();
    db.create_type(&TagType::from("alpha")).unwrap();
    db.create_type(&TagType::from("alphabet")).unwrap();

    let filter = TagFilter::parse("item_01");
    let baseline = collect_all_tags_with_seed(&db, true, &filter, None);
    let rand_a = collect_all_tags_with_seed(&db, true, &filter, Some(101));
    let rand_b = collect_all_tags_with_seed(&db, true, &filter, Some(202));

    let set_base: HashSet<_> = baseline.iter().collect();
    let set_a: HashSet<_> = rand_a.iter().collect();
    let set_b: HashSet<_> = rand_b.iter().collect();
    assert_eq!(rand_a.len(), set_a.len(), "no duplicates across pages");
    assert_eq!(set_base, set_a);
    assert_eq!(set_base, set_b);
    assert_eq!(rand_a.first().map(String::as_str), Some("kind:item_01"));
    assert_eq!(rand_b.first().map(String::as_str), Some("kind:item_01"));
    assert_ne!(rand_a, rand_b);

    let type_filter = TagFilter::parse("alpha");
    let types_page = db.type_entry_page_with_seed(
        true,
        &type_filter,
        TagCursor::default(),
        Some(77),
    );
    assert_eq!(
        types_page.entries.first().map(|e| e.match_kind),
        Some(TypeMatch::Exact)
    );
    assert!(types_page
        .entries
        .windows(2)
        .all(|w| w[0].match_kind <= w[1].match_kind));
}

#[test]
fn tag_menu_shows_edit_only_for_replaceable_tags() {
    crate::on_gtk_thread(|| {
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);

        for raw in ["status:todo", "name:readme", "rank:5", "path:/tmp/a.txt"] {
            let tag = parse_tag(raw).unwrap();
            let labels = menu_labels(&build_tag_menu(
                &panel,
                &tx,
                tag,
                DndOrigin::Library,
                false,
            ));
            assert_eq!(
                labels.first().map(String::as_str),
                Some("タグを編集"),
                "{raw}: {labels:?}"
            );
        }

        for non_edit in [
            TypedTag::new(SType::TypedTag, "*"),
            TypedTag::new(SType::Type, "*"),
            TypedTag::new(SType::Size, 100_i64),
            TypedTag::new(SType::ItemId, 1_i64),
            TypedTag::new(SType::Itemfile, "/tmp/x"),
        ] {
            let labels = menu_labels(&build_tag_menu(
                &panel,
                &tx,
                non_edit.clone(),
                DndOrigin::Library,
                false,
            ));
            assert!(!labels.iter().any(|l| l == "タグを編集"), "{non_edit}");
        }

        let ro = menu_labels(&build_tag_menu_readonly(
            &panel,
            &tx,
            parse_tag("status:todo").unwrap(),
        ));
        assert!(!ro.iter().any(|l| l == "タグを編集"));
    });
}

#[test]
fn inline_tag_edit_focuses_label_moves_to_type_and_completes() {
    crate::on_gtk_thread(|| {
        assert!(matches!(
            key_action(gdk::Key::F2, gdk::ModifierType::empty(), false, false),
            Some(KeyAction::Emit(Msg::EditSelectedTag))
        ));

        let _css = super::helpers::ScopedCss::load();
        let db = Rc::new(Db::with_samples().unwrap());
        let (side, overlay, seen, _ctx) = setup_side(db);
        let win = crate::test_window(420, 640, &overlay);

        let status_todo = parse_tag("status:todo").unwrap();
        let rank_one = parse_tag("rank:1").unwrap();
        side.set_focused(true);
        side.show_inspector(
            1,
            vec![(status_todo.clone(), 1), (rank_one.clone(), 1)],
            1,
        );
        pump(Duration::from_millis(30));

        assert!(side.start_inline_edit(&status_todo, DndOrigin::Inspector));
        pump(Duration::from_millis(20));

        let chip = descendants(&side.inspector.clone().upcast())
            .into_iter()
            .find(|w| w.has_css_class("tag-chip-editing") && w.is_visible())
            .expect("editing chip must exist");
        let label_entry = named(&side.inspector, "tag-edit-label-entry")
            .downcast::<gtk::Entry>()
            .unwrap();
        let type_entry = named(&side.inspector, "tag-edit-type-entry")
            .downcast::<gtk::Entry>()
            .unwrap();
        assert!(crate::pump_until(Duration::from_millis(400), || {
            crate::ui::focused_within(&label_entry)
                && chip.width() > 0
                && label_entry.width() > 0
        }));

        let panel_btns: Vec<String> = descendants(overlay.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("floating-panel"))
            .flat_map(|p| descendants(&p))
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(!panel_btns.is_empty(), "completion candidates must appear");

        let init_entry_w = label_entry.width();
        let init_chip_w = chip.width();
        assert!(init_chip_w > 0 && init_chip_w <= 150, "chip={init_chip_w}");

        label_entry.set_text("much_longer_selector_tag_value");
        assert!(
            crate::pump_until(Duration::from_millis(300), || {
                label_entry.width() > init_entry_w + 20
            }),
            "init={init_entry_w} grown={}",
            label_entry.width()
        );
        label_entry.set_text("todo");
        assert!(
            crate::pump_until(Duration::from_millis(300), || {
                (label_entry.width() - init_entry_w).abs() <= 4
            }),
            "init={init_entry_w} restored={}",
            label_entry.width()
        );

        press_entry_key(
            &label_entry,
            gdk::Key::ISO_Left_Tab,
            gdk::ModifierType::SHIFT_MASK,
        );
        assert!(crate::pump_until(Duration::from_millis(200), || {
            crate::ui::focused_within(&type_entry)
        }));

        press_entry_key(&type_entry, gdk::Key::Tab, gdk::ModifierType::empty());
        assert!(crate::pump_until(Duration::from_millis(200), || {
            crate::ui::focused_within(&label_entry)
        }));

        emit_primary_click(&type_entry);
        assert!(crate::pump_until(Duration::from_millis(200), || {
            crate::ui::focused_within(&type_entry)
        }));

        type_entry.set_text("project");
        label_entry.set_text("selector");
        label_entry.emit_activate();
        pump(Duration::from_millis(20));

        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::CommitEditTag { old, new, origin }
                if old == &status_todo
                    && new == &parse_tag("project:selector").unwrap()
                    && *origin == DndOrigin::Inspector
        )));
        assert!(!side.is_editing_tag());

        side.simulate_tag_click_mods(&rank_one, Default::default());
        assert!(side.start_edit_selected_tag());
        pump(Duration::from_millis(20));
        assert!(
            descendants(&side.inspector.clone().upcast())
                .into_iter()
                .any(|w| w.widget_name() == "tag-edit-type-fixed"),
            "name/rank must keep fixed type during inline edit"
        );
        let rank_label = named(&side.inspector, "tag-edit-label-entry")
            .downcast::<gtk::Entry>()
            .unwrap();
        press_entry_key(
            &rank_label,
            gdk::Key::Escape,
            gdk::ModifierType::empty(),
        );
        pump(Duration::from_millis(20));
        assert!(!side.is_editing_tag());
        let _ = win;
    });
}

#[test]
fn replace_scope_differs_between_inspector_and_library() {
    let db = Db::with_samples().unwrap();
    let files = db.items("project:selector").unwrap();
    assert!(files.len() >= 2);
    let target_id = files[0].id;
    let other_id = files[1].id;
    let old_tag = parse_tag("project:selector").unwrap();

    let mut prompt = AlwaysConfirm;
    let scoped_old = build_replace_old_query(&old_tag, Some(&[target_id]));
    db.replace(
        &scoped_old,
        &tag_text(&parse_tag("project:focused_only").unwrap()),
        &mut prompt,
    )
    .unwrap();
    assert_eq!(db.items("project:focused_only").unwrap().len(), 1);
    assert!(db
        .items("project:selector")
        .unwrap()
        .iter()
        .any(|i| i.id == other_id));

    let global_old = build_replace_old_query(&old_tag, None);
    db.replace(
        &global_old,
        &tag_text(&parse_tag("project:global_next").unwrap()),
        &mut prompt,
    )
    .unwrap();
    assert!(db.items("project:selector").unwrap().is_empty());
    assert!(db
        .items("project:global_next")
        .unwrap()
        .iter()
        .any(|i| i.id == other_id));
}

#[test]
fn dice_symbolic_svg_is_single_evenodd_path_without_stroke() {
    let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resource/icon/dice-symbolic.svg");
    let svg = fs::read_to_string(&svg_path).unwrap();
    assert!(svg.contains("fill-rule=\"evenodd\""), "{svg}");
    assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
    for forbidden in ["stroke=", "fill=\"none\"", "<rect", "<circle", "<g"] {
        assert!(!svg.contains(forbidden), "unexpected {forbidden} in {svg}");
    }

    crate::on_gtk_thread(|| {
        crate::ui::install_default_icon_theme();
        let img = crate::ui::resource_icon_image(
            "dice-symbolic.svg",
            "side-random-icon",
            15,
        );
        assert_eq!(img.widget_name(), "side-random-icon");
        assert!(img.gicon().is_some());
    });
}

#[test]
fn random_mode_mixes_system_projections_and_reads_escaped_types() {
    let db = Db::with_samples().unwrap();
    for t in 0..12 {
        for i in 0..6 {
            let tag = parse_tag(&format!("randt{t:02}:v{i:02}")).unwrap();
            db.create_tag(&tag).unwrap();
        }
    }
    let jp_tag = parse_tag("日本:東京").unwrap();
    db.create_tag(&jp_tag).unwrap();

    let user_norm: HashSet<_> =
        collect_all_tags_with_seed(&db, true, &TagFilter::default(), None)
            .into_iter()
            .collect();
    assert!(user_norm.contains("日本:東京"), "{user_norm:?}");

    db.reset_tag_query_count();
    let p1 = db.user_tag_page_with_seed(
        &TagFilter::default(),
        TagCursor::default(),
        Some(1234),
    );
    assert_eq!(p1.entries.len(), TAG_PAGE);
    assert!(
        db.tag_query_count() <= 8,
        "user random page 1 queries must be <= 8, got {}",
        db.tag_query_count()
    );
    let user_rand = collect_all_tags_with_seed(
        &db,
        true,
        &TagFilter::default(),
        Some(1234),
    );
    let user_rand_set: HashSet<_> = user_rand.iter().cloned().collect();
    assert_eq!(user_rand.len(), user_rand_set.len());
    assert_eq!(user_rand_set, user_norm);
    assert!(user_rand_set.contains("日本:東京"));

    let sys_norm: HashSet<_> =
        collect_all_tags_with_seed(&db, false, &TagFilter::default(), None)
            .into_iter()
            .collect();
    let extra_attrs = [
        "hash",
        "item_id",
        "item_kind",
        "mtime",
        "origin",
        "rank",
        "size",
    ];
    let mut saw_extra = false;
    for seed in 1..=20 {
        let sys_p1 = db.system_tag_page_with_seed(
            &TagFilter::default(),
            TagCursor::default(),
            Some(seed),
        );
        assert_eq!(sys_p1.entries.len(), TAG_PAGE);
        if sys_p1
            .entries
            .iter()
            .any(|t| extra_attrs.contains(&t.tag_type().to_string().as_str()))
        {
            saw_extra = true;
            break;
        }
    }
    assert!(
        saw_extra,
        "unfiltered random system page 1 must include projection attrs"
    );

    let sys_rand = collect_all_tags_with_seed(
        &db,
        false,
        &TagFilter::default(),
        Some(5678),
    );
    let sys_rand_set: HashSet<_> = sys_rand.iter().cloned().collect();
    assert_eq!(sys_rand.len(), sys_rand_set.len());
    assert_eq!(sys_rand_set, sys_norm);

    let rank_p1 = db.system_tag_page_with_seed(
        &TagFilter::new("rank", ""),
        TagCursor::default(),
        Some(5678),
    );
    assert!(!rank_p1.entries.is_empty());
    assert!(rank_p1
        .entries
        .iter()
        .all(|t| t.tag_type().to_string() == "rank"));
}

#[test]
fn right_pane_tag_chips_mark_editable_and_unremovable_states() {
    crate::on_gtk_thread(|| {
        let db = Rc::new(Db::with_samples().unwrap());
        let (side, overlay, _, _ctx) = setup_side(db);
        let _win = crate::test_window(420, 640, &overlay);

        let user_tag = parse_tag("status:todo").unwrap();
        let size_tag = TypedTag::new(SType::Size, 128_i64);
        let path_tag = parse_tag("path:/tmp/demo.txt").unwrap();
        let mtime_tag = TypedTag::new(SType::Mtime, 1_700_000_000_i64);
        let itemfile_tag = TypedTag::new(SType::Itemfile, "/tmp/housed.txt");

        side.show_inspector(
            1,
            vec![
                (user_tag.clone(), 1),
                (path_tag.clone(), 1),
                (mtime_tag.clone(), 1),
                (itemfile_tag.clone(), 1),
                (size_tag.clone(), 1),
            ],
            1,
        );
        side.load_more(TagList::User);
        side.load_more(TagList::System);
        pump(Duration::from_millis(30));

        let find_in = |parent: &gtk::Widget, prefix: &str| -> gtk::Widget {
            descendants(parent)
                .into_iter()
                .find(|w| {
                    (w.has_css_class("tag-chip")
                        || w.has_css_class("tag-chip-forbidden"))
                        && w.tooltip_text()
                            .is_some_and(|t| t.starts_with(prefix))
                })
                .unwrap_or_else(|| panic!("missing chip {prefix}"))
        };

        let insp = side.inspector.upcast_ref();
        let att_frame = named(&side.inspector, "selected-tags-frame");
        let att_user = find_in(&att_frame, "status:");
        assert!(att_user.has_css_class("tag-chip"));
        assert!(!att_user.has_css_class("tag-chip-unremovable"));
        assert!(!att_user.has_css_class("tag-chip-forbidden"));

        let att_path = find_in(&att_frame, "path:");
        assert!(att_path.has_css_class("tag-chip"));
        assert!(!att_path.has_css_class("tag-chip-unremovable"));
        assert!(!att_path.has_css_class("tag-chip-forbidden"));

        let att_mtime = find_in(&att_frame, "mtime:");
        assert!(att_mtime.has_css_class("tag-chip"));
        assert!(att_mtime.has_css_class("tag-chip-unremovable"));
        assert!(!att_mtime.has_css_class("tag-chip-forbidden"));

        let att_itemfile = find_in(&att_frame, "itemfile:");
        assert!(att_itemfile.has_css_class("tag-chip"));
        assert!(!att_itemfile.has_css_class("tag-chip-unremovable"));
        assert!(!att_itemfile.has_css_class("tag-chip-forbidden"));

        let att_size = find_in(&att_frame, "size:");
        assert!(att_size.has_css_class("tag-chip-forbidden"));
        assert!(!att_size.has_css_class("tag-chip"));

        let sys_exp = named(&side.inspector, "system-tags-expander");
        let lib_meta = find_in(&sys_exp, "tag:*");
        assert!(lib_meta.has_css_class("tag-chip-forbidden"));

        let lib_user = find_in(insp, "status:");
        assert!(lib_user.has_css_class("tag-chip"));
        assert!(!lib_user.has_css_class("tag-chip-unremovable"));
        assert!(!lib_user.has_css_class("tag-chip-forbidden"));

        side.apply_finder_filter("item_kind:");
        pump(Duration::from_millis(20));
        let lib_kind = find_in(&sys_exp, "item_kind:");
        assert!(lib_kind.has_css_class("tag-chip-forbidden"));
        assert!(!lib_kind.has_css_class("tag-chip"));

        side.apply_finder_filter("rank:");
        pump(Duration::from_millis(20));
        let lib_rank = find_in(&sys_exp, "rank:");
        assert!(lib_rank.has_css_class("tag-chip"));
        assert!(lib_rank.has_css_class("tag-chip-unremovable"));
        assert!(!lib_rank.has_css_class("tag-chip-forbidden"));
    });
}

#[test]
fn focused_file_shows_name_tag_edits_it_and_keeps_real_path() {
    let db = Db::with_samples().unwrap();
    let cats = db.items("filename:cat.png").unwrap();
    assert_eq!(cats.len(), 1);
    let cat = cats[0].clone();

    let init_name = TypedTag::new(SType::Name, "cat.png");
    assert!(
        item_all_tags(&cat).contains(&init_name),
        "auto-resolved name tag must appear in inspector tags: {:?}",
        item_all_tags(&cat)
    );
    let orig_path = item_path(&cat).expect("cat.png must have real path");
    assert!(orig_path.exists(), "missing sample file at {orig_path:?}");

    let mut prompt = AlwaysConfirm;
    let old_q = build_replace_old_query(&init_name, Some(&[cat.id]));
    let resp = db.replace(&old_q, "name:my_cat", &mut prompt).unwrap();
    assert!(resp.updated > 0);

    let reloaded = db.items(&id_query(&[cat.id])).unwrap().pop().unwrap();
    assert_eq!(item_title(&reloaded), "my_cat");
    let reloaded_tags = item_all_tags(&reloaded);
    assert!(
        reloaded_tags.contains(&TypedTag::new(SType::Name, "my_cat")),
        "{reloaded_tags:?}"
    );
    assert!(
        !reloaded_tags.contains(&init_name),
        "old name must be replaced: {reloaded_tags:?}"
    );
    assert_eq!(item_path(&reloaded), Some(orig_path.clone()));
    assert!(orig_path.exists());
    assert_eq!(db.ids_of(&[orig_path.clone()]).unwrap(), vec![cat.id]);

    let second_old = build_replace_old_query(
        &TypedTag::new(SType::Name, "my_cat"),
        Some(&[cat.id]),
    );
    let resp2 = db
        .replace(&second_old, "name:second_cat", &mut prompt)
        .unwrap();
    assert!(resp2.updated > 0);
    let reloaded2 = db.items(&id_query(&[cat.id])).unwrap().pop().unwrap();
    assert_eq!(item_title(&reloaded2), "second_cat");
    assert_eq!(item_path(&reloaded2), Some(orig_path));
}

#[test]
fn untagging_path_from_item_houses_file_into_itemfile() {
    let db = Db::with_samples().unwrap();
    let dir = TempHome::new("untag-path-house-itemfile");
    let file_path = dir.join("house_me.txt");
    fs::write(&file_path, "house me").unwrap();
    let ids = db.register(&[file_path]).unwrap();
    let item = db.items(&id_query(&ids)).unwrap().pop().unwrap();
    let path_tag = item_all_tags(&item)
        .into_iter()
        .find(|tag| tag.tag_type() == TagType::Base(SType::Path))
        .expect("registered file must have path tag");
    assert!(can_untag(&path_tag.tag_type()));

    let mut prompt = AlwaysConfirm;
    let resp = db
        .edit(
            &id_query(&[item.id]),
            Some(&tag_text(&path_tag)),
            QueryType::Untag,
            &mut prompt,
        )
        .unwrap();
    assert!(resp.fs_ops >= 1, "{resp:?}");
    assert!(resp.housed_items.contains(&item.id), "{resp:?}");

    let reloaded = db.items(&id_query(&[item.id])).unwrap().pop().unwrap();
    let tags = item_all_tags(&reloaded);
    assert!(
        tags.iter()
            .all(|tag| tag.tag_type() != TagType::Base(SType::Path)),
        "{tags:?}"
    );
    assert!(
        tags.iter()
            .any(|tag| tag.tag_type() == TagType::Base(SType::Itemfile)),
        "{tags:?}"
    );
}

#[test]
fn inline_tag_edit_cancel_via_panel_escape_path_does_not_reenter_borrow() {
    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let db = Rc::new(Db::with_samples().unwrap());
        let (side, overlay, _, ctx) = setup_side(db);
        let _win = crate::test_window(420, 640, &overlay);

        let status_todo = parse_tag("status:todo").unwrap();
        side.show_inspector(1, vec![(status_todo.clone(), 1)], 1);
        pump(Duration::from_millis(30));

        assert!(side.start_inline_edit(&status_todo, DndOrigin::Inspector));
        pump(Duration::from_millis(20));
        assert!(descendants(side.inspector.upcast_ref())
            .into_iter()
            .any(|w| w.has_css_class("tag-chip-editing") && w.is_visible()));

        assert!(ctx.panel.cancel_inline_or_close());
        pump(Duration::from_millis(20));
        assert!(!descendants(side.inspector.upcast_ref())
            .into_iter()
            .any(|w| w.has_css_class("tag-chip-editing") && w.is_visible()));
        assert!(!ctx.panel.is_open());
        assert!(!ctx.panel.cancel_inline_or_close());
    });
}
