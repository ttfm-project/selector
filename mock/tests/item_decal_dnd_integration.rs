use std::fs;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin as TagOrigin, TagType, TypedTag};

use super::helpers::{
    capture_widget_png, descendants, named, pump_once, AlwaysConfirm, ScopedCss,
};
use crate::domain::db::Db;
use crate::domain::dnd::{
    can_accept_drop, resolve_drop, AttachTarget, DefDragItem, DropAction,
    DropItemTarget, Origin, Payload, Zone,
};
use crate::domain::tags::parse_tag;
use crate::kit::overlay::Modal;
use crate::operations::decal::{collect_decal_entries, DecalEntryKind};
use crate::operations::decal_dialog::{build_decal_modal_form, DecalSide};
use crate::query_bar::QueryFunc;
use crate::test_support::TempHome;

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
        pump_once();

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
        pump_once();
        assert_eq!(form.effective_query().unwrap(), "*: - project:alpha");
        assert_eq!(count_lbl.text().as_str(), "3 / 5");

        // Switch to Type mode -> project: (1/2) partial, filelink:, name:.
        mode_toggle.set_active(true);
        pump_once();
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
        pump_once();
        assert_eq!(form.effective_query().unwrap(), "status:");
        assert_eq!(count_lbl.text().as_str(), "1 / 5");

        // Selecting a single tag uses shorter direct form.
        query_entry.set_text("project:alpha");
        pump_once();
        assert_eq!(form.effective_query().unwrap(), "project:alpha");
        assert!(proj_btn.has_css_class("decal-type-toggle-partial"));

        // Invalid syntax disables primary CTA and shows red error text.
        query_entry.set_text("*: - (");
        pump_once();
        assert!(!form.is_submittable());
        assert!(!query_err.text().is_empty());
        assert!(query_entry.has_css_class("decal-query-entry-error"));

        // Clear deselects everything, keeping reserved error label visible.
        deselect_all.emit_clicked();
        pump_once();
        assert_eq!(count_lbl.text().as_str(), "0 / 5");
        assert_eq!(query_entry.text().as_str(), "");
        assert!(!form.is_submittable());
        assert!(query_err.is_visible());
        assert!(!query_err.text().is_empty());

        // All selects "*:" scope and leaves explicit-only name: unchecked.
        select_all.emit_clicked();
        pump_once();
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
fn dir_drop_modal_switches_cards_back_move_copy_and_inherit_toggle() {
    use std::path::PathBuf;

    use crate::kit::overlay::Modal;
    use crate::operations::decal_dialog::{
        build_dir_drop_modal_form, DirDropChoice,
    };
    use crate::operations::dir_drop::analyze_dir_drop;

    crate::on_gtk_thread(|| {
        crate::kit::install_default_icon_theme();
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

        let env = crate::operations::path_card::MockPathEnv::new(
            &["/tmp/src/photo.png"],
            &["/", "/tmp", "/tmp/src", "/tmp/dest"],
            &[],
            &[],
            &["/", "/tmp/"],
        );
        let path_req = crate::operations::path_card::PathCardRequest {
            op: crate::operations::path_card::OpKind::Move,
            show_back: true,
            initial_focus: crate::operations::path_card::InitialFocus::Confirm,
            sources: crate::operations::path_card::source_items_from_items(
                &[src.clone()],
                Some(&analysis.dest_dir),
            ),
            dest_dir: Some(analysis.dest_dir.clone()),
            relocate_tags: Vec::new(),
            skipped_non_file: analysis.skipped_non_file_count,
            env,
            on_refresh: None,
        };
        let form = build_dir_drop_modal_form(
            || {
                (
                    DecalSide::single_with_kind(
                        "photo.png",
                        "text-x-generic-symbolic",
                        crate::kit::identicon::item_card_tab_content(&src, 13)
                            .upcast(),
                    ),
                    DecalSide::single_with_kind(
                        "dest",
                        "folder-symbolic",
                        crate::kit::identicon::item_card_tab_content(&dst, 13)
                            .upcast(),
                    ),
                )
            },
            &analysis,
            &entries,
            path_req,
            (None, None),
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

                let inherit = named(&fp_c, "path-card-inherit-btn")
                    .downcast::<gtk::Button>()
                    .unwrap();
                assert!(!inherit.is_visible());

                named(&fp_c, "path-card-op-copy")
                    .downcast::<gtk::ToggleButton>()
                    .unwrap()
                    .set_active(true);
                assert!(inherit.is_visible());
                inherit.emit_clicked();

                if let Some(dir) = &cap_c {
                    let dir = std::path::Path::new(dir);
                    pump_once();
                    let _ = capture_widget_png(&ov_c, &dir.join("file.png"))
                        .unwrap();
                }

                named(&fp_c, "path-card-back-btn")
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
        match form.resolve_choice().unwrap() {
            Some(DirDropChoice::Path(plan)) => {
                assert_eq!(plan.op, crate::operations::path_card::OpKind::Copy);
                assert!(!plan.inherit_tags);
                assert_eq!(
                    plan.items[0].to,
                    PathBuf::from("/tmp/dest/photo.png")
                );
            }
            other => panic!("expected Path copy plan, got {other:?}"),
        }
        named(&file_page, "path-card-op-move")
            .downcast::<gtk::ToggleButton>()
            .unwrap()
            .set_active(true);
        match form.resolve_choice().unwrap() {
            Some(DirDropChoice::Path(plan)) => {
                assert_eq!(plan.op, crate::operations::path_card::OpKind::Move);
            }
            other => panic!("expected Path move plan, got {other:?}"),
        }
        named(&file_page, "path-card-back-btn")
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
    use crate::kit::overlay::Modal;
    use crate::operations::decal_dialog::build_dir_drop_modal_form;
    use crate::operations::dir_drop::analyze_dir_drop;

    crate::on_gtk_thread(|| {
        crate::kit::install_default_icon_theme();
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

        let env = crate::operations::path_card::MockPathEnv::new(
            &["/tmp/dest/design.md"],
            &["/", "/tmp", "/tmp/dest"],
            &[],
            &[],
            &["/", "/tmp/"],
        );
        let path_req = crate::operations::path_card::PathCardRequest {
            op: crate::operations::path_card::OpKind::Copy,
            show_back: true,
            initial_focus: crate::operations::path_card::InitialFocus::Confirm,
            sources: crate::operations::path_card::source_items_from_items(
                &[src.clone()],
                Some(&analysis.dest_dir),
            ),
            dest_dir: Some(analysis.dest_dir.clone()),
            relocate_tags: Vec::new(),
            skipped_non_file: analysis.skipped_non_file_count,
            env,
            on_refresh: None,
        };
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
            path_req,
            (None, None),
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
        let decal_col = decal_card.parent().unwrap();
        assert!(decal_col.has_css_class("dir-drop-choice-disabled"));
        decal_card.emit_clicked();
        assert_eq!(stack.visible_child_name().as_deref(), Some("choose"));
        let empty_hint = named(&choose_page, "dir-drop-decal-empty-hint")
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(empty_hint.text(), "複写可能なタグがありません");

        let file_card = named(&choose_page, "dir-drop-choose-file")
            .downcast::<gtk::Button>()
            .unwrap();
        let file_col = file_card.parent().unwrap();
        assert!(!file_col.has_css_class("dir-drop-choice-disabled"));
        let file_heading = file_col.first_child().unwrap();
        assert!(file_heading.has_css_class("dir-drop-outer-title"));
        let title_click = file_heading
            .observe_controllers()
            .into_iter()
            .filter_map(|o| o.ok().and_downcast::<gtk::GestureClick>())
            .find(|g| g.button() == gtk::gdk::BUTTON_PRIMARY)
            .expect("primary click gesture on dir-drop outer title");
        title_click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
        assert_eq!(stack.visible_child_name().as_deref(), Some("file"));
        let file_page = stack
            .child_by_name("file")
            .unwrap()
            .downcast::<gtk::Widget>()
            .unwrap();
        let copy_btn = named(&file_page, "path-card-op-copy")
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        assert!(copy_btn.is_active());
        assert!(form.path_form().resolve_plan().is_none());

        let inherit = named(&file_page, "path-card-inherit-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(inherit.is_visible());
        inherit.emit_clicked();
        // Same destination with existing file still blocks until resolved.
        assert!(form.resolve_choice().unwrap().is_none());
    });
}

#[test]
fn dir_drop_move_and_copy_execute_on_real_temp_db() {
    use ttfm::config::ConfirmMode;
    use ttfm::edit::{QueryType, WriteOptions};

    use crate::operations::dir_drop::{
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
    use crate::app::Msg;
    use crate::kit::overlay::Panel;
    use crate::kit::UiShell;
    use crate::stage::{StageShelf, Staged};

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let stage = crate::stage::StagePane::new(&shell);
        let cat = db.items("name:cat.png").unwrap()[0].clone();
        let sea = db.items("name:sea.jpg").unwrap()[0].clone();
        let mut shelf = StageShelf::default();
        shelf.push_explicit(Staged::Items(vec![
            crate::stage::StagedItem::new(cat.id, "cat.png".into(), false),
            crate::stage::StagedItem::new(sea.id, "sea.jpg".into(), false),
        ]));
        stage.show(&shelf);

        let chips: Vec<_> = descendants(stage.root.upcast_ref())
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

#[test]
fn path_card_form_and_exec_end_to_end_on_real_temp_db() {
    use crate::operations::path_card::{
        build_path_card_form, execute_path_card_plan, is_relocate_tag,
        relocate_initial_focus, source_items_from_items, InitialFocus, OpKind,
        PathCardRequest, RealPathEnv,
    };

    let dir = TempHome::new("path-card-e2e-integration");
    let src_dir = dir.join("src");
    let dst_dir = dir.join("dst");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&dst_dir).unwrap();
    let f_cat = src_dir.join("cat.png");
    let f_note = src_dir.join("note.md");
    let f_existing_note = dst_dir.join("note.md");
    fs::write(&f_cat, "cat-bytes").unwrap();
    fs::write(&f_note, "note-new").unwrap();
    fs::write(&f_existing_note, "note-old").unwrap();

    let db = Db::with_samples().unwrap();
    db.register(&[
        src_dir.clone(),
        dst_dir.clone(),
        f_cat.clone(),
        f_note.clone(),
        f_existing_note.clone(),
    ])
    .unwrap();
    let cat_item = db
        .items(&format!("path:\"{}\"", f_cat.display()))
        .unwrap()
        .pop()
        .unwrap();
    let note_item = db
        .items(&format!("path:\"{}\"", f_note.display()))
        .unwrap()
        .pop()
        .unwrap();

    assert!(is_relocate_tag(&TagType::Base(SType::Extension)));
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Extension)),
        InitialFocus::Ext
    );
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Parentdir)),
        InitialFocus::Dir
    );
    assert_eq!(
        relocate_initial_focus(&TagType::Base(SType::Filename)),
        InitialFocus::Stem
    );

    crate::on_gtk_thread(move || {
        let db = std::rc::Rc::new(db);
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = Modal::new(&overlay, &header);

        let items = vec![cat_item, note_item];
        let env = RealPathEnv::from_db(&db, &items, Some(&dst_dir));
        let req = PathCardRequest {
            op: OpKind::Move,
            show_back: false,
            initial_focus: InitialFocus::Dir,
            sources: source_items_from_items(&items, Some(&dst_dir)),
            dest_dir: Some(dst_dir.clone()),
            relocate_tags: Vec::new(),
            skipped_non_file: 0,
            env,
            on_refresh: None,
        };
        let form = build_path_card_form(req, None, None, &modal);
        assert_eq!(
            form.initial_focus_widget().widget_name(),
            "path-card-dir-entry"
        );

        // Multi Exists defaults to Rename -> note_1.md without clobbering.
        let plan = form
            .resolve_plan()
            .expect("rename plan should be executable");
        assert_eq!(plan.items.len(), 2);
        let executed = execute_path_card_plan(&db, &modal, &plan).unwrap();
        assert!(executed > 0);
        assert!(dst_dir.join("cat.png").exists());
        assert!(dst_dir.join("note_1.md").exists());
        assert_eq!(fs::read_to_string(&f_existing_note).unwrap(), "note-old");
        assert_eq!(
            fs::read_to_string(dst_dir.join("note_1.md")).unwrap(),
            "note-new"
        );
    });
}
