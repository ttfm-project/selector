use std::fs;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::config::ConfirmMode;
use ttfm::edit::{QueryType, WriteOptions};
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin as TagOrigin, TagType, TypedTag};

use super::helpers::{
    capture_widget_png, descendants, named, pump, AlwaysConfirm, ScopedCss,
};
use crate::model::db::Db;
use crate::model::decal::{collect_decal_entries, DecalEntry, DecalEntryKind};
use crate::model::dnd::{
    can_accept_drop, resolve_drop, AttachTarget, DefDragItem, DropAction,
    DropItemTarget, Origin, Payload, Zone,
};
use crate::model::query::QueryFunc;
use crate::model::tags::{
    id_query, parse_tag, tag_definition_query, type_definition_query,
};
use crate::test_support::TempHome;
use crate::ui::decal_dialog::{build_decal_modal_form, DecalSide};
use crate::ui::overlay::Modal;

fn mk_file_item(id: i64, dir: &str, name: &str) -> Item {
    let file_id = ItemId::Stored(TagOrigin::File.block_lo() + id);
    let mut item = Item::new_empty(file_id, ItemKind::File);
    item.tags
        .push(TypedTag::new(SType::Parentdir, dir), TagOrigin::Builtin);
    item.tags
        .push(TypedTag::new(SType::Filename, name), TagOrigin::File);
    item.tags.push(
        TypedTag::new(SType::Path, format!("{dir}/{name}")),
        TagOrigin::File,
    );
    item.tags
        .push(TypedTag::new(SType::Name, name), TagOrigin::File);
    item
}

#[test]
fn dnd_matrix_covers_normal_tag_def_and_type_def_items() {
    let proj = parse_tag("project:alpha").unwrap();
    let status = parse_tag("status:todo").unwrap();
    let size = parse_tag("size:10").unwrap();
    let mood = TagType::from("mood");

    let n1 = ItemId::Stored(1);
    let n2 = ItemId::Stored(2);
    let t1 = ItemId::Stored(10);
    let t2 = ItemId::Stored(11);
    let y1 = ItemId::Stored(20);
    let y2 = ItemId::Stored(21);
    let vol = ItemId::Volatile(0);

    let normal_1 = Payload::Items(vec![n1]);
    let staged_1 = Payload::StagedItems(7, vec![n1]);
    let def_tag_1 = Payload::DefItems(vec![DefDragItem::Tag {
        id: t1,
        tag: proj.clone(),
    }]);
    let def_tag_ro = Payload::DefItems(vec![DefDragItem::Tag {
        id: t1,
        tag: size.clone(),
    }]);
    let def_type_1 = Payload::DefItems(vec![DefDragItem::Type {
        id: y1,
        tag_type: mood.clone(),
    }]);
    let def_vol = Payload::DefItems(vec![DefDragItem::Tag {
        id: vol,
        tag: proj.clone(),
    }]);
    let side_proj = Payload::Tag(proj.clone(), Origin::Library);
    let side_size = Payload::Tag(size.clone(), Origin::Library);

    let z_n1 = Zone::Item(DropItemTarget::Normal(n1));
    let z_n2 = Zone::Item(DropItemTarget::Normal(n2));
    let z_tag2 = Zone::Item(DropItemTarget::TagDef {
        id: t2,
        tag: status.clone(),
    });
    let z_tag_ro = Zone::Item(DropItemTarget::TagDef { id: t2, tag: size });
    let z_type2 = Zone::Item(DropItemTarget::TypeDef {
        id: y2,
        tag_type: mood.clone(),
    });
    let z_tag_vol = Zone::Item(DropItemTarget::TagDef {
        id: vol,
        tag: status.clone(),
    });
    let z_tag_self = Zone::Item(DropItemTarget::TagDef {
        id: t1,
        tag: proj.clone(),
    });
    let z_type_self = Zone::Item(DropItemTarget::TypeDef {
        id: y1,
        tag_type: mood.clone(),
    });

    // Normal -> Normal: decal, self-drop rejected.
    assert!(can_accept_drop(&normal_1, &z_n2, false));
    assert!(can_accept_drop(&staged_1, &z_n2, false));
    assert!(!can_accept_drop(&normal_1, &z_n1, false));
    let res =
        resolve_drop(normal_1.clone(), &z_n2, QueryFunc::Id, |_| None).unwrap();
    assert_eq!(
        res.action,
        DropAction::DecalItems {
            from: vec![n1],
            to: n2,
        }
    );

    // Tag def -> Normal: attach defined tag; non-editable rejected.
    assert!(can_accept_drop(&def_tag_1, &z_n2, false));
    assert!(!can_accept_drop(&def_tag_ro, &z_n2, false));
    let res = resolve_drop(def_tag_1.clone(), &z_n2, QueryFunc::Id, |_| None)
        .unwrap();
    assert_eq!(
        res.action,
        DropAction::AttachTags {
            target: AttachTarget::Drag(n2),
            tags: vec![proj.clone()],
        }
    );

    // Normal -> Tag def: attach defined tag; non-editable rejected.
    assert!(can_accept_drop(&normal_1, &z_tag2, false));
    assert!(!can_accept_drop(&normal_1, &z_tag_ro, false));
    let res = resolve_drop(normal_1.clone(), &z_tag2, QueryFunc::Id, |_| None)
        .unwrap();
    assert_eq!(
        res.action,
        DropAction::AttachTags {
            target: AttachTarget::Explicit(vec![n1]),
            tags: vec![status.clone()],
        }
    );

    // Type def <-> Normal: rejected both directions.
    assert!(!can_accept_drop(&def_type_1, &z_n2, false));
    assert!(!can_accept_drop(&normal_1, &z_type2, false));
    assert!(!can_accept_drop(&staged_1, &z_type2, false));

    // Def -> Def: decal when both stored and non-self.
    assert!(can_accept_drop(&def_tag_1, &z_tag2, false));
    assert!(can_accept_drop(&def_type_1, &z_tag2, false));
    assert!(can_accept_drop(&def_tag_1, &z_type2, false));
    assert!(!can_accept_drop(&def_tag_1, &z_tag_self, false));
    assert!(!can_accept_drop(&def_type_1, &z_type_self, false));
    assert!(!can_accept_drop(&def_vol, &z_tag2, false));
    assert!(!can_accept_drop(&def_tag_1, &z_tag_vol, false));
    let res =
        resolve_drop(def_tag_1, &z_tag2, QueryFunc::Id, |_| None).unwrap();
    assert_eq!(
        res.action,
        DropAction::DecalDefs {
            from: vec![DefDragItem::Tag {
                id: t1,
                tag: proj.clone(),
            }],
            to: DropItemTarget::TagDef {
                id: t2,
                tag: status,
            },
        }
    );

    // Side Tag -> stored Def: AttachTagsToDef.
    assert!(can_accept_drop(&side_proj, &z_tag2, false));
    assert!(can_accept_drop(&side_proj, &z_type2, false));
    assert!(!can_accept_drop(&side_size, &z_tag2, false));
    assert!(!can_accept_drop(&side_proj, &z_tag_vol, false));
    let res =
        resolve_drop(side_proj, &z_type2, QueryFunc::Id, |_| None).unwrap();
    assert_eq!(
        res.action,
        DropAction::AttachTagsToDef {
            target: DropItemTarget::TypeDef {
                id: y2,
                tag_type: mood,
            },
            tags: vec![proj],
        }
    );
}

#[test]
fn db_decal_transfers_tags_between_files_and_definition_items() {
    let dir = TempHome::new("decal-e2e");
    let path_a = dir.join("a.txt");
    let path_b = dir.join("b.txt");
    let path_c = dir.join("c.txt");
    let path_d = dir.join("d.txt");
    fs::write(&path_a, "alpha").unwrap();
    fs::write(&path_b, "beta").unwrap();
    fs::write(&path_c, "gamma").unwrap();
    fs::write(&path_d, "delta").unwrap();

    let db = Db::with_samples().unwrap();
    let ids = db.register(&[path_a, path_b, path_c, path_d]).unwrap();
    let (id_a, id_b, id_c, id_d) = (ids[0], ids[1], ids[2], ids[3]);
    let mut prompt = AlwaysConfirm;
    let opts = WriteOptions::interactive().on_confirm(ConfirmMode::Never);
    db.edit_with_options(
        &id_query(&[id_a]),
        Some("project:alpha status:todo rank:2"),
        QueryType::Tag,
        opts.clone(),
        &mut prompt,
    )
    .unwrap();

    // "*:" transfers tags AND filelink to source A.
    db.decal_with_options(
        &id_query(&[id_a]),
        "*:",
        &id_query(&[id_b]),
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    let item_b = db.items(&id_query(&[id_b])).unwrap().pop().unwrap();
    assert!(item_b
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("project", "alpha")));
    assert!(item_b
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("status", "todo")));
    assert_eq!(item_b.rank, 2);
    assert!(item_b
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag.tag_type() == TagType::Base(SType::Filelink)));

    // "*: - path:" transfers tags WITHOUT filelink.
    db.decal_with_options(
        &id_query(&[id_a]),
        "*: - path:",
        &id_query(&[id_c]),
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    let item_c = db.items(&id_query(&[id_c])).unwrap().pop().unwrap();
    assert!(item_c
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("project", "alpha")));
    assert!(!item_c
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag.tag_type() == TagType::Base(SType::Filelink)));

    // "*: - status:todo" omits only status:todo.
    db.decal_with_options(
        &id_query(&[id_a]),
        "*: - status:todo",
        &id_query(&[id_d]),
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    let item_d = db.items(&id_query(&[id_d])).unwrap().pop().unwrap();
    assert!(item_d
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("project", "alpha")));
    assert!(!item_d
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("status", "todo")));

    // Definition -> Definition decal (Tag -> Tag and Type -> Tag).
    let def_src = parse_tag("project:dsrc").unwrap();
    let def_dst = parse_tag("status:ddst").unwrap();
    let type_src = TagType::from("mood_dsrc");
    assert!(db.create_tag(&def_src).unwrap());
    assert!(db.create_tag(&def_dst).unwrap());
    assert!(db.create_type(&type_src).unwrap());
    db.edit_with_options(
        &tag_definition_query(&def_src),
        Some("group:ui priority:high"),
        QueryType::Tag,
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    db.decal_with_options(
        &tag_definition_query(&def_src),
        "*:",
        &tag_definition_query(&def_dst),
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    let dst_after_tag = db.find_tag_item(&def_dst).unwrap();
    assert!(dst_after_tag
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("group", "ui")));
    assert!(dst_after_tag
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("priority", "high")));

    let def_dst2 = parse_tag("status:ddst2").unwrap();
    assert!(db.create_tag(&def_dst2).unwrap());
    db.edit_with_options(
        &type_definition_query(&type_src),
        Some("group:core"),
        QueryType::Tag,
        opts.clone(),
        &mut prompt,
    )
    .unwrap();
    db.decal_with_options(
        &type_definition_query(&type_src),
        "*:",
        &tag_definition_query(&def_dst2),
        opts,
        &mut prompt,
    )
    .unwrap();
    let dst_after_type = db.find_tag_item(&def_dst2).unwrap();
    assert!(dst_after_type
        .tags
        .entries
        .iter()
        .any(|e| e.typed_tag == TypedTag::new("group", "core")));
}

#[test]
fn decal_modal_syncs_tag_and_type_modes_query_identicons_and_cta() {
    crate::on_gtk_thread(|| {
        let mut src = mk_file_item(1, "/tmp", "cat.png");
        src.tags
            .push(TypedTag::new("project", "alpha"), TagOrigin::User);
        src.tags
            .push(TypedTag::new("project", "beta"), TagOrigin::User);
        src.tags
            .push(TypedTag::new("status", "todo"), TagOrigin::User);
        let entries = collect_decal_entries(&[src], &[ItemId::Stored(2)]);
        assert_eq!(entries.len(), 5);

        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let from =
            DecalSide::single_icon("cat.png", "image-x-generic-symbolic");
        let to = DecalSide::single_icon("sea.jpg", "image-x-generic-symbolic");
        let form = build_decal_modal_form(&from, &to, &entries, &modal);
        overlay.set_child(Some(&form.root));
        let _win = crate::test_window(640, 520, &overlay);
        pump(Duration::from_millis(20));

        let dir_cards = named(&form.root, "decal-direction-cards");
        let footer = named(&form.root, "decal-list-footer");
        assert_eq!(dir_cards.halign(), gtk::Align::Center);
        assert_eq!(footer.halign(), gtk::Align::Center);

        let stack = named(&form.root, "decal-buttons-stack")
            .downcast::<gtk::Stack>()
            .unwrap();
        assert_eq!(stack.visible_child_name().as_deref(), Some("tag"));

        let mode_toggle = named(&form.root, "decal-mode-toggle")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        let query_entry = named(&form.root, "decal-type-query-entry")
            .downcast::<gtk::Entry>()
            .unwrap();
        let query_err = named(&form.root, "decal-query-error")
            .downcast::<gtk::Label>()
            .unwrap();
        let count_lbl = named(&form.root, "decal-selected-count")
            .downcast::<gtk::Label>()
            .unwrap();
        let select_all = named(&form.root, "decal-select-all")
            .downcast::<gtk::Button>()
            .unwrap();
        let deselect_all = named(&form.root, "decal-deselect-all")
            .downcast::<gtk::Button>()
            .unwrap();

        assert_eq!(select_all.label().as_deref(), Some("All"));
        assert_eq!(deselect_all.label().as_deref(), Some("Clear"));
        assert_eq!(query_entry.text().as_str(), "*:");
        assert!(form.is_submittable());
        assert_eq!(count_lbl.text().as_str(), "4 / 5");
        assert!(query_err.is_visible());
        assert_eq!(query_err.text().as_str(), "");

        let alpha_idx = entries
            .iter()
            .position(|e| {
                matches!(
                    &e.kind,
                    DecalEntryKind::Tag(t)
                        if t == &TypedTag::new("project", "alpha")
                )
            })
            .unwrap();
        let alpha_btn =
            named(&form.root, &format!("decal-tag-btn-{alpha_idx}"))
                .downcast::<gtk::ToggleButton>()
                .unwrap();
        alpha_btn.set_active(false);
        pump(Duration::from_millis(10));
        assert_eq!(form.effective_query().unwrap(), "*: - project:alpha");
        assert_eq!(count_lbl.text().as_str(), "3 / 5");

        // Switch to Type mode -> project: (1/2) partial, filelink:, name:.
        mode_toggle.set_active(true);
        pump(Duration::from_millis(10));
        assert_eq!(stack.visible_child_name().as_deref(), Some("type"));
        let proj_btn = named(&form.root, "decal-type-btn-project")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        let proj_lbl = proj_btn.child().and_downcast::<gtk::Label>().unwrap();
        assert!(proj_btn.is_active());
        assert!(proj_btn.has_css_class("decal-type-toggle-partial"));
        assert_eq!(proj_lbl.text().as_str(), "project: (1/2)");

        let filelink_btn = named(&form.root, "decal-type-btn-filelink")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        let filelink_lbl =
            filelink_btn.child().and_downcast::<gtk::Label>().unwrap();
        assert_eq!(filelink_lbl.text().as_str(), "filelink:");
        let name_btn = named(&form.root, "decal-type-btn-name")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        let name_lbl = name_btn.child().and_downcast::<gtk::Label>().unwrap();
        assert_eq!(name_lbl.text().as_str(), "name:");

        // Selecting a single Type uses shorter OR form instead of subtraction.
        query_entry.set_text("status:");
        pump(Duration::from_millis(10));
        assert_eq!(form.effective_query().unwrap(), "status:");
        assert_eq!(count_lbl.text().as_str(), "1 / 5");

        // Selecting a single tag uses shorter direct form.
        query_entry.set_text("project:alpha");
        pump(Duration::from_millis(10));
        assert_eq!(form.effective_query().unwrap(), "project:alpha");
        assert!(proj_btn.has_css_class("decal-type-toggle-partial"));

        // Invalid syntax disables primary CTA and shows red error text.
        query_entry.set_text("*: - (");
        pump(Duration::from_millis(10));
        assert!(!form.is_submittable());
        assert!(!query_err.text().is_empty());
        assert!(query_entry.has_css_class("decal-query-entry-error"));

        // Clear deselects everything, keeping reserved error label visible.
        deselect_all.emit_clicked();
        pump(Duration::from_millis(10));
        assert_eq!(count_lbl.text().as_str(), "0 / 5");
        assert_eq!(query_entry.text().as_str(), "");
        assert!(!form.is_submittable());
        assert!(query_err.is_visible());
        assert!(!query_err.text().is_empty());

        // All selects "*:" scope and leaves explicit-only name: unchecked.
        select_all.emit_clicked();
        pump(Duration::from_millis(10));
        assert!(proj_btn.is_active());
        assert!(!proj_btn.has_css_class("decal-type-toggle-partial"));
        assert!(filelink_btn.is_active());
        assert!(!name_btn.is_active());
        assert_eq!(form.effective_query().unwrap(), "*:");
        assert_eq!(count_lbl.text().as_str(), "4 / 5");
        assert!(form.is_submittable());
        assert_eq!(query_err.text().as_str(), "");
        assert!(!query_entry.has_css_class("decal-query-entry-error"));

        // > 12 entries opens in Type mode automatically; long tag uses identicon.
        let mut many_src =
            mk_file_item(10, "/tmp", "very_long_source_name.png");
        for (ty, val) in [
            ("project", "very_long_architecture_milestone_2026"),
            ("project", "nova"),
            ("project", "zephyr"),
            ("status", "review"),
            ("status", "draft"),
            ("area", "frontend"),
            ("area", "design"),
            ("kind", "diagram"),
            ("kind", "spec"),
            ("phase", "alpha"),
            ("phase", "beta"),
            ("owner", "team_a"),
            ("priority", "high"),
            ("channel", "ux"),
            ("sprint", "s12"),
            ("theme", "dark"),
        ] {
            many_src.tags.push(TypedTag::new(ty, val), TagOrigin::User);
        }
        let many_entries =
            collect_decal_entries(&[many_src], &[ItemId::Stored(20)]);
        assert!(many_entries.len() > 12);
        let many_form = build_decal_modal_form(
            &DecalSide::single_icon(
                "very_long_source_name.png",
                "image-x-generic-symbolic",
            ),
            &DecalSide::Stack {
                titles: vec!["sea.jpg".into(), "sky.jpg".into()],
            },
            &many_entries,
            &modal,
        );
        let many_stack = named(&many_form.root, "decal-buttons-stack")
            .downcast::<gtk::Stack>()
            .unwrap();
        assert_eq!(many_stack.visible_child_name().as_deref(), Some("type"));
        let has_identicon = descendants(many_form.root.upcast_ref())
            .into_iter()
            .any(|w| w.has_css_class("label-identicon"));
        assert!(has_identicon, "long decal tag must use label identicon");
    });
}

#[test]
fn capture_decal_modal_png_renders_real_modal_card() {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use crate::app::Msg;
    use crate::ui::items::Items;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    type CaptureRes = Rc<RefCell<Option<Result<(i32, i32), String>>>>;
    type Geometry = Rc<RefCell<Option<(i32, i32)>>>;

    fn capture_modal_state(
        overlay: &gtk::Overlay,
        modal: &Modal,
        form_root: &gtk::Box,
        out_path: &Path,
        check: impl FnOnce(&gtk::Overlay) + 'static,
    ) {
        let captured: CaptureRes = Default::default();
        let captured_cap = captured.clone();
        let overlay_cap = overlay.clone();
        let out_cap = out_path.to_path_buf();
        let modal_cap = modal.clone();
        relm4::gtk::glib::timeout_add_local_once(
            Duration::from_millis(70),
            move || {
                check(&overlay_cap);
                *captured_cap.borrow_mut() =
                    Some(capture_widget_png(&overlay_cap, &out_cap));
                modal_cap.cancel();
            },
        );
        let answer = modal.ask_inline_actions(
            "タグのコピー",
            form_root,
            "コピー",
            "キャンセル",
            false,
            true,
        );
        assert!(answer.is_none());
        let (w, h) = captured
            .borrow_mut()
            .take()
            .expect("timeout must have captured widget")
            .unwrap();
        assert!(w >= 890 && h >= 710, "unexpected size {w}x{h}");
        let bytes = fs::read(out_path).unwrap();
        assert!(bytes.len() > 2048, "png too small: {}", bytes.len());
        assert!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "invalid PNG header"
        );
    }

    fn card_geometry(ov: &gtk::Overlay) -> (i32, i32) {
        let card = descendants(ov.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("modal-card"))
            .expect("modal-card must exist");
        let toggle = named(ov, "decal-mode-toggle");
        let y = toggle
            .compute_bounds(&card)
            .map(|b| b.y().round() as i32)
            .unwrap_or(-1);
        (card.height(), y)
    }

    crate::on_gtk_thread(|| {
        crate::ui::install_default_icon_theme();
        let _css = ScopedCss::load();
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
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let _win = crate::test_window(900, 720, &overlay);
        pump(Duration::from_millis(20));

        let mut src = mk_file_item(1, "/tmp", "cat.png");
        src.tags
            .push(TypedTag::new("project", "alpha"), TagOrigin::User);
        src.tags
            .push(TypedTag::new("project", "beta"), TagOrigin::User);
        src.tags
            .push(TypedTag::new("status", "todo"), TagOrigin::User);
        let dst = mk_file_item(2, "/tmp", "sea.jpg");
        let entries = collect_decal_entries(&[src.clone()], &[dst.id]);

        let dir = TempHome::new("decal-modal-png");
        let default_png = dir.join("01_default_tag.png");
        let from_side = DecalSide::Single {
            title: "cat.png".into(),
            icon: items.item_main_icon_widget(&src, 32),
            kind_icon: Some(
                crate::ui::identicon::item_card_tab_content(&src, 13).upcast(),
            ),
        };
        let to_side = DecalSide::Single {
            title: "sea.jpg".into(),
            icon: items.item_main_icon_widget(&dst, 32),
            kind_icon: Some(
                crate::ui::identicon::item_card_tab_content(&dst, 13).upcast(),
            ),
        };
        let form =
            build_decal_modal_form(&from_side, &to_side, &entries, &modal);
        let g_tag: Geometry = Default::default();
        let g_tag_cap = g_tag.clone();
        capture_modal_state(
            &overlay,
            &modal,
            &form.root,
            &default_png,
            move |ov| {
                g_tag_cap.replace(Some(card_geometry(ov)));
                let confirm = named(ov, "modal-confirm-btn")
                    .downcast::<gtk::Button>()
                    .unwrap();
                assert!(!confirm.has_css_class("suggested-action"));
                assert!(confirm.is_sensitive());
            },
        );

        let partial_png = dir.join("02_partial_type.png");
        named(&form.root, "decal-mode-toggle")
            .downcast::<gtk::ToggleButton>()
            .unwrap()
            .set_active(true);
        named(&form.root, "decal-type-query-entry")
            .downcast::<gtk::Entry>()
            .unwrap()
            .set_text("*: - project:alpha");
        let g_type: Geometry = Default::default();
        let g_type_cap = g_type.clone();
        capture_modal_state(
            &overlay,
            &modal,
            &form.root,
            &partial_png,
            move |ov| {
                g_type_cap.replace(Some(card_geometry(ov)));
                let proj = named(ov, "decal-type-btn-project");
                assert!(proj.has_css_class("decal-type-toggle-partial"));
            },
        );
        assert_eq!(g_tag.borrow().unwrap(), g_type.borrow().unwrap());

        let mut many_src =
            mk_file_item(10, "/tmp", "very_long_source_name.png");
        for (ty, val) in [
            ("project", "very_long_architecture_milestone_2026"),
            ("project", "nova"),
            ("project", "zephyr"),
            ("status", "review"),
            ("status", "draft"),
            ("area", "frontend"),
            ("area", "design"),
            ("kind", "diagram"),
            ("kind", "spec"),
            ("phase", "alpha"),
            ("phase", "beta"),
            ("owner", "team_a"),
            ("priority", "high"),
            ("channel", "ux"),
            ("sprint", "s12"),
            ("theme", "dark"),
        ] {
            many_src.tags.push(TypedTag::new(ty, val), TagOrigin::User);
        }
        let many_dst = mk_file_item(20, "/tmp", "another_long_target_name.jpg");
        let many_entries =
            collect_decal_entries(&[many_src.clone()], &[many_dst.id]);
        let many_form = build_decal_modal_form(
            &DecalSide::Single {
                title: "very_long_source_name.png".into(),
                icon: items.item_main_icon_widget(&many_src, 32),
                kind_icon: Some(
                    crate::ui::identicon::item_card_tab_content(&many_src, 13)
                        .upcast(),
                ),
            },
            &DecalSide::Single {
                title: "another_long_target_name.jpg".into(),
                icon: items.item_main_icon_widget(&many_dst, 32),
                kind_icon: Some(
                    crate::ui::identicon::item_card_tab_content(&many_dst, 13)
                        .upcast(),
                ),
            },
            &many_entries,
            &modal,
        );
        named(&many_form.root, "decal-mode-toggle")
            .downcast::<gtk::ToggleButton>()
            .unwrap()
            .set_active(false);
        let many_png = dir.join("03_many_tag_identicon.png");
        capture_modal_state(
            &overlay,
            &modal,
            &many_form.root,
            &many_png,
            |ov| {
                let has_identicon = descendants(ov.upcast_ref())
                    .into_iter()
                    .any(|w| w.has_css_class("label-identicon"));
                assert!(has_identicon);
            },
        );

        let mut s2 = mk_file_item(31, "/tmp", "dog.png");
        let mut s3 = mk_file_item(32, "/tmp", "bird.png");
        s2.tags
            .push(TypedTag::new("status", "todo"), TagOrigin::User);
        s3.tags
            .push(TypedTag::new("project", "alpha"), TagOrigin::User);
        let stack_entries =
            collect_decal_entries(&[src, s2, s3], &[ItemId::Stored(99)]);
        let stack_form = build_decal_modal_form(
            &DecalSide::Stack {
                titles: vec![
                    "cat.png".into(),
                    "dog.png".into(),
                    "bird.png".into(),
                ],
            },
            &DecalSide::Stack {
                titles: vec![
                    "sea.jpg".into(),
                    "sky.jpg".into(),
                    "hill.jpg".into(),
                    "lake.jpg".into(),
                ],
            },
            &stack_entries,
            &modal,
        );
        let stack_png = dir.join("04_stack_to_stack_tag.png");
        capture_modal_state(
            &overlay,
            &modal,
            &stack_form.root,
            &stack_png,
            |ov| {
                let badges: Vec<_> = descendants(ov.upcast_ref())
                    .into_iter()
                    .filter(|w| w.widget_name() == "stack-count-badge")
                    .filter_map(|w| w.downcast::<gtk::Label>().ok())
                    .map(|l| l.text().to_string())
                    .collect();
                assert_eq!(badges, vec!["3", "4"]);
            },
        );

        let name_src = mk_file_item(40, "/tmp", "note.txt");
        let name_dst = mk_file_item(41, "/tmp", "target.txt");
        let name_entries = vec![DecalEntry {
            kind: DecalEntryKind::Name(TypedTag::new(SType::Name, "note.txt")),
            display: "name:note.txt (明示指定時のみ)".into(),
            explicit_only: true,
            is_special: true,
        }];
        let name_form = build_decal_modal_form(
            &DecalSide::Single {
                title: "note.txt".into(),
                icon: items.item_main_icon_widget(&name_src, 32),
                kind_icon: Some(
                    crate::ui::identicon::item_card_tab_content(&name_src, 13)
                        .upcast(),
                ),
            },
            &DecalSide::Single {
                title: "target.txt".into(),
                icon: items.item_main_icon_widget(&name_dst, 32),
                kind_icon: Some(
                    crate::ui::identicon::item_card_tab_content(&name_dst, 13)
                        .upcast(),
                ),
            },
            &name_entries,
            &modal,
        );
        let name_png = dir.join("05_name_only.png");
        capture_modal_state(
            &overlay,
            &modal,
            &name_form.root,
            &name_png,
            |ov| {
                assert!(!named(ov, "decal-select-all").is_sensitive());
                assert!(!named(ov, "modal-confirm-btn").is_sensitive());
                let err = named(ov, "decal-query-error")
                    .downcast::<gtk::Label>()
                    .unwrap();
                assert!(!err.text().is_empty());
            },
        );

        if let Some(dst) =
            std::env::var_os("SELECTOR_CAPTURE_OUT").filter(|v| !v.is_empty())
        {
            if let Some(parent) = Path::new(&dst).parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::copy(&default_png, dst).unwrap();
        }
        if let Some(dst_dir) =
            std::env::var_os("SELECTOR_CAPTURE_DIR").filter(|v| !v.is_empty())
        {
            let dst_dir = Path::new(&dst_dir);
            fs::create_dir_all(dst_dir).unwrap();
            for name in [
                "01_default_tag.png",
                "02_partial_type.png",
                "03_many_tag_identicon.png",
                "04_stack_to_stack_tag.png",
                "05_name_only.png",
            ] {
                fs::copy(dir.join(name), dst_dir.join(name)).unwrap();
            }
        }
    });
}

#[test]
fn dir_drop_modal_switches_cards_back_move_copy_and_inherit_toggle() {
    use std::path::PathBuf;

    use crate::model::dir_drop::analyze_dir_drop;
    use crate::ui::decal_dialog::{build_dir_drop_modal_form, DirDropChoice};
    use crate::ui::overlay::Modal;

    crate::on_gtk_thread(|| {
        crate::ui::install_default_icon_theme();
        let _css = ScopedCss::load();
        let overlay = gtk::Overlay::new();
        let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
        overlay.set_child(Some(&base));
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let _win = crate::test_window(900, 720, &overlay);

        let mut src = mk_file_item(1, "/tmp/src", "photo.png");
        src.tags
            .push(TypedTag::new("project", "alpha"), TagOrigin::User);
        src.tags
            .push(TypedTag::new("status", "todo"), TagOrigin::User);
        let mut dst = mk_file_item(2, "/tmp", "dest");
        dst.tags
            .push(TypedTag::new(SType::IsDir, "true"), TagOrigin::File);
        let analysis =
            analyze_dir_drop(&[src.clone()], &[dst.clone()]).expect("dir drop");
        let entries = collect_decal_entries(&[src.clone()], &[dst.id]);

        let form = build_dir_drop_modal_form(
            || {
                (
                    DecalSide::single_with_kind(
                        "photo.png",
                        "text-x-generic-symbolic",
                        crate::ui::identicon::item_card_tab_content(&src, 13)
                            .upcast(),
                    ),
                    DecalSide::single_with_kind(
                        "dest",
                        "folder-symbolic",
                        crate::ui::identicon::item_card_tab_content(&dst, 13)
                            .upcast(),
                    ),
                )
            },
            &analysis,
            &entries,
            &modal,
        );
        let stack = named(&form.root, "dir-drop-stack")
            .downcast::<gtk::Stack>()
            .unwrap();
        let choose_page = stack
            .child_by_name("choose")
            .expect("choose page")
            .downcast::<gtk::Widget>()
            .unwrap();
        let file_page = stack
            .child_by_name("file")
            .expect("file page")
            .downcast::<gtk::Widget>()
            .unwrap();
        let modal_card = descendants(overlay.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("modal-card"))
            .expect("modal-card");

        assert_eq!(stack.visible_child_name().as_deref(), Some("choose"));
        assert!(modal_card.has_css_class("modal-card-bare"));
        assert!(form.resolve_choice().unwrap().is_none());

        // No outer cancel button directly in the choose page.
        assert!(!choose_page
            .first_child()
            .and_then(|c| c.next_sibling())
            .is_some());

        let left_decal = named(&choose_page, "dir-drop-choose-decal")
            .downcast::<gtk::Button>()
            .unwrap();
        let right_file = named(&choose_page, "dir-drop-choose-file")
            .downcast::<gtk::Button>()
            .unwrap();

        let cap_dir =
            std::env::var_os("SELECTOR_CAPTURE_DIR").filter(|v| !v.is_empty());
        let (ov_c, m_c, ld_c, rf_c, st_c, fp_c, mc_c, f_c, cap_c) = (
            overlay.clone(),
            modal.clone(),
            left_decal.clone(),
            right_file.clone(),
            stack.clone(),
            file_page.clone(),
            modal_card.clone(),
            form.root.clone(),
            cap_dir.clone(),
        );
        let checked = std::rc::Rc::new(std::cell::Cell::new(false));
        let checked_cb = checked.clone();
        gtk::glib::timeout_add_local_once(
            Duration::from_millis(80),
            move || {
                let lb = ld_c.compute_bounds(&ov_c).unwrap();
                let rb = rf_c.compute_bounds(&ov_c).unwrap();
                assert!(
                    lb.x() < rb.x(),
                    "decal card ({}) must be left of file card ({})",
                    lb.x(),
                    rb.x()
                );
                let l_mini = named(&ld_c, "decal-direction-cards");
                let r_mini = named(&rf_c, "decal-direction-cards");
                let lm_b = l_mini.compute_bounds(&ov_c).unwrap();
                let rm_b = r_mini.compute_bounds(&ov_c).unwrap();
                assert!(
                    (lm_b.y() - rm_b.y()).abs() <= 1.5,
                    "mini-card row Y mismatch: decal={} vs file={}",
                    lm_b.y(),
                    rm_b.y()
                );
                let kind_tabs = descendants(ld_c.upcast_ref())
                    .into_iter()
                    .filter(|w| w.widget_name() == "decal-mini-kind-tab")
                    .count();
                assert_eq!(kind_tabs, 2);
                let file_tabs = descendants(rf_c.upcast_ref())
                    .into_iter()
                    .filter(|w| w.widget_name() == "decal-mini-kind-tab")
                    .count();
                assert_eq!(file_tabs, 2);
                if let Some(dir) = &cap_c {
                    let dir = std::path::Path::new(dir);
                    fs::create_dir_all(dir).unwrap();
                    let _ = capture_widget_png(&ov_c, &dir.join("choose.png"))
                        .unwrap();
                }

                // Enter File page -> bare mode turns off -> default Move -> Copy
                // -> toggle off inherit_tags -> Back turns bare mode back on.
                rf_c.emit_clicked();
                assert_eq!(st_c.visible_child_name().as_deref(), Some("file"));
                assert!(!mc_c.has_css_class("modal-card-bare"));

                let inherit = named(&fp_c, "dir-drop-inherit-tags")
                    .downcast::<gtk::CheckButton>()
                    .unwrap();
                assert!(inherit.is_active());
                assert!(!inherit.is_sensitive());

                named(&fp_c, "dir-drop-op-copy")
                    .downcast::<gtk::ToggleButton>()
                    .unwrap()
                    .set_active(true);
                assert!(inherit.is_sensitive());
                inherit.set_active(false);

                if let Some(dir) = &cap_c {
                    let dir = std::path::Path::new(dir);
                    pump(Duration::from_millis(40));
                    let _ = capture_widget_png(&ov_c, &dir.join("file.png"))
                        .unwrap();
                }

                named(&fp_c, "dir-drop-file-back-btn")
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
                assert_eq!(
                    st_c.visible_child_name().as_deref(),
                    Some("choose")
                );
                assert!(mc_c.has_css_class("modal-card-bare"));

                // Enter Decal page -> bare mode turns off -> Back restores bare.
                ld_c.emit_clicked();
                assert_eq!(st_c.visible_child_name().as_deref(), Some("decal"));
                assert!(!mc_c.has_css_class("modal-card-bare"));
                named(&f_c, "dir-drop-decal-back-btn")
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
                assert_eq!(
                    st_c.visible_child_name().as_deref(),
                    Some("choose")
                );
                assert!(mc_c.has_css_class("modal-card-bare"));

                checked_cb.set(true);
                m_c.cancel();
            },
        );
        let ans = modal.run_custom_card(&form.root, true, None::<&gtk::Widget>);
        assert!(ans.is_none());
        assert!(checked.get());
        assert!(!modal_card.has_css_class("modal-card-bare"));
        assert_eq!(analysis.dest_dir, PathBuf::from("/tmp/dest"));

        // Verify resolve_choice transitions synchronously.
        right_file.emit_clicked();
        assert_eq!(
            form.resolve_choice().unwrap(),
            Some(DirDropChoice::Copy {
                inherit_tags: false
            })
        );
        named(&file_page, "dir-drop-op-move")
            .downcast::<gtk::ToggleButton>()
            .unwrap()
            .set_active(true);
        assert_eq!(form.resolve_choice().unwrap(), Some(DirDropChoice::Move));
        named(&file_page, "dir-drop-file-back-btn")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        assert!(form.resolve_choice().unwrap().is_none());
        left_decal.emit_clicked();
        assert!(matches!(
            form.resolve_choice().unwrap(),
            Some(DirDropChoice::Decal(_))
        ));
    });
}

#[test]
fn dir_drop_disabled_move_and_empty_decal_show_click_hints_without_resize() {
    use crate::model::dir_drop::analyze_dir_drop;
    use crate::ui::decal_dialog::{build_dir_drop_modal_form, DirDropChoice};
    use crate::ui::overlay::Modal;

    crate::on_gtk_thread(|| {
        crate::ui::install_default_icon_theme();
        let _css = ScopedCss::load();
        let overlay = gtk::Overlay::new();
        let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
        overlay.set_child(Some(&base));
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);
        let _win = crate::test_window(900, 720, &overlay);

        // File already inside /tmp/dest with no transferable tags.
        let src = mk_file_item(1, "/tmp/dest", "design.md");
        let mut dst = mk_file_item(2, "/tmp", "dest");
        dst.tags
            .push(TypedTag::new(SType::IsDir, "true"), TagOrigin::File);
        let analysis =
            analyze_dir_drop(&[src.clone()], &[dst.clone()]).expect("dir drop");
        assert!(!analysis.can_move());
        assert!(analysis.can_copy());
        let entries = Vec::new();

        let form = build_dir_drop_modal_form(
            || {
                (
                    DecalSide::single_icon(
                        "design.md",
                        "text-x-generic-symbolic",
                    ),
                    DecalSide::single_icon("dest", "folder-symbolic"),
                )
            },
            &analysis,
            &entries,
            &modal,
        );
        let stack = named(&form.root, "dir-drop-stack")
            .downcast::<gtk::Stack>()
            .unwrap();
        let choose_page = stack
            .child_by_name("choose")
            .unwrap()
            .downcast::<gtk::Widget>()
            .unwrap();
        let decal_card = named(&choose_page, "dir-drop-choose-decal")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(decal_card.has_css_class("dir-drop-card-disabled"));
        decal_card.emit_clicked();
        assert_eq!(stack.visible_child_name().as_deref(), Some("choose"));
        let empty_hint = named(&choose_page, "dir-drop-decal-empty-hint")
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(empty_hint.text(), "コピー可能なタグがありません");

        named(&choose_page, "dir-drop-choose-file")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        let file_page = stack
            .child_by_name("file")
            .unwrap()
            .downcast::<gtk::Widget>()
            .unwrap();
        let move_btn = named(&file_page, "dir-drop-op-move")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        let copy_btn = named(&file_page, "dir-drop-op-copy")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        let hint = named(&file_page, "dir-drop-file-hint")
            .downcast::<gtk::Label>()
            .unwrap();
        assert!(move_btn.has_css_class("dir-drop-op-disabled"));
        assert!(copy_btn.is_active());
        assert_eq!(hint.text(), "");

        let click = move_btn
            .observe_controllers()
            .into_iter()
            .filter_map(|o| o.ok().and_downcast::<gtk::GestureClick>())
            .find(|g| g.button() == gtk::gdk::BUTTON_PRIMARY)
            .expect("hint gesture on disabled move button");
        click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
        assert!(copy_btn.is_active());
        assert!(!move_btn.is_active());
        assert_eq!(hint.text(), "すでにこのフォルダ内にあります");
        assert_eq!(
            form.resolve_choice().unwrap(),
            Some(DirDropChoice::Copy { inherit_tags: true })
        );

        let inherit = named(&file_page, "dir-drop-inherit-tags")
            .downcast::<gtk::CheckButton>()
            .unwrap();
        inherit.set_active(false);
        assert_eq!(hint.text(), "");
    });
}

#[test]
fn dir_drop_move_and_copy_execute_on_real_temp_db() {
    use ttfm::config::ConfirmMode;
    use ttfm::edit::{QueryType, WriteOptions};

    use crate::model::dir_drop::{
        analyze_dir_drop, build_copy_new_target, build_parentdir_edit,
        copy_type_query, item_copy_filename,
    };

    let dir = TempHome::new("dir-drop-real-db");
    let src_dir = dir.join("src");
    let dst_dir = dir.join("dest");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();
    let f_move = src_dir.join("move_me.txt");
    let f_copy_inh = src_dir.join("copy_inh.txt");
    let f_copy_raw = src_dir.join("copy_raw.txt");
    fs::write(&f_move, "move").unwrap();
    fs::write(&f_copy_inh, "inh").unwrap();
    fs::write(&f_copy_raw, "raw").unwrap();

    let db = Db::with_samples().unwrap();
    db.register(&[
        src_dir.clone(),
        dst_dir.clone(),
        f_move.clone(),
        f_copy_inh.clone(),
        f_copy_raw.clone(),
    ])
    .unwrap();
    let mut yes = AlwaysConfirm;
    let opts = || WriteOptions::interactive().on_confirm(ConfirmMode::Never);

    let dest_item = db
        .items(&format!("path:\"{}\"", dst_dir.display()))
        .unwrap()
        .pop()
        .unwrap();
    let move_item = db
        .items(&format!("path:\"{}\"", f_move.display()))
        .unwrap()
        .pop()
        .unwrap();
    let copy_inh_item = db
        .items(&format!("path:\"{}\"", f_copy_inh.display()))
        .unwrap()
        .pop()
        .unwrap();
    let copy_raw_item = db
        .items(&format!("path:\"{}\"", f_copy_raw.display()))
        .unwrap()
        .pop()
        .unwrap();

    db.edit_with_options(
        &format!(
            "item_id:{} | item_id:{}",
            copy_inh_item.id, copy_raw_item.id
        ),
        Some("project:alpha"),
        QueryType::Tag,
        opts(),
        &mut yes,
    )
    .unwrap();
    let copy_inh_item = db
        .items(&format!("item_id:{}", copy_inh_item.id))
        .unwrap()
        .pop()
        .unwrap();
    let copy_raw_item = db
        .items(&format!("item_id:{}", copy_raw_item.id))
        .unwrap()
        .pop()
        .unwrap();

    // Move via parentdir:
    let analysis =
        analyze_dir_drop(&[move_item], &[dest_item.clone()]).unwrap();
    assert!(analysis.can_move());
    db.edit_with_options(
        &format!("item_id:{}", analysis.move_relocate_ids[0]),
        Some(&build_parentdir_edit(&analysis.dest_dir)),
        QueryType::Tag,
        opts(),
        &mut yes,
    )
    .unwrap();
    assert!(!f_move.exists());
    assert!(dst_dir.join("move_me.txt").exists());

    // Copy with inherit_tags = true (*:)
    let inh_name = item_copy_filename(&copy_inh_item).unwrap();
    let inh_to = build_copy_new_target(&dst_dir, &inh_name);
    db.decal_with_options(
        &format!("item_id:{}", copy_inh_item.id),
        copy_type_query(true),
        &inh_to,
        opts(),
        &mut yes,
    )
    .unwrap();
    assert!(f_copy_inh.exists());
    assert!(dst_dir.join("copy_inh.txt").exists());
    let cloned_inh = db
        .items(&format!(
            "path:\"{}\"",
            dst_dir.join("copy_inh.txt").display()
        ))
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(
        cloned_inh.get_tag_value("project").as_deref(),
        Some("alpha")
    );

    // Copy with inherit_tags = false (path: | itemfile:)
    let raw_name = item_copy_filename(&copy_raw_item).unwrap();
    let raw_to = build_copy_new_target(&dst_dir, &raw_name);
    db.decal_with_options(
        &format!("item_id:{}", copy_raw_item.id),
        copy_type_query(false),
        &raw_to,
        opts(),
        &mut yes,
    )
    .unwrap();
    assert!(f_copy_raw.exists());
    assert!(dst_dir.join("copy_raw.txt").exists());
    let cloned_raw = db
        .items(&format!(
            "path:\"{}\"",
            dst_dir.join("copy_raw.txt").display()
        ))
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(cloned_raw.get_tag_value("project"), None);
}

#[test]
fn stage_item_chip_exposes_item_drop_target_class_and_drop_controller() {
    use std::rc::Rc;

    use crate::app::Msg;
    use crate::model::stage::{StageShelf, Staged};
    use crate::ui::overlay::Panel;
    use crate::ui::side::Side;
    use crate::ui::Ctx;

    crate::on_gtk_thread(|| {
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db: db.clone(),
            panel: Panel::new(&overlay),
        };
        let side = Side::new(&ctx);
        let cat = db.items("name:cat.png").unwrap()[0].clone();
        let sea = db.items("name:sea.jpg").unwrap()[0].clone();
        let mut shelf = StageShelf::default();
        shelf.push_explicit(Staged::Items(vec![
            (cat.id, "cat.png".into()),
            (sea.id, "sea.jpg".into()),
        ]));
        side.show_stage(&shelf, false);

        let chips: Vec<_> = descendants(side.stage.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("stage-item-drop-target"))
            .collect();
        assert_eq!(chips.len(), 1);
        let ctrls = chips[0].observe_controllers();
        let has_drop = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .any(|o| o.is::<gtk::DropTarget>());
        assert!(has_drop);
    });
}
