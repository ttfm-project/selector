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
    let side = Side::new(&ctx);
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

    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(30));

    // 1. Expander arrow (including left edge) clears Paned separator,
    // and "システム" starts expanded by default.
    let exp = named_widget(&side.inspector, "system-tags-expander")
        .downcast::<gtk::Expander>()
        .expect("system expander must exist");
    assert!(exp.is_expanded(), "システム section must expand by default");
    let exp_w = exp.upcast_ref::<gtk::Widget>();
    let arrow = descendants(exp_w)
        .into_iter()
        .find(|w| w.css_name() == "expander")
        .expect("expander arrow widget must exist");
    assert!(arrow.is_mapped() && arrow.width() > 0 && arrow.height() > 0);
    let h = arrow.height() as f32;
    let w = arrow.width() as f32;
    for (ax, ay) in [(1.0_f32, h / 2.0), (w / 2.0, h / 2.0)] {
        let pt = arrow
            .compute_point(&paned, &gtk::graphene::Point::new(ax, ay))
            .expect("arrow point maps to paned");
        let picked = paned
            .pick(pt.x() as f64, pt.y() as f64, gtk::PickFlags::DEFAULT)
            .expect("paned.pick at arrow must hit widget");
        assert_ne!(
            picked.css_name(),
            "separator",
            "arrow point ({ax},{ay}) was swallowed by Paned separator"
        );
        assert!(
            picked == *exp_w || picked.is_ancestor(exp_w),
            "expected expander hit, got {:?}",
            picked.css_name()
        );
    }

    // 2. Default-expanded "システム" lets gap drag select system tags.
    pump(Duration::from_millis(20));

    let sys_box = exp.child().expect("system expander child must exist");
    let sys_flow = descendants(&sys_box)
        .into_iter()
        .find(|w| w.has_css_class("chip-wrap"))
        .expect("system WrapBox must exist");
    let sys_chips: Vec<gtk::Widget> = descendants(&sys_flow)
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .take(2)
        .collect();
    assert!(sys_chips.len() >= 2, "need >= 2 system chips");

    let tags_scroll = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
        .find(|sc| exp.is_ancestor(sc.upcast_ref::<gtk::Widget>()))
        .expect("tags ScrolledWindow must contain system expander");
    let sc_w = tags_scroll.upcast_ref::<gtk::Widget>();

    // Ensure first 2 system chips are visible inside tags_scroll.
    let flow_pt = sys_flow
        .compute_point(sc_w, &gtk::graphene::Point::zero())
        .unwrap();
    let vadj = tags_scroll.vadjustment();
    if flow_pt.y() + (sys_flow.height() as f32) > sc_w.height() as f32 {
        let target = (vadj.value() + f64::from(flow_pt.y()) - 40.0)
            .clamp(vadj.lower(), (vadj.upper() - vadj.page_size()).max(0.0));
        vadj.set_value(target);
        pump(Duration::from_millis(20));
    }

    let b0 = sys_chips[0].compute_bounds(sc_w).unwrap();
    let b1 = sys_chips[1].compute_bounds(sc_w).unwrap();
    let flow_b = sys_flow.compute_bounds(sc_w).unwrap();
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
    pump(Duration::from_millis(20));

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
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(30));

    // 1. System section starts expanded with system chips loaded.
    let sys_exp = named_widget(&side.inspector, "system-tags-expander")
        .downcast::<gtk::Expander>()
        .expect("system expander must exist");
    assert!(sys_exp.is_expanded());
    let sys_box = sys_exp.child().expect("system child must exist");
    let sys_chips: Vec<_> = descendants(&sys_box)
        .into_iter()
        .filter(|w| w.has_css_class("tag-chip"))
        .collect();
    assert!(!sys_chips.is_empty(), "system tags must load on start");
    assert!(sys_chips[0].is_mapped());

    // 2. Focus mode shows expanded selected-tags expander with counts.
    let album = parse_tag("album:holiday").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let kind = parse_tag("item_kind:file").unwrap();
    let attached = vec![(album, 1), (todo, 1), (kind, 1)];
    side.set_focused(true);
    side.show_inspector(1, attached.clone(), 1);
    pump(Duration::from_millis(30));

    let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
    let tags_exp = named_widget(&tags_frame, "selected-tags-expander")
        .downcast::<gtk::Expander>()
        .expect("selected tags expander must exist");
    assert!(tags_exp.is_expanded());
    let tags_lbl = tags_exp.label().unwrap_or_default();
    assert!(tags_lbl.contains("1 件") && tags_lbl.contains("3"));

    // 3. Collapsing unmaps attached chips, keeps #side-add-attach mapped.
    tags_exp.set_expanded(false);
    pump(Duration::from_millis(20));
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
    pump(Duration::from_millis(20));
    let add_attach = named_widget(&tags_frame, "side-add-attach");
    assert!(add_attach.is_visible() && add_attach.is_mapped());
    assert!(add_attach.is_ancestor(&tags_frame));
    assert!(!add_attach.is_ancestor(&exp_body));

    // 4. Drag over visible tags skips collapsed attached chips.
    finder_entry.set_text("");
    side.show_inspector(1, attached.clone(), 1);
    pump(Duration::from_millis(20));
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
    pump(Duration::from_millis(20));
    assert!(lib_chip.has_css_class("tag-chip-selected"));
    assert!(!attached_todo.has_css_class("tag-chip-selected"));

    // 5. Type mode reuses #selected-tags-expander and keeps heading.
    tags_exp.set_expanded(true);
    side.show_types_tab();
    side.show_inspector(1, attached, 1);
    pump(Duration::from_millis(20));
    assert!(tags_exp.is_expanded());
    let types_lbl = tags_exp.label().unwrap_or_default();
    assert!(types_lbl.contains("1 件") && types_lbl.contains("3"));
    tags_exp.set_expanded(false);
    pump(Duration::from_millis(10));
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
        let provider = crate::ui::dnd::provider(payload, &[]);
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
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    let todo = parse_tag("status:todo").unwrap();
    let proj = parse_tag("project:selector").unwrap();
    side.set_focused(true);
    side.show_inspector(1, vec![(todo.clone(), 1)], 1);
    pump(Duration::from_millis(30));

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
    pump(Duration::from_millis(15));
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
    pump(Duration::from_millis(15));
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
fn fixed_and_intrinsic_attributes_appear_in_selected_frame_and_system_list() {
    crate::on_gtk_thread(run_fixed_intrinsic_attributes);
}

fn run_fixed_intrinsic_attributes() {
    use ttfm::edit::QueryType;
    use AlwaysConfirm as Yes;

    let (ctx, overlay, _seen) = setup_mutable();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    let item = ctx.db.items("name:main.rs").unwrap()[0].clone();
    let all_tags = item_all_tags(&item);
    let has_type =
        |t: &str| all_tags.iter().any(|tag| tag.tag_type().as_str() == t);
    for req in ["item_id", "item_kind", "origin", "rank", "size", "mtime"] {
        assert!(has_type(req), "missing {req} in {all_tags:?}");
    }
    let mut texts: Vec<String> =
        all_tags.iter().map(|t| t.to_string()).collect();
    texts.sort();
    let mut dedup = texts.clone();
    dedup.dedup();
    assert_eq!(texts.len(), dedup.len(), "duplicate tags in item_all_tags");

    let counts: Vec<(TypedTag, usize)> =
        all_tags.iter().cloned().map(|t| (t, 1)).collect();
    side.set_focused(true);
    side.show_inspector(1, counts, 1);
    pump(Duration::from_millis(30));

    let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
    let chip_by_prefix = |prefix: &str| -> gtk::Widget {
        descendants(&tags_frame)
            .into_iter()
            .find(|w| {
                (w.has_css_class("tag-chip")
                    || w.has_css_class("tag-chip-forbidden"))
                    && w.tooltip_text().is_some_and(|t| t.starts_with(prefix))
            })
            .unwrap_or_else(|| panic!("missing chip {prefix}"))
    };

    for prefix in ["item_kind:", "origin:", "size:"] {
        let chip = chip_by_prefix(prefix);
        assert!(
            chip.has_css_class("tag-chip-forbidden"),
            "{prefix} must have tag-chip-forbidden"
        );
        right_click_widget(&chip);
        pump(Duration::from_millis(15));
        let labels = panel_button_labels(&overlay);
        assert!(
            !labels.contains(&"タグを外す".to_string()),
            "{prefix} menu must omit untag: {labels:?}"
        );
        ctx.panel.close();
    }
    let item_id_chip = chip_by_prefix("item_id:");
    assert!(item_id_chip.has_css_class("tag-chip"));
    assert!(!item_id_chip.has_css_class("tag-chip-unremovable"));
    assert!(!item_id_chip.has_css_class("tag-chip-forbidden"));
    right_click_widget(&item_id_chip);
    pump(Duration::from_millis(15));
    let id_labels = panel_button_labels(&overlay);
    assert!(
        !id_labels.contains(&"タグを編集".to_string()),
        "item_id: menu must omit edit: {id_labels:?}"
    );
    assert!(
        id_labels.contains(&"タグを外す".to_string()),
        "item_id: menu must include untag: {id_labels:?}"
    );
    ctx.panel.close();

    let path_chip = chip_by_prefix("path:");
    assert!(path_chip.has_css_class("tag-chip"));
    assert!(!path_chip.has_css_class("tag-chip-unremovable"));
    assert!(!path_chip.has_css_class("tag-chip-forbidden"));
    right_click_widget(&path_chip);
    pump(Duration::from_millis(15));
    let path_labels = panel_button_labels(&overlay);
    assert_eq!(path_labels.first().map(String::as_str), Some("タグを編集"));
    assert!(
        path_labels.contains(&"タグを外す".to_string()),
        "path: menu must include untag: {path_labels:?}"
    );
    ctx.panel.close();

    let mtime_chip = chip_by_prefix("mtime:");
    assert!(mtime_chip.has_css_class("tag-chip"));
    assert!(mtime_chip.has_css_class("tag-chip-unremovable"));
    assert!(!mtime_chip.has_css_class("tag-chip-forbidden"));
    right_click_widget(&mtime_chip);
    pump(Duration::from_millis(15));
    let mtime_labels = panel_button_labels(&overlay);
    assert_eq!(mtime_labels.first().map(String::as_str), Some("タグを編集"));
    assert!(
        !mtime_labels.contains(&"タグを外す".to_string()),
        "mtime: menu must omit untag: {mtime_labels:?}"
    );
    ctx.panel.close();
    let rank_chip = chip_by_prefix("rank:");
    assert!(rank_chip.has_css_class("tag-chip"));
    assert!(!rank_chip.has_css_class("tag-chip-forbidden"));

    side.show_types_tab();
    side.show_inspector(
        1,
        all_tags.iter().cloned().map(|t| (t, 1)).collect(),
        1,
    );
    pump(Duration::from_millis(20));
    let types_frame = named_widget(&side.inspector, "selected-tags-frame");
    let type_labels = visible_label_texts(&types_frame);
    for req in ["item_id", "item_kind", "origin", "rank", "size", "mtime"] {
        assert!(
            type_labels.iter().any(|l| l.starts_with(req)),
            "missing type {req} in {type_labels:?}"
        );
    }

    let mut sys_texts = Vec::new();
    let mut cursor = Some(TagCursor::default());
    while let Some(at) = cursor {
        let page = ctx.db.system_tag_page(&TagFilter::default(), at);
        sys_texts.extend(page.entries.iter().map(|t| t.to_string()));
        cursor = page.next;
    }
    assert!(sys_texts.contains(&"item_kind:file".to_string()));
    assert!(sys_texts.contains(&"origin:file".to_string()));
    assert!(sys_texts.contains(&"rank:0".to_string()));
    assert!(sys_texts.iter().any(|s| s.starts_with("item_id:")));
    assert!(sys_texts.iter().any(|s| s.starts_with("size:")));
    assert!(sys_texts.iter().any(|s| s.starts_with("mtime:")));

    let mut yes = Yes;
    ctx.db
        .edit("name:main.rs", Some("rank:5"), QueryType::Tag, &mut yes)
        .unwrap();
    let rank_page = ctx
        .db
        .system_tag_page(&TagFilter::new("rank", ""), TagCursor::default());
    let ranks: Vec<String> =
        rank_page.entries.iter().map(|t| t.to_string()).collect();
    assert!(ranks.contains(&"rank:0".to_string()), "{ranks:?}");
    assert!(ranks.contains(&"rank:5".to_string()), "{ranks:?}");
}

#[test]
fn drop_targets_reject_disallowed_payloads_before_drop() {
    crate::on_gtk_thread(run_drop_targets_pre_accept);
}

fn run_drop_targets_pre_accept() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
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
    crate::on_gtk_thread(run_type_chips_and_tab_finder_dnd);
}

fn run_type_chips_and_tab_finder_dnd() {
    use relm4::gtk::glib::translate::ToGlibPtr;

    let emit_drop = |widget: &gtk::Widget, payload: Payload| {
        let provider = crate::ui::dnd::provider(payload, &[]);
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

    let (ctx, overlay, seen) = setup_mutable();
    let todo_extra = parse_tag("status:todo_extra").unwrap();
    assert!(ctx.db.create_tag(&todo_extra).unwrap());
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(25));

    // 1. Type chips render with trailing colon and without strategy hints.
    side.show_types_tab();
    pump(Duration::from_millis(25));
    let type_labels: Vec<gtk::Label> = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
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
    pump(Duration::from_millis(20));
    drain(&seen);
    emit_drop(&type_toggle, tag_lib.clone());
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::Dropped(p, Zone::SideTypeTab) if *p == tag_lib
    )));
    let cut_single = extract_cut_types(&tag_lib).unwrap();
    let cut_id_1 = side.add_cut_types(cut_single).unwrap();
    pump(Duration::from_millis(25));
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
    pump(Duration::from_millis(25));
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
    pump(Duration::from_millis(25));
    let filtered_types: Vec<gtk::Label> =
        descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .collect();
    assert_eq!(filtered_types[0].label(), "name:");
    assert!(filtered_types[0].has_css_class("tag-chip-exact"));
    let filename_chip = filtered_types
        .iter()
        .find(|l| l.label() == "filename:")
        .expect("filename: partial match must appear");
    assert!(!filename_chip.has_css_class("tag-chip-exact"));
    assert!(!filename_chip.has_css_class("tag-chip-indirect"));

    finder_entry.set_text("todo");
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(25));
    let indirect_status = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .find(|l| l.label() == "status:")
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
    pump(Duration::from_millis(25));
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
    pump(Duration::from_millis(25));
    assert_eq!(side.tab(), SideTab::Types);
    assert_eq!(finder_entry.text(), "status:todo");

    side.show_tags_tab();
    pump(Duration::from_millis(25));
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
    pump(Duration::from_millis(25));
    let frame = named_widget(&side.inspector, "selected-tags-frame");
    let frame_todo = find_tag_chip(&side.inspector, "status:todo");
    assert!(frame_todo.is_ancestor(&frame));
    assert!(frame_todo.has_css_class("tag-chip-exact"));
}

#[test]
fn type_tab_scissors_icon_and_badge_preview_follow_tag_drags() {
    crate::on_gtk_thread(run_type_tab_scissors_and_preview);
}

fn run_type_tab_scissors_and_preview() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);
    pump(Duration::from_millis(25));

    let type_toggle = named_widget(&side.inspector, "side-type-toggle");
    let stack = descendants(&type_toggle)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Stack>().ok())
        .expect("type toggle stack must exist");
    assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
    assert!(!type_toggle.has_css_class("side-type-scissors"));

    let before = type_toggle.compute_bounds(&side.inspector).unwrap();

    let todo = parse_tag("status:todo").unwrap();
    let badge = gtk::Label::new(Some("status:todo"));
    set_active_badge(Some((badge.clone(), "status:todo".into())));
    set_active_drag(Some(Payload::Tag(todo.clone(), Origin::Library)));
    assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
    assert!(type_toggle.has_css_class("side-type-scissors"));
    pump(Duration::from_millis(10));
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
    pump(Duration::from_millis(10));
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
    assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
    assert!(!type_toggle.has_css_class("side-type-scissors"));

    set_active_drag(Some(Payload::Items(vec![ItemId::Stored(1)])));
    assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));

    set_active_drag(None);
    assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));

    let toggle_btn = type_toggle
        .clone()
        .downcast::<gtk::ToggleButton>()
        .expect("side-type-toggle must be ToggleButton");
    toggle_btn.set_active(true);
    assert_eq!(stack.visible_child_name().as_deref(), Some("icon-on"));
    set_active_drag(Some(Payload::Tag(
        parse_tag("status:todo").unwrap(),
        Origin::Library,
    )));
    assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
    set_active_drag(None);
    assert_eq!(stack.visible_child_name().as_deref(), Some("icon-on"));
}

#[test]
fn stage_pinned_items_auto_demote_on_drop_and_query_apply() {
    crate::on_gtk_thread(run_stage_pinned_auto_demote);
}

fn run_stage_pinned_auto_demote() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.stage));
    let _win = crate::test_window(900, 220, &overlay);

    let mut shelf = StageShelf::default();
    let tag = parse_tag("project:selector").unwrap();
    let pin_id = shelf
        .push_explicit(Staged::single_tag(tag.clone()))
        .unwrap();
    shelf.record_temp(Staged::single_type(TagType::from("status")));
    side.show_stage(&shelf, false);
    pump(Duration::from_millis(25));

    let chips = stage_chip_buttons(&side.stage);
    assert_eq!(chips.len(), 2);

    // Pinned chip "アイテムとして表示" emits SetQuery + DemoteStage.
    right_click_widget(chips[0].upcast_ref());
    pump(Duration::from_millis(20));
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
    pump(Duration::from_millis(20));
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

#[test]
fn focus_card_shows_type_properties_only_for_tag_and_type_definitions() {
    crate::on_gtk_thread(run_focus_card_type_properties);
}

fn run_focus_card_type_properties() {
    use ttfm::edit::QueryType;
    use AlwaysConfirm as Yes;

    let (ctx, overlay, _seen) = setup_mutable();
    let items_ui = Items::new(&ctx);
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(900, 600, &overlay);

    let prop_badges = || -> Option<Vec<String>> {
        let props = descendants(items_ui.root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-type-props")?;
        let labels = descendants(&props)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.label().to_string())
            .collect();
        Some(labels)
    };

    let size_item = virtual_type_item(&TagType::from("size"));
    items_ui.show(false, false, &[size_item], None, None);
    pump(Duration::from_millis(20));
    assert_eq!(
        prop_badges().as_deref(),
        Some(
            [
                "戦略: 編集不可".to_string(),
                "区分: 組み込み".to_string(),
                "型: integer".to_string(),
            ]
            .as_slice()
        )
    );

    let filename_item = virtual_type_item(&TagType::from("filename"));
    items_ui.show(false, false, &[filename_item], None, None);
    pump(Duration::from_millis(20));
    assert_eq!(
        prop_badges().as_deref(),
        Some(
            [
                "戦略: Relocate".to_string(),
                "区分: 組み込み".to_string(),
                "型: string".to_string(),
            ]
            .as_slice()
        )
    );

    let proj_item = virtual_type_item(&TagType::from("project"));
    items_ui.show(false, false, std::slice::from_ref(&proj_item), None, None);
    pump(Duration::from_millis(20));
    assert_eq!(
        prop_badges().as_deref(),
        Some(
            [
                "戦略: Append".to_string(),
                "区分: ユーザー定義".to_string(),
                "型: string".to_string(),
            ]
            .as_slice()
        )
    );

    let mut yes = Yes;
    ctx.db
        .edit(
            "type:project",
            Some("strategy:replace"),
            QueryType::Tag,
            &mut yes,
        )
        .unwrap();
    let proj_updated = ctx
        .db
        .find_type_item(&TagType::from("project"))
        .unwrap_or(proj_item);
    items_ui.show(false, false, &[proj_updated], None, None);
    pump(Duration::from_millis(20));
    let updated_badges = prop_badges().unwrap();
    assert!(updated_badges.contains(&"戦略: Replace".to_string()));
    assert!(updated_badges.contains(&"区分: ユーザー定義".to_string()));

    let tag_item = virtual_tag_item(&parse_tag("status:todo").unwrap());
    items_ui.show(false, false, &[tag_item], None, None);
    pump(Duration::from_millis(20));
    let tag_badges = prop_badges().unwrap();
    assert!(tag_badges.contains(&"戦略: Append".to_string()));
    assert!(tag_badges.contains(&"区分: ユーザー定義".to_string()));

    let file_item = ctx.db.items("name:main.rs").unwrap()[0].clone();
    items_ui.show(false, false, &[file_item], None, None);
    pump(Duration::from_millis(20));
    assert_eq!(prop_badges(), None);

    let type_stack = vec![
        virtual_type_item(&TagType::from("project")),
        virtual_type_item(&TagType::from("status")),
    ];
    items_ui.show(false, false, &type_stack, None, None);
    pump(Duration::from_millis(20));
    assert_eq!(prop_badges(), None);
}
