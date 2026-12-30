use super::*;

#[test]
fn system_expander_arrow_is_clickable_and_body_gap_starts_rubberband() {
    crate::on_gtk_thread(run_system_expander_arrow_and_rubberband);
}

fn run_system_expander_arrow_and_rubberband() {
    let css = gtk::CssProvider::new();
    css.load_from_string(MOCK_CSS);
    let display = gdk::Display::default();
    if let Some(display) = display.as_ref() {
        gtk::style_context_add_provider_for_display(
            display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    center.set_hexpand(true);
    let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    paned.set_position(620);
    paned.set_resize_end_child(false);
    paned.set_shrink_end_child(false);
    paned.set_start_child(Some(&center));
    paned.set_end_child(Some(&side.inspector));
    overlay.set_child(Some(&paned));
    let _win = crate::test_window(960, 620, &overlay);

    side.show_tags_tab();
    side.show_inspector(0, Vec::new(), 1);
    pump_layout();

    // 1. System expander is abolished; no "system-tags-expander" exists.
    assert!(descendants(side.inspector.upcast_ref())
        .into_iter()
        .all(|w| w.widget_name() != "system-tags-expander"));

    // 2. Unified Tags flow lets gap drag select tags.
    pump_layout();

    let tags_flow = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.has_css_class("chip-wrap") && w.is_visible())
        .last()
        .expect("tags WrapBox must exist");
    let sys_chips: Vec<gtk::Widget> = descendants(&tags_flow)
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .take(2)
        .collect();
    assert!(sys_chips.len() >= 2, "need >= 2 tag chips");

    let tags_scroll = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
        .find(|sc| tags_flow.is_ancestor(sc.upcast_ref::<gtk::Widget>()))
        .expect("tags ScrolledWindow must contain tags flow");
    let sc_w = tags_scroll.upcast_ref::<gtk::Widget>();

    let flow_pt = tags_flow
        .compute_point(sc_w, &gtk::graphene::Point::zero())
        .unwrap();
    let vadj = tags_scroll.vadjustment();
    if flow_pt.y() + (tags_flow.height() as f32) > sc_w.height() as f32 {
        let target = (vadj.value() + f64::from(flow_pt.y()) - 40.0)
            .clamp(vadj.lower(), (vadj.upper() - vadj.page_size()).max(0.0));
        vadj.set_value(target);
        pump_layout();
    }

    let b0 = sys_chips[0].compute_bounds(sc_w).unwrap();
    let b1 = sys_chips[1].compute_bounds(sc_w).unwrap();
    let flow_b = tags_flow.compute_bounds(sc_w).unwrap();
    let gap_x = (flow_b.x() + flow_b.width() - 2.0) as f64;
    let gap_y = (flow_b.y() + flow_b.height() + 3.0) as f64;
    let end_x = (b0.x().min(b1.x()) + 2.0) as f64;
    let end_y = (b0.y().min(b1.y()) + 2.0) as f64;

    let ctrls = tags_scroll.observe_controllers();
    let drag = (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .find_map(|obj| obj.downcast::<gtk::GestureDrag>().ok())
        .expect("tags_scroll must have GestureDrag");

    drain(&seen);
    drag.emit_by_name::<()>("drag-begin", &[&gap_x, &gap_y]);
    drag.emit_by_name::<()>(
        "drag-update",
        &[&(end_x - gap_x), &(end_y - gap_y)],
    );
    drag.emit_by_name::<()>("drag-end", &[&0.0_f64, &0.0_f64]);
    pump_once();

    assert!(sys_chips[0].has_css_class("tag-chip-selected"));
    assert!(sys_chips[1].has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t.len() >= 2
        )),
        "expected ReplaceQueryTags with >=2 system tags: {msgs:?}"
    );

    if let Some(display) = display.as_ref() {
        gtk::style_context_remove_provider_for_display(display, &css);
    }
}

#[test]
fn selected_frames_and_system_default_expanded_and_collapsible() {
    crate::on_gtk_thread(run_selected_frames_and_system_collapse);
}

fn run_selected_frames_and_system_collapse() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.show_inspector(0, Vec::new(), 1);
    pump_layout();

    // 1. System section is abolished; grouped box starts visible with frames.
    assert!(descendants(side.inspector.upcast_ref())
        .into_iter()
        .all(|w| w.widget_name() != "system-tags-expander"));
    let grouped_frames = named_widget(&side.inspector, "side-grouped-frames");
    assert!(grouped_frames.is_mapped());
    let group_chips: Vec<_> = descendants(&grouped_frames)
        .into_iter()
        .filter(|w| w.has_css_class("tag-chip"))
        .collect();
    assert!(!group_chips.is_empty(), "grouped chips must load on start");
    assert!(group_chips[0].is_mapped());

    // 2. Focus mode shows expanded selected-tags expander with counts.
    let album = parse_tag("album:holiday").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let kind = parse_tag("item_kind:file").unwrap();
    let attached = vec![(album, 1), (todo, 1), (kind, 1)];
    side.set_focused(true);
    side.show_inspector(1, attached.clone(), 1);
    pump_layout();

    let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
    let tags_exp = named_widget(&tags_frame, "selected-tags-expander")
        .downcast::<gtk::Expander>()
        .expect("selected tags expander must exist");
    assert!(tags_exp.is_expanded());
    let tags_lbl = named_widget(&tags_frame, "selected-tags-heading")
        .downcast::<gtk::Label>()
        .expect("selected tags heading must exist")
        .text();
    assert_eq!(tags_lbl, "対象 1 件");

    // 3. Collapsing unmaps attached chips, keeps #side-add-attach mapped.
    tags_exp.set_expanded(false);
    pump_layout();
    let exp_body = tags_exp.child().unwrap();
    let attached_todo = descendants(&exp_body)
        .into_iter()
        .find(|w| {
            has_chip_text(w, "status:todo") && w.has_css_class("tag-chip")
        })
        .expect("attached status:todo chip must exist");
    assert!(!attached_todo.is_mapped());

    let finder_entry = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.has_css_class("finder-entry"))
        .filter_map(|w| w.downcast::<gtk::Entry>().ok())
        .next()
        .expect("single finder-entry must exist");
    finder_entry.set_text("project:brandnew");
    side.show_inspector(1, attached.clone(), 1);
    pump_layout();
    let add_attach = named_widget(&tags_frame, "side-add-attach");
    assert!(add_attach.is_visible() && add_attach.is_mapped());
    assert!(add_attach.is_ancestor(&tags_frame));
    assert!(!add_attach.is_ancestor(&exp_body));

    // 4. Drag over visible tags skips collapsed attached chips.
    finder_entry.set_text("");
    side.show_inspector(1, attached.clone(), 1);
    pump_layout();
    let attached_todo = descendants(&exp_body)
        .into_iter()
        .find(|w| {
            has_chip_text(w, "status:todo") && w.has_css_class("tag-chip")
        })
        .expect("rebuilt attached status:todo chip must exist");
    assert!(!attached_todo.is_mapped());
    let lib_chip = find_tag_chip(&side.inspector, "project:selector");
    let tags_scroll = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
        .find(|sc| tags_exp.is_ancestor(sc.upcast_ref::<gtk::Widget>()))
        .expect("tags ScrolledWindow must exist");
    let sc_w = tags_scroll.upcast_ref::<gtk::Widget>();
    let lib_b = lib_chip.compute_bounds(sc_w).unwrap();
    let ctrls = tags_scroll.observe_controllers();
    let drag = (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .find_map(|obj| obj.downcast::<gtk::GestureDrag>().ok())
        .expect("tags_scroll must have GestureDrag");
    let start_x = f64::from(sc_w.width() - 20);
    let start_y = f64::from(lib_b.y() + lib_b.height() + 2.0);
    let end_x = 2.0_f64;
    let end_y = 2.0_f64;
    drag.emit_by_name::<()>("drag-begin", &[&start_x, &start_y]);
    drag.emit_by_name::<()>(
        "drag-update",
        &[&(end_x - start_x), &(end_y - start_y)],
    );
    drag.emit_by_name::<()>("drag-end", &[&0.0_f64, &0.0_f64]);
    pump_layout();
    assert!(lib_chip.has_css_class("tag-chip-selected"));
    assert!(!attached_todo.has_css_class("tag-chip-selected"));

    // 5. Type mode reuses #selected-tags-expander and keeps heading.
    tags_exp.set_expanded(true);
    side.show_types_tab();
    side.show_inspector(1, attached, 1);
    pump_layout();
    assert!(tags_exp.is_expanded());
    let types_lbl = named_widget(&tags_frame, "selected-tags-heading")
        .downcast::<gtk::Label>()
        .expect("selected tags heading must exist")
        .text();
    assert_eq!(types_lbl, "対象 1 件");
    tags_exp.set_expanded(false);
    pump_layout();
    assert!(!tags_exp.is_expanded());

    // 6. Exiting focus resets the selected expander to expanded.
    side.set_focused(false);
    assert!(tags_exp.is_expanded());

    // 7. Inspector targets exist only while focused.
    let id1 = ItemId::Stored(10);
    let id2 = ItemId::Stored(20);
    assert!(inspector_targets_for(false, &[id1, id2]).is_empty());
    assert!(inspector_targets_for(true, &[]).is_empty());
    assert_eq!(inspector_targets_for(true, &[id1, id2]), vec![id1, id2]);
}

#[test]
fn right_pane_dnd_between_selected_frame_and_unselected_area() {
    crate::on_gtk_thread(run_right_pane_dnd_selected_unselected);
}

fn run_right_pane_dnd_selected_unselected() {
    use relm4::gtk::glib::translate::ToGlibPtr;

    let emit_drop = |widget: &gtk::Widget, payload: Payload| {
        let provider = crate::kit::dnd::provider(payload, &[]);
        let ty = *provider
            .formats()
            .types()
            .iter()
            .find(|t| t.name() == "SelectorPayload")
            .expect("provider must contain SelectorPayload");
        let val = provider.value(ty).expect("provider value");
        let ctrls = widget.observe_controllers();
        let target = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|o| o.downcast::<gtk::DropTarget>().ok())
            .expect("widget must have DropTarget");
        let gval: *const glib::gobject_ffi::GValue = val.to_glib_none().0;
        let mut accepted: glib::ffi::gboolean = 0;
        unsafe {
            glib::gobject_ffi::g_signal_emit_by_name(
                target.as_ptr().cast(),
                c"drop".as_ptr(),
                gval,
                10.0_f64,
                10.0_f64,
                &mut accepted,
            );
        }
        assert_ne!(accepted, 0);
    };

    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    let todo = parse_tag("status:todo").unwrap();
    let proj = parse_tag("project:selector").unwrap();
    side.set_focused(true);
    side.show_inspector(1, vec![(todo.clone(), 1)], 1);
    pump_once();

    let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
    let tags_exp = named_widget(&tags_frame, "selected-tags-expander")
        .downcast::<gtk::Expander>()
        .expect("selected tags expander must exist");
    let lib_chip = find_tag_chip(&side.inspector, "project:selector");

    // a. Library tag dropped on #selected-tags-frame => SideSelected.
    drain(&seen);
    emit_drop(&tags_frame, Payload::Tag(proj.clone(), Origin::Library));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Library), z)
                if *t == proj && *z == Zone::SideSelected
        )),
        "{msgs:?}"
    );

    // b. Collapsed #selected-tags-frame still emits Zone::SideSelected.
    tags_exp.set_expanded(false);
    pump_layout();
    emit_drop(&tags_frame, Payload::Tag(proj.clone(), Origin::Library));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Library), z)
                if *t == proj && *z == Zone::SideSelected
        )),
        "{msgs:?}"
    );

    // c. Expanded attached chip drop emits Chip(_, Origin::Inspector).
    tags_exp.set_expanded(true);
    pump_once();
    let exp_body = tags_exp.child().unwrap();
    let todo_chip = descendants(&exp_body)
        .into_iter()
        .find(|w| {
            has_chip_text(w, "status:todo") && w.has_css_class("tag-chip")
        })
        .expect("attached status:todo chip must exist");
    drain(&seen);
    emit_drop(&todo_chip, Payload::Tag(proj.clone(), Origin::Library));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Library), z)
                if *t == proj
                    && *z == Zone::Chip(todo.clone(), Origin::Inspector)
        )),
        "{msgs:?}"
    );

    // d. Inspector tag dropped on side.inspector => Zone::Side.
    emit_drop(
        side.inspector.upcast_ref(),
        Payload::Tag(todo.clone(), Origin::Inspector),
    );
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Inspector), z)
                if *t == todo && *z == Zone::Side
        )),
        "{msgs:?}"
    );

    // e. Inspector tag dropped on library chip => Chip(_, Library).
    emit_drop(&lib_chip, Payload::Tag(todo.clone(), Origin::Inspector));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Inspector), z)
                if *t == todo
                    && *z == Zone::Chip(proj.clone(), Origin::Library)
        )),
        "{msgs:?}"
    );

    // Action mapping verification for cross-area vs same-area drops.
    let lib_p = Payload::Tag(proj.clone(), Origin::Library);
    let ins_p = Payload::Tag(todo.clone(), Origin::Inspector);
    assert_eq!(
        side_tag_drop_action(&lib_p, true),
        Some(SideTagAction::Attach(vec![proj.clone()]))
    );
    assert_eq!(
        side_tag_drop_action(&lib_p, false),
        Some(SideTagAction::Ignore)
    );
    assert_eq!(
        side_tag_drop_action(&ins_p, false),
        Some(SideTagAction::Untag(vec![todo]))
    );
    assert_eq!(
        side_tag_drop_action(&ins_p, true),
        Some(SideTagAction::Ignore)
    );
}

#[test]
fn drop_targets_reject_disallowed_payloads_before_drop() {
    crate::on_gtk_thread(run_drop_targets_pre_accept);
}

fn run_drop_targets_pre_accept() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.set_focused(true);
    assert!(is_focus_active());
    side.set_focused(false);
    assert!(!is_focus_active());
    set_focus_active(true);
    assert!(is_focus_active());
    set_focus_active(false);
    assert!(!is_focus_active());

    let todo = parse_tag("status:todo").unwrap();
    let proj = parse_tag("project:selector").unwrap();
    let path_tag = parse_tag("path:/tmp/a").unwrap();
    let mtime_tag = TypedTag::new(SType::Mtime, 1_700_000_000_i64);
    let item_id_tag = parse_tag("item_id:1").unwrap();
    let size_tag = parse_tag("size:100").unwrap();
    let item_p = Payload::Items(vec![ItemId::Stored(1)]);
    let lib_todo = Payload::Tag(todo.clone(), Origin::Library);
    let ins_todo = Payload::Tag(todo.clone(), Origin::Inspector);
    let ins_path = Payload::Tag(path_tag, Origin::Inspector);
    let ins_mtime = Payload::Tag(mtime_tag, Origin::Inspector);
    let ins_id = Payload::Tag(item_id_tag.clone(), Origin::Inspector);
    let ins_size = Payload::Tag(size_tag.clone(), Origin::Inspector);
    let lib_size = Payload::Tag(size_tag.clone(), Origin::Library);
    let type_p = Payload::Type(TagType::from("status"), Origin::Library);
    let sys_type_p = Payload::Type(TagType::from("size"), Origin::Library);
    let query_p = Payload::Query("status:todo".into());
    let staged_p = Payload::StagedItems(1, vec![ItemId::Stored(1)]);

    set_active_drag(Some(lib_todo.clone()));
    assert_eq!(active_drag().as_ref(), Some(&lib_todo));

    // Tag-on-tag chip rejects Tag, accepts Items when editable.
    let edit_chip = Zone::Chip(proj, Origin::Inspector);
    let ro_chip = Zone::Chip(size_tag, Origin::Inspector);
    assert!(can_accept_drop(&item_p, &edit_chip, true));
    assert!(can_accept_drop(&staged_p, &edit_chip, false));
    assert!(!can_accept_drop(&lib_todo, &edit_chip, true));
    assert!(!can_accept_drop(&ins_todo, &edit_chip, true));
    assert!(!can_accept_drop(&item_p, &ro_chip, true));

    // Selected frame & unselected area rules.
    assert!(can_accept_drop(&lib_todo, &Zone::SideSelected, true));
    assert!(!can_accept_drop(&lib_todo, &Zone::SideSelected, false));
    assert!(!can_accept_drop(&ins_todo, &Zone::SideSelected, true));
    assert!(!can_accept_drop(&lib_size, &Zone::SideSelected, true));
    assert!(!can_accept_drop(&type_p, &Zone::SideSelected, true));

    assert!(can_accept_drop(&ins_todo, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_todo, &Zone::Side, false));
    assert!(can_accept_drop(&ins_path, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_path, &Zone::Side, false));
    assert!(can_accept_drop(&ins_id, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_id, &Zone::Side, false));
    assert!(!can_accept_drop(&ins_mtime, &Zone::Side, true));
    assert!(!can_accept_drop(&ins_size, &Zone::Side, true));
    assert!(!can_accept_drop(&lib_todo, &Zone::Side, true));

    // Trash, Center, Stage, and locked Query.
    assert!(can_accept_drop(&item_p, &Zone::Trash, false));
    assert!(can_accept_drop(&ins_todo, &Zone::Trash, true));
    assert!(can_accept_drop(&ins_path, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_path, &Zone::Trash, false));
    assert!(can_accept_drop(&ins_id, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_id, &Zone::Trash, false));
    assert!(!can_accept_drop(&ins_mtime, &Zone::Trash, true));
    assert!(!can_accept_drop(&ins_size, &Zone::Trash, true));
    assert!(can_accept_drop(&lib_todo, &Zone::Trash, false));
    assert!(!can_accept_drop(&lib_size, &Zone::Trash, false));
    assert!(can_accept_drop(&type_p, &Zone::Trash, false));
    assert!(!can_accept_drop(&sys_type_p, &Zone::Trash, false));
    assert!(!can_accept_drop(&query_p, &Zone::Trash, false));

    assert!(can_accept_drop(&lib_todo, &Zone::Center, false));
    assert!(!can_accept_drop(&type_p, &Zone::Center, false));
    assert!(!can_accept_drop(&lib_size, &Zone::Center, false));

    assert!(can_accept_drop(&lib_todo, &Zone::Stage, false));
    assert!(can_accept_drop(&type_p, &Zone::Stage, false));
    assert!(!can_accept_drop(&query_p, &Zone::Stage, false));

    assert!(can_accept_drop(&lib_todo, &Zone::Query, false));
    assert!(!can_accept_drop(&lib_todo, &Zone::Query, true));

    set_active_drag(None);
    assert!(active_drag().is_none());
}

#[test]
fn type_chips_use_colon_and_tab_finder_dnd_filters_with_exact_highlight() {
    let db = Db::with_samples().unwrap();
    let todo_extra = parse_tag("status:todo_extra").unwrap();
    assert!(db.create_tag(&todo_extra).unwrap());
    crate::on_gtk_thread(move || {
        run_type_chips_and_tab_finder_dnd(db, todo_extra)
    });
}

fn run_type_chips_and_tab_finder_dnd(db: Db, todo_extra: ttfm::TypedTag) {
    use relm4::gtk::glib::translate::ToGlibPtr;

    let emit_drop = |widget: &gtk::Widget, payload: Payload| {
        let provider = crate::kit::dnd::provider(payload, &[]);
        let ty = *provider
            .formats()
            .types()
            .iter()
            .find(|t| t.name() == "SelectorPayload")
            .expect("provider must contain SelectorPayload");
        let val = provider.value(ty).expect("provider value");
        let ctrls = widget.observe_controllers();
        let target = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|o| o.downcast::<gtk::DropTarget>().ok())
            .expect("widget must have DropTarget");
        let gval: *const glib::gobject_ffi::GValue = val.to_glib_none().0;
        let mut accepted: glib::ffi::gboolean = 0;
        unsafe {
            glib::gobject_ffi::g_signal_emit_by_name(
                target.as_ptr().cast(),
                c"drop".as_ptr(),
                gval,
                4.0_f64,
                4.0_f64,
                &mut accepted,
            );
        }
        assert_ne!(accepted, 0);
    };

    let (ctx, overlay, seen) = setup_with_db(db);
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.show_inspector(0, Vec::new(), 1);
    pump_layout();

    // 1. Type chips render with trailing colon and without strategy hints.
    side.show_types_tab();
    pump_once();
    let type_labels: Vec<gtk::Label> = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .filter_map(|w| {
            w.first_child()
                .and_then(|c| c.downcast::<gtk::Label>().ok())
        })
        .collect();
    assert!(!type_labels.is_empty());
    for lbl in &type_labels {
        let text = lbl.label();
        assert!(text.ends_with(':'), "unexpected type chip label: {text}");
        assert!(!text.contains(" ("), "unexpected strategy suffix: {text}");
    }

    let type_toggle = named_widget(&side.inspector, "side-type-toggle");
    let finder_box = descendants(side.inspector.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("finder-box"))
        .expect("finder box must exist");
    let entries: Vec<gtk::Entry> = descendants(&finder_box)
        .into_iter()
        .filter(|w| w.has_css_class("finder-entry"))
        .filter_map(|w| w.downcast::<gtk::Entry>().ok())
        .collect();
    assert_eq!(entries.len(), 1);
    let finder_entry = &entries[0];

    let name_tag = parse_tag("name:README.md").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let proj = parse_tag("project:selector").unwrap();
    let done = parse_tag("status:done").unwrap();
    let many_tags = Payload::Tags(
        vec![todo.clone(), proj, done, todo_extra],
        Origin::Library,
    );
    let empty_tags = Payload::Tags(Vec::new(), Origin::Library);
    let name_type = TagType::from("name");
    let many_types = Payload::Types(
        vec![name_type.clone(), TagType::from("status")],
        Origin::Library,
    );
    let items = Payload::Items(vec![ItemId::Stored(1)]);

    // 2. Type toggle & finder pre-accept rules.
    let tag_lib = Payload::Tag(name_tag.clone(), Origin::Library);
    let tag_ins = Payload::Tag(todo.clone(), Origin::Inspector);
    let type_name_p = Payload::Type(name_type, Origin::Library);
    let type_status_p = Payload::Type(TagType::from("status"), Origin::Library);
    assert!(can_accept_drop(&tag_lib, &Zone::SideTypeTab, false));
    assert!(can_accept_drop(&tag_ins, &Zone::SideTypeTab, true));
    assert!(can_accept_drop(&many_tags, &Zone::SideTypeTab, false));
    assert!(!can_accept_drop(&empty_tags, &Zone::SideTypeTab, false));
    assert!(!can_accept_drop(&type_name_p, &Zone::SideTypeTab, false));
    assert!(!can_accept_drop(&items, &Zone::SideTypeTab, false));

    assert!(can_accept_drop(&tag_lib, &Zone::SideFinder, false));
    assert!(can_accept_drop(&type_name_p, &Zone::SideFinder, false));
    assert!(!can_accept_drop(&many_tags, &Zone::SideFinder, false));
    assert!(!can_accept_drop(&many_types, &Zone::SideFinder, false));
    assert!(!can_accept_drop(&items, &Zone::SideFinder, false));

    let cut_frame = named_widget(&side.inspector, "cut-types-frame");
    assert!(!cut_frame.is_visible());

    // 3. Tag / Tags -> Type toggle adds Type chip(s) without toggling mode
    // or changing Finder.
    side.show_tags_tab();
    pump_once();
    drain(&seen);
    emit_drop(&type_toggle, tag_lib.clone());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(p, Zone::SideTypeTab) if *p == tag_lib
    )));
    let cut_single = extract_cut_types(&tag_lib).unwrap();
    let cut_id_1 = side.add_cut_types(cut_single).unwrap();
    pump_once();
    assert_eq!(side.tab(), SideTab::Tags);
    assert_eq!(finder_entry.text(), "");
    assert!(cut_frame.is_visible());
    let single_cut_lbl = descendants(&cut_frame)
        .into_iter()
        .filter(|w| w.has_css_class("tag-chip"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .next()
        .expect("single cut type chip must exist");
    assert_eq!(single_cut_lbl.label(), "name:");

    // Multi-tag drop deduplicates types into a Type stack chip.
    emit_drop(&type_toggle, many_tags.clone());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(p, Zone::SideTypeTab) if *p == many_tags
    )));
    let cut_stack = extract_cut_types(&many_tags).unwrap();
    assert_eq!(
        cut_stack,
        vec![TagType::from("status"), TagType::from("project")]
    );
    let cut_id_2 = side.add_cut_types(cut_stack).unwrap();
    pump_once();
    let stack_chip = descendants(&cut_frame)
        .into_iter()
        .find(|w| w.has_css_class("stack-chip"))
        .expect("cut Type stack chip must exist");
    assert!(
        descendants(&stack_chip)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .any(|l| l.label() == "status: (+1)"),
        "expected 'status: (+1)' inside cut stack chip"
    );
    assert_eq!(
        descendants(&cut_frame)
            .into_iter()
            .filter(|w| w.has_css_class("tag-chip"))
            .count(),
        1
    );

    // Clicking cut chip stages temp types, applies query, and removes it.
    drain(&seen);
    press_chip(single_cut_lbl.upcast_ref());
    click_chip(single_cut_lbl.upcast_ref());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::StageTempTypes(ts) if *ts == [TagType::from("name")]
    )));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::ApplyChipQuery {
            mode: QueryApplyMode::Replace,
            target: ChipTarget::Types(ts),
        } if *ts == [TagType::from("name")]
    )));
    assert!(msgs
        .iter()
        .any(|m| matches!(m, Msg::RemoveCutType(id) if *id == cut_id_1)));
    assert!(side.remove_cut_type(cut_id_1));
    assert!(cut_frame.is_visible());
    assert!(side.remove_cut_type(cut_id_2));
    assert!(!cut_frame.is_visible());

    // Type mode manual Finder uses 3-tier ranking: Exact, Direct, Indirect.
    side.show_types_tab();
    finder_entry.set_text("name");
    side.show_inspector(0, Vec::new(), 1);
    pump_layout();
    let filtered_types: Vec<(gtk::Widget, gtk::Label)> =
        descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
            .filter_map(|w| {
                let lbl = w.first_child()?.downcast::<gtk::Label>().ok()?;
                Some((w, lbl))
            })
            .collect();
    assert_eq!(filtered_types[0].1.label(), "name:");
    assert!(filtered_types[0].0.has_css_class("tag-chip-exact"));
    let (filename_chip, _) = filtered_types
        .iter()
        .find(|(_, l)| l.label() == "filename:")
        .expect("filename: partial match must appear");
    assert!(!filename_chip.has_css_class("tag-chip-exact"));
    assert!(!filename_chip.has_css_class("tag-chip-indirect"));

    finder_entry.set_text("todo");
    side.show_inspector(0, Vec::new(), 1);
    pump_layout();
    let (indirect_status, _) = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .filter_map(|w| {
            let lbl = w.first_child()?.downcast::<gtk::Label>().ok()?;
            Some((w, lbl))
        })
        .find(|(_, l)| l.label() == "status:")
        .expect("status: must appear via status:todo label match");
    assert!(indirect_status.has_css_class("tag-chip-indirect"));
    finder_entry.set_text("");

    // 4. Focused Inspector tag -> Type toggle routes to SideTypeTab.
    side.set_focused(true);
    drain(&seen);
    emit_drop(&type_toggle, tag_ins.clone());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(p, Zone::SideTypeTab) if *p == tag_ins
    )));
    side.set_focused(false);

    // 5. Type -> Finder sets "status:" and stays in current mode.
    side.show_tags_tab();
    drain(&seen);
    emit_drop(&finder_box, type_status_p.clone());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(p, Zone::SideFinder) if *p == type_status_p
    )));
    let query =
        side_filter_drop_target(&type_status_p, &Zone::SideFinder).unwrap();
    side.apply_finder_filter(&query);
    pump_once();
    assert_eq!(side.tab(), SideTab::Tags);
    assert_eq!(finder_entry.text(), "status:");

    // 6. Tag -> Finder sets "status:todo", keeps current mode, and
    // highlights exact matches first.
    side.show_types_tab();
    let todo_p = Payload::Tag(todo.clone(), Origin::Library);
    drain(&seen);
    emit_drop(&finder_box, todo_p.clone());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(p, Zone::SideFinder) if *p == todo_p
    )));
    let query = side_filter_drop_target(&todo_p, &Zone::SideFinder).unwrap();
    side.apply_finder_filter(&query);
    pump_once();
    assert_eq!(side.tab(), SideTab::Types);
    assert_eq!(finder_entry.text(), "status:todo");

    side.show_tags_tab();
    pump_once();
    let exact_todo = find_tag_chip(&side.inspector, "status:todo");
    let extra_todo = find_tag_chip(&side.inspector, "status:todo_extra");
    assert!(exact_todo.has_css_class("tag-chip-exact"));
    assert!(!extra_todo.has_css_class("tag-chip-exact"));
    let tag_widgets: Vec<gtk::Widget> =
        descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
            .collect();
    assert_eq!(
        tag_widgets[0].tooltip_text().as_deref(),
        Some("status:todo")
    );

    // Focused attached tag in #selected-tags-frame also gets exact class.
    side.set_focused(true);
    side.show_inspector(1, vec![(todo, 1)], 2);
    pump_once();
    let frame = named_widget(&side.inspector, "selected-tags-frame");
    let frame_box = frame
        .downcast_ref::<gtk::Box>()
        .expect("selected-tags-frame must be Box");
    let frame_todo = find_tag_chip(frame_box, "status:todo");
    assert!(frame_todo.is_ancestor(&frame));
    assert!(frame_todo.has_css_class("tag-chip-exact"));
}

#[test]
fn type_tab_scissors_icon_and_badge_preview_follow_tag_drags() {
    crate::on_gtk_thread(run_type_tab_scissors_and_preview);
}

fn run_type_tab_scissors_and_preview() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);
    pump_once();

    let type_toggle = named_widget(&side.inspector, "side-type-toggle");
    let stack = descendants(&type_toggle)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Stack>().ok())
        .expect("type toggle stack must exist");
    assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));
    assert!(!type_toggle.has_css_class("side-type-scissors"));

    let before = type_toggle.compute_bounds(&side.inspector).unwrap();

    let todo = parse_tag("status:todo").unwrap();
    let badge = gtk::Label::new(Some("status:todo"));
    set_active_badge(Some((badge.clone(), "status:todo".into())));
    set_active_drag(Some(Payload::Tag(todo.clone(), Origin::Library)));
    assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
    assert!(type_toggle.has_css_class("side-type-scissors"));
    pump_layout();
    let during_single = type_toggle.compute_bounds(&side.inspector).unwrap();
    assert!(
        (during_single.x() - before.x()).abs() < 0.5
            && (during_single.width() - before.width()).abs() < 0.5,
        "Type toggle shifted: before={before:?}, during={during_single:?}"
    );

    preview_type_tab_hover(true);
    assert_eq!(badge.label(), "status:");
    preview_type_tab_hover(false);
    assert_eq!(badge.label(), "status:todo");

    // Stacked tag drag also shows scissors without moving toggle.
    let proj = parse_tag("project:selector").unwrap();
    let stack_badge = gtk::Label::new(Some("2 件のタグ"));
    set_active_badge(Some((stack_badge.clone(), "2 件のタグ".into())));
    set_active_drag(Some(Payload::Tags(
        vec![todo.clone(), proj],
        Origin::Library,
    )));
    assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
    assert!(type_toggle.has_css_class("side-type-scissors"));
    pump_layout();
    let during_multi = type_toggle.compute_bounds(&side.inspector).unwrap();
    assert!((during_multi.x() - before.x()).abs() < 0.5);
    preview_type_tab_hover(true);
    assert_eq!(stack_badge.label(), "status: (+1)");
    preview_type_tab_hover(false);
    assert_eq!(stack_badge.label(), "2 件のタグ");

    // Same-type tags collapse to single type preview.
    let done = parse_tag("status:done").unwrap();
    set_active_badge(Some((stack_badge.clone(), "2 件のタグ".into())));
    set_active_drag(Some(Payload::Tags(vec![todo, done], Origin::Library)));
    assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
    preview_type_tab_hover(true);
    assert_eq!(stack_badge.label(), "status:");

    set_active_drag(Some(Payload::Type(
        TagType::from("status"),
        Origin::Library,
    )));
    assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));
    assert!(!type_toggle.has_css_class("side-type-scissors"));

    set_active_drag(Some(Payload::Items(vec![ItemId::Stored(1)])));
    assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));

    set_active_drag(None);
    assert_eq!(stack.visible_child_name().as_deref(), Some("grouped"));

    let toggle_btn = type_toggle
        .clone()
        .downcast::<gtk::Button>()
        .expect("side-type-toggle must be Button");
    toggle_btn.emit_clicked();
    assert_eq!(stack.visible_child_name().as_deref(), Some("types"));
    set_active_drag(Some(Payload::Tag(
        parse_tag("status:todo").unwrap(),
        Origin::Library,
    )));
    assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
    set_active_drag(None);
    assert_eq!(stack.visible_child_name().as_deref(), Some("types"));
}

#[test]
fn stage_pinned_items_auto_demote_on_drop_and_query_apply() {
    crate::on_gtk_thread(run_stage_pinned_auto_demote);
}

fn run_stage_pinned_auto_demote() {
    let (ctx, overlay, seen) = setup();
    let stage = crate::stage::StagePane::new(&ctx.shell());
    overlay.set_child(Some(&stage.root));
    let _win = crate::test_window(900, 220, &overlay);

    let mut shelf = StageShelf::default();
    let tag = parse_tag("project:selector").unwrap();
    let pin_id = shelf
        .push_explicit(Staged::single_tag(tag.clone()))
        .unwrap();
    shelf.record_temp(Staged::single_type(TagType::from("status")));
    stage.show(&shelf);
    pump_once();

    let chips = stage_chip_buttons(&stage.root);
    assert_eq!(chips.len(), 2);

    // Pinned chip "アイテムとして表示" emits SetQuery + DemoteStage.
    right_click_widget(chips[0].upcast_ref());
    pump_once();
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定解除", "アイテムとして表示", "コピー"]
    );
    drain(&seen);
    click_panel_button(&overlay, "アイテムとして表示");
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::SetQuery(q) if q == "tag:\"project:selector\""
    )));
    assert!(msgs
        .iter()
        .any(|m| matches!(m, Msg::DemoteStage(id) if *id == pin_id)));

    // Temp chip "アイテムとして表示" does not emit DemoteStage.
    right_click_widget(chips[1].upcast_ref());
    pump_once();
    drain(&seen);
    click_panel_button(&overlay, "アイテムとして表示");
    let msgs = drain(&seen);
    assert!(msgs
        .iter()
        .any(|m| matches!(m, Msg::SetQuery(q) if q == "type:status")));
    assert!(!msgs.iter().any(|m| matches!(m, Msg::DemoteStage(_))));

    // Drop helpers keep Stage/Trash and auto-demote all other zones.
    let p = Payload::Tag(tag.clone(), Origin::Staged(pin_id));
    assert_eq!(staged_payload_id(&p), Some(pin_id));
    assert!(!should_auto_demote_stage_drop(&Zone::Stage));
    assert!(!should_auto_demote_stage_drop(&Zone::Trash));
    assert!(should_auto_demote_stage_drop(&Zone::Query));
    assert!(should_auto_demote_stage_drop(&Zone::Center));
    assert!(should_auto_demote_stage_drop(&Zone::SideTypeTab));
    assert!(shelf.demote_staged(&Staged::single_tag(tag)));
    assert!(!shelf.is_explicit(pin_id));
    assert_eq!(shelf.temp()[0].id, pin_id);
    assert_eq!(shelf.temp()[0].rank, 15);
}

fn present_window(app: &crate::app::App) {
    app.window.set_default_size(1200, 780);
    app.window.present();
    crate::pump_until(std::time::Duration::from_secs(2), || {
        app.window.is_mapped() && app.window.width() > 0
    });
}

#[test]
fn focus_tag_area_drop_to_right_pane_untags_and_reorders_type_rank() {
    use crate::test_support::TempHome;
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("focus-drop-side-reorder");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        present_window(&app);
        let main_rs = db.items("name:main.rs").unwrap()[0].clone();
        let status_todo = parse_tag("status:todo").unwrap();
        let size_tag = parse_tag("size:100").unwrap();
        let project_ty = TagType::from("project");
        let status_ty = TagType::from("status");

        app.handle(Msg::ClickItem {
            id: main_rs.id,
            ctrl: false,
            shift: false,
        })
        .unwrap();
        app.refresh();

        let selected_frame =
            named_widget(&app.side.inspector, "selected-tags-frame");
        assert!(!selected_frame.is_visible());

        let unrem = Payload::Tag(size_tag, Origin::Inspector);
        set_active_drag(Some(unrem.clone()));
        assert!(app.side.inspector.has_css_class("fc-drop-forbidden"));
        assert!(!can_accept_drop(
            &unrem,
            &Zone::SideAt {
                ordered_types: vec![project_ty.clone(), status_ty.clone()],
                insert_before: 0,
            },
            true
        ));
        set_active_drag(None);
        assert!(!app.side.inspector.has_css_class("fc-drop-forbidden"));

        let proj_before = db.type_rank(&project_ty);
        let rem = Payload::Tag(status_todo.clone(), Origin::Inspector);
        let epoch_before_untag = app.tags_epoch;
        app.handle(Msg::Dropped(
            rem,
            Zone::SideAt {
                ordered_types: vec![project_ty.clone(), status_ty.clone()],
                insert_before: 0,
            },
        ))
        .unwrap();
        assert!(!app.modal.is_open());
        assert_eq!(
            app.tags_epoch,
            epoch_before_untag + 1,
            "untag + type reorder must reload only once"
        );
        app.refresh();

        let updated_main = db
            .items(&crate::domain::tags::id_query(&[main_rs.id]))
            .unwrap()
            .pop()
            .unwrap();
        assert!(
            !crate::domain::tags::item_all_tags(&updated_main)
                .contains(&status_todo),
            "status:todo must be untagged from main.rs"
        );
        assert!(
            db.type_rank(&status_ty) > proj_before,
            "status rank ({}) must exceed project rank ({proj_before})",
            db.type_rank(&status_ty)
        );

        // Attach via AttachTagWithRank must also reload only once.
        let epoch_before_attach = app.tags_epoch;
        app.handle(Msg::AttachTagWithRank {
            tag: status_todo.clone(),
            ordered_types: vec![status_ty.clone(), project_ty.clone()],
            insert_before: Some(0),
            stow: false,
        })
        .unwrap();
        assert!(
            app.tags_epoch <= epoch_before_attach + 1,
            "attach + rank reorder must reload at most once"
        );
        app.refresh();

        // Dropping onto a Type group frame (Zone::SideTagAt) untags and
        // updates the Tag's own rank instead of changing Type rank.
        let status_done = parse_tag("status:done").unwrap();
        let _ = db.create_tag(&status_done);
        let type_rank_before = db.type_rank(&status_ty);
        let done_rank_before = db.tag_rank(&status_done).unwrap_or(0);
        let epoch_before_tag_drop = app.tags_epoch;
        app.handle(Msg::Dropped(
            Payload::Tag(status_todo.clone(), Origin::Inspector),
            Zone::SideTagAt {
                ordered_tags: vec![status_done.clone(), status_todo.clone()],
                insert_before: 0,
            },
        ))
        .unwrap();
        assert!(!app.modal.is_open());
        assert_eq!(
            app.tags_epoch,
            epoch_before_tag_drop + 1,
            "untag + tag rank reorder must reload only once"
        );
        app.refresh();
        assert_eq!(db.type_rank(&status_ty), type_rank_before);
        assert!(
            db.tag_rank(&status_todo).unwrap_or(0) > done_rank_before,
            "status:todo tag rank must exceed status:done rank"
        );
    });
}

#[test]
fn focus_tag_area_stow_restore_reorder_and_keyboard_delete_isolation() {
    use crate::test_support::TempHome;
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("focus-stow-restore-delete");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        present_window(&app);
        let main_rs = db.items("name:main.rs").unwrap()[0].clone();
        let project_ty = TagType::from("project");
        let status_ty = TagType::from("status");

        app.handle(Msg::ClickItem {
            id: main_rs.id,
            ctrl: false,
            shift: false,
        })
        .unwrap();
        app.refresh();

        app.handle(Msg::StowFocusType(project_ty.clone())).unwrap();
        app.refresh();
        assert!(app
            .list
            .focus
            .tag_area
            .is_stowed_for_test(project_ty.as_str()));

        app.handle(Msg::RestoreFocusType {
            tag_type: project_ty.clone(),
            ordered_types: vec![status_ty.clone()],
            insert_before: Some(0),
        })
        .unwrap();
        app.refresh();
        assert!(!app
            .list
            .focus
            .tag_area
            .is_stowed_for_test(project_ty.as_str()));
        assert!(db.type_rank(&project_ty) > db.type_rank(&status_ty));

        // Lowering project between status and album stays in the expanded top
        // set, so it reorders in place without full reload or tag queries.
        let album_ty = TagType::from("album");
        db.set_type_ranks(&[
            (project_ty.clone(), 14_000),
            (status_ty.clone(), 13_000),
            (album_ty.clone(), 12_000),
        ])
        .unwrap();
        app.tags_epoch += 1;
        app.refresh();
        db.reset_tag_query_count();
        let epoch_before_reorder = app.tags_epoch;
        app.handle(Msg::ReorderFocusTypeRanks {
            ordered_types: vec![
                project_ty.clone(),
                status_ty.clone(),
                album_ty,
            ],
            moving_type: project_ty.clone(),
            insert_before: 2,
        })
        .unwrap();
        app.refresh();
        assert!(db.type_rank(&project_ty) < db.type_rank(&status_ty));
        assert_eq!(app.tags_epoch, epoch_before_reorder);
        assert_eq!(
            db.tag_query_count(),
            0,
            "type rank reorder must not re-query right pane tags"
        );
        let gf = named_widget(&app.side.inspector, "side-grouped-frames");
        let mut frame_names = Vec::new();
        let mut cur = gf.first_child();
        while let Some(w) = cur {
            cur = w.next_sibling();
            if let Some(ty) = w.widget_name().strip_prefix("side-type-group-") {
                frame_names.push(ty.to_string());
            }
        }
        let st_pos = frame_names.iter().position(|n| n == "status").unwrap();
        let pr_pos = frame_names.iter().position(|n| n == "project").unwrap();
        assert!(
            st_pos < pr_pos,
            "status frame must precede project frame: {frame_names:?}"
        );

        // Select project:selector in Focus Tag Area and Delete ONLY that tag.
        app.list
            .focus
            .tag_area
            .select_key_for_test("project:selector");
        app.handle(Msg::DeleteSelectedFocusTag).unwrap();
        assert!(!app.modal.is_open());
        app.refresh();
        assert!(app.has_focus(), "focused item must remain alive & focused");
        let updated_main = db
            .items(&crate::domain::tags::id_query(&[main_rs.id]))
            .unwrap()
            .pop()
            .unwrap();
        assert!(
            !crate::domain::tags::item_all_tags(&updated_main)
                .contains(&parse_tag("project:selector").unwrap()),
            "project:selector must be removed"
        );
        assert!(app.list.focus.tag_area.selected_tag().is_none());
    });
}

#[test]
fn focus_tag_attach_preserves_right_pane_frames_and_measures_latency() {
    use std::time::Instant;

    use crate::test_support::TempHome;
    use crate::tests::helpers::{capture_widget_png, pump, ScopedCss};

    crate::on_gtk_thread(|| {
        let _css = ScopedCss::load();
        let dir = TempHome::new("focus-attach-preserve-frames");
        let db = Rc::new(Db::with_samples().unwrap());
        let _ = db.ensure_rank_boost_replace_strategy();
        let mut app =
            crate::app::App::new_for_test_with_titlebar(db.clone(), &dir);
        present_window(&app);

        let capture_to = |w: &gtk::Widget, path: &std::path::Path| {
            let mut last_err = String::new();
            for _ in 0..8 {
                pump(std::time::Duration::from_millis(80));
                match capture_widget_png(w, path) {
                    Ok((cw, ch)) if cw > 0 && ch > 0 => return,
                    Ok((cw, ch)) => last_err = format!("zero size {cw}x{ch}"),
                    Err(e) => last_err = e,
                }
            }
            panic!("capture {} failed: {last_err}", path.display());
        };

        let readme = db.items("name:README.md").unwrap()[0].clone();
        let status_ty = TagType::from("status");
        let status_review = parse_tag("status:review").unwrap();
        let _ = db.create_tag(&status_review);
        app.reload().unwrap();
        app.refresh();

        app.handle(Msg::ClickItem {
            id: readme.id,
            ctrl: false,
            shift: false,
        })
        .unwrap();
        app.refresh();
        pump(std::time::Duration::from_millis(80));

        let read_frames = |app: &crate::app::App| -> Vec<String> {
            let gf = named_widget(&app.side.inspector, "side-grouped-frames");
            let mut out = Vec::new();
            let mut cur = gf.first_child();
            while let Some(w) = cur {
                cur = w.next_sibling();
                if let Some(ty) =
                    w.widget_name().strip_prefix("side-type-group-")
                {
                    out.push(ty.to_string());
                }
            }
            out
        };

        let frames_before = read_frames(&app);
        assert!(
            frames_before.iter().any(|n| n == "status"),
            "status frame must start expanded: {frames_before:?}"
        );

        let root = app.window.child().unwrap();
        let png_dir = std::env::var("SELECTOR_VERIFY_PNG_DIR")
            .ok()
            .map(std::path::PathBuf::from);
        if let Some(ref d) = png_dir {
            std::fs::create_dir_all(d).unwrap();
            capture_to(&root, &d.join("01_before_attach.png"));
        }

        // External drop from right pane attaches without changing type_rank.
        let status_rank_before = db.type_rank(&status_ty);
        let epoch_before = app.tags_epoch;
        db.reset_write_query_count();
        db.reset_search_query_count();
        db.reset_tag_query_count();
        let t_attach = Instant::now();
        app.handle(Msg::AttachTagWithRank {
            tag: status_review.clone(),
            ordered_types: Vec::new(),
            insert_before: None,
            stow: false,
        })
        .unwrap();
        let attach_handle_ms = t_attach.elapsed().as_secs_f64() * 1000.0;
        let t_refresh = Instant::now();
        app.refresh();
        let attach_refresh_ms = t_refresh.elapsed().as_secs_f64() * 1000.0;
        let attach_ms = t_attach.elapsed().as_secs_f64() * 1000.0;
        pump(std::time::Duration::from_millis(80));

        assert_eq!(db.type_rank(&status_ty), status_rank_before);
        assert_eq!(db.write_query_count(), 1);
        assert_eq!(db.search_query_count(), 1);
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(app.tags_epoch, epoch_before);
        assert_eq!(read_frames(&app), frames_before);
        assert!(app
            .list
            .focus
            .tag_area
            .visible_tag_keys_for_test()
            .iter()
            .any(|k| k == "status:review"));

        if let Some(ref d) = png_dir {
            capture_to(&root, &d.join("02_after_attach.png"));
        }

        // Second attach (warm partitions, strategy:replace already active).
        let album_holiday = parse_tag("album:holiday").unwrap();
        db.reset_write_query_count();
        db.reset_search_query_count();
        db.reset_tag_query_count();
        let t_attach2 = Instant::now();
        app.handle(Msg::AttachTagWithRank {
            tag: album_holiday,
            ordered_types: Vec::new(),
            insert_before: None,
            stow: false,
        })
        .unwrap();
        let attach2_handle_ms = t_attach2.elapsed().as_secs_f64() * 1000.0;
        let t_refresh2 = Instant::now();
        app.refresh();
        let attach2_refresh_ms = t_refresh2.elapsed().as_secs_f64() * 1000.0;
        let attach2_ms = t_attach2.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(db.write_query_count(), 1);
        assert_eq!(db.search_query_count(), 1);
        assert_eq!(db.tag_query_count(), 0);
        assert_eq!(app.tags_epoch, epoch_before);

        // Lowering status below system types must NOT auto-close its frame.
        let ordered = app.list.focus.tag_area.ordered_types_in(false);
        let tail = ordered.len();
        db.reset_tag_query_count();
        let t_lower = Instant::now();
        app.handle(Msg::ReorderFocusTypeRanks {
            ordered_types: ordered,
            moving_type: status_ty.clone(),
            insert_before: tail,
        })
        .unwrap();
        app.refresh();
        let lower_ms = t_lower.elapsed().as_secs_f64() * 1000.0;
        pump(std::time::Duration::from_millis(80));

        assert!(db.type_rank(&status_ty) < status_rank_before);
        assert_eq!(app.tags_epoch, epoch_before);
        assert_eq!(db.tag_query_count(), 0);
        let frames_after_lower = read_frames(&app);
        assert!(
            frames_after_lower.iter().any(|n| n == "status"),
            "status frame must stay expanded after rank drop: {frames_after_lower:?}"
        );
        assert_eq!(frames_after_lower.len(), frames_before.len());

        if let Some(ref d) = png_dir {
            capture_to(&root, &d.join("03_after_lower_rank.png"));
        }

        eprintln!(
            "[TIMING] attach1={attach_ms:.1}ms (handle={attach_handle_ms:.1}ms, refresh={attach_refresh_ms:.1}ms) | \
             attach2={attach2_ms:.1}ms (handle={attach2_handle_ms:.1}ms, refresh={attach2_refresh_ms:.1}ms) | \
             lower_type_rank={lower_ms:.1}ms"
        );
    });
}

#[test]
fn external_insert_keeps_side_frames_and_side_drop_expands_collapsed_type() {
    use crate::test_support::TempHome;
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("ext-insert-and-side-expand");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        present_window(&app);

        let main_rs = db.items("name:main.rs").unwrap()[0].clone();
        let project_ty = TagType::from("project");
        let status_ty = TagType::from("status");
        let album_ty = TagType::from("album");
        let genre_ty = TagType::from("genre");
        let genre_rock = parse_tag("genre:rock").unwrap();
        let status_todo = parse_tag("status:todo").unwrap();
        let _ = db.create_tag(&genre_rock);
        app.reload().unwrap();
        app.refresh();

        let read_frames = |app: &crate::app::App| -> Vec<String> {
            let gf = named_widget(&app.side.inspector, "side-grouped-frames");
            let mut out = Vec::new();
            let mut cur = gf.first_child();
            while let Some(w) = cur {
                cur = w.next_sibling();
                if let Some(ty) =
                    w.widget_name().strip_prefix("side-type-group-")
                {
                    out.push(ty.to_string());
                }
            }
            out
        };

        app.handle(Msg::ClickItem {
            id: main_rs.id,
            ctrl: false,
            shift: false,
        })
        .unwrap();
        app.refresh();

        // 1. External drop with explicit insert_before changes type_rank and
        // places genre at the top of the focus card, WITHOUT changing right
        // pane Type frame open/closed state.
        let frames_before = read_frames(&app);
        assert!(
            !frames_before.iter().any(|n| n == "genre"),
            "genre starts collapsed: {frames_before:?}"
        );
        let ordered = app.list.focus.tag_area.ordered_types_in(false);
        let top_before = db.type_rank(&ordered[0]);
        app.handle(Msg::AttachTagWithRank {
            tag: genre_rock.clone(),
            ordered_types: ordered,
            insert_before: Some(0),
            stow: false,
        })
        .unwrap();
        app.refresh();
        assert!(
            db.type_rank(&genre_ty) > top_before,
            "external drop at index 0 must raise genre rank above top"
        );
        assert_eq!(
            app.list.focus.tag_area.ordered_types_in(false).first(),
            Some(&genre_ty),
            "genre must appear first in focus tag area"
        );
        assert_eq!(
            read_frames(&app),
            frames_before,
            "external drop must not open or close right-pane Type frames"
        );

        // 2. Focus card -> right pane SideAt drop of a collapsed non-top Type
        // (genre) expands it at the dropped position without closing others.
        let proj_rank_before = db.type_rank(&project_ty);
        app.handle(Msg::Dropped(
            Payload::Tag(genre_rock.clone(), Origin::Inspector),
            Zone::SideAt {
                ordered_types: vec![project_ty.clone(), album_ty.clone()],
                insert_before: 0,
            },
        ))
        .unwrap();
        assert!(!app.modal.is_open());
        app.refresh();
        assert!(db.type_rank(&genre_ty) > proj_rank_before);
        let frames_after_genre = read_frames(&app);
        assert_eq!(
            frames_after_genre.first().map(String::as_str),
            Some("genre"),
            "dropped collapsed non-top Type must expand at dropped position: {frames_after_genre:?}"
        );
        for prev in &frames_before {
            assert!(
                frames_after_genre.contains(prev),
                "existing expanded frame {prev} must stay open: {frames_after_genre:?}"
            );
        }
        assert!(app
            .ui_prefs
            .data
            .side_expanded_types
            .iter()
            .any(|n| n == "genre"));

        // 3. Manually collapsing a default-top Type (status) then dropping
        // status:todo onto SideAt re-expands status without closing others.
        app.handle(Msg::SetSideTypeOverrides(
            vec!["genre".to_string()],
            vec!["status".to_string()],
        ))
        .unwrap();
        app.refresh();
        let frames_col = read_frames(&app);
        assert!(!frames_col.iter().any(|n| n == "status"));
        let genre_rank_now = db.type_rank(&genre_ty);
        app.handle(Msg::Dropped(
            Payload::Tag(status_todo, Origin::Inspector),
            Zone::SideAt {
                ordered_types: vec![genre_ty.clone(), project_ty.clone()],
                insert_before: 0,
            },
        ))
        .unwrap();
        assert!(!app.modal.is_open());
        app.refresh();
        assert!(db.type_rank(&status_ty) > genre_rank_now);
        let frames_after_status = read_frames(&app);
        assert_eq!(
            frames_after_status.first().map(String::as_str),
            Some("status"),
            "dropped manually-collapsed Type must re-expand: {frames_after_status:?}"
        );
        assert!(frames_after_status.iter().any(|n| n == "genre"));
        assert!(frames_after_status.iter().any(|n| n == "project"));
        assert!(!app
            .ui_prefs
            .data
            .side_collapsed_types
            .iter()
            .any(|n| n == "status"));
    });
}
