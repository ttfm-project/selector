use super::*;

#[test]
fn right_pane_finder_shows_filter_frame_pin_ghost_and_auto_clears() {
    crate::on_gtk_thread(run_right_pane_finder_ux);
}

fn run_right_pane_finder_ux() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    let finder_box = descendants(side.inspector.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("finder-box"))
        .expect("finder box must exist");
    let pin_btn = named_widget(&finder_box, "finder-pin")
        .downcast::<gtk::ToggleButton>()
        .expect("finder pin toggle must exist");
    assert_eq!(pin_btn.icon_name().as_deref(), Some("view-pin-symbolic"));
    assert_eq!(pin_btn.tooltip_text().as_deref(), Some("絞り込みを固定"));
    let entries: Vec<gtk::Entry> = descendants(&finder_box)
        .into_iter()
        .filter(|w| w.has_css_class("finder-entry"))
        .filter_map(|w| w.downcast::<gtk::Entry>().ok())
        .collect();
    assert_eq!(entries.len(), 1);
    let finder_entry = &entries[0];
    assert!(!descendants(&finder_box).into_iter().any(|w| {
        w.downcast::<gtk::Button>().ok().is_some_and(|b| {
            b.icon_name().as_deref() == Some("edit-clear-symbolic")
        })
    }));

    let filter_frame = named_widget(&side.inspector, "side-filter-frame");
    let filter_heading = named_widget(&side.inspector, "side-filter-heading")
        .downcast::<gtk::Label>()
        .unwrap();
    let type_toggle = named_widget(&side.inspector, "side-type-toggle");
    let trash_btn = named_widget(&side.inspector, "side-trash-button");
    let header_row = filter_frame
        .first_child()
        .and_downcast::<gtk::Box>()
        .expect("filter_frame first child must be header row");
    assert_eq!(header_row.first_child().as_ref(), Some(&type_toggle));
    assert_eq!(header_row.last_child().as_ref(), Some(&trash_btn));
    assert!(!descendants(side.stage.upcast_ref())
        .into_iter()
        .any(|w| w.widget_name() == "side-trash-button"));
    let cut_frame = named_widget(&side.inspector, "cut-types-frame");

    assert!(!finder_box.has_css_class("finder-active"));
    assert!(!filter_frame.has_css_class("filter-results-frame"));
    assert!(!filter_heading.is_visible());

    let attached = vec![
        (parse_tag("status:todo").unwrap(), 1),
        (parse_tag("status:done").unwrap(), 1),
        (parse_tag("project:selector").unwrap(), 1),
    ];
    side.apply_finder_filter("status:todo");
    side.show_inspector(1, attached.clone(), 1);
    pump(Duration::from_millis(20));

    assert!(finder_box.has_css_class("finder-active"));
    assert!(filter_frame.has_css_class("filter-results-frame"));
    assert!(filter_heading.is_visible());
    assert_eq!(filter_heading.label(), "絞り込み中: status:todo");
    let exp = named_widget(&side.inspector, "selected-tags-expander")
        .downcast::<gtk::Expander>()
        .unwrap();
    let exp_lbl = exp.label().unwrap_or_default();
    assert!(exp_lbl.contains("1/3"), "{exp_lbl}");
    assert!(exp_lbl.contains("絞込中"), "{exp_lbl}");

    side.show_types_tab();
    side.apply_finder_filter("status:");
    side.add_cut_types(vec![TagType::from("project")]).unwrap();
    side.show_inspector(1, attached, 1);
    pump(Duration::from_millis(20));

    assert!(filter_frame.has_css_class("filter-results-frame"));
    assert!(filter_heading.is_visible());
    assert_eq!(filter_heading.label(), "絞り込み中: status:");
    assert!(!cut_frame.is_ancestor(&filter_frame));

    // Ghost re-entry uses EventControllerFocus and blank-click unfocus.
    let ctrls = finder_entry.observe_controllers();
    let has_focus_ctrl = (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .any(|c| c.is::<gtk::EventControllerFocus>());
    assert!(has_focus_ctrl);

    let click_blank_in_inspector = || {
        let ctrls = side.inspector.observe_controllers();
        let click = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
            .find(|c| {
                c.button() == 0
                    && c.propagation_phase() == gtk::PropagationPhase::Capture
            })
            .expect("inspector must have capture unfocus GestureClick");
        let pt = filter_frame
            .compute_point(
                &side.inspector,
                &gtk::graphene::Point::new(
                    12.0,
                    (filter_frame.height() - 12).max(40) as f32,
                ),
            )
            .unwrap();
        click.emit_by_name::<()>(
            "pressed",
            &[&1i32, &f64::from(pt.x()), &f64::from(pt.y())],
        );
    };

    assert!(crate::pump_until(Duration::from_millis(120), || {
        crate::ui::focused_within(finder_entry)
    }));
    assert_eq!(finder_entry.text(), "status:");
    assert_eq!(finder_entry.position(), 7);
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("*"));
    assert!(side.has_finder_filter());
    assert!(filter_frame.has_css_class("filter-results-frame"));

    click_blank_in_inspector();
    assert!(crate::pump_until(Duration::from_millis(120), || {
        !crate::ui::focused_within(finder_entry)
    }));
    assert_eq!(finder_entry.text(), "status:");
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("*"));

    assert!(!crate::ui::focused_within(finder_entry));
    assert!(finder_entry.grab_focus());
    assert!(crate::pump_until(Duration::from_millis(120), || {
        crate::ui::focused_within(finder_entry)
    }));
    assert_eq!(finder_entry.text(), "");
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("status:"));
    assert!(side.has_finder_filter());
    assert!(filter_frame.has_css_class("filter-results-frame"));
    finder_entry.set_text("proj");
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("*"));
    pump(Duration::from_millis(280));
    side.show_inspector(1, Vec::new(), 1);
    assert_eq!(filter_heading.label(), "絞り込み中: proj");

    click_blank_in_inspector();
    assert!(crate::pump_until(Duration::from_millis(120), || {
        !crate::ui::focused_within(finder_entry)
    }));
    assert!(!crate::ui::focused_within(finder_entry));
    assert!(finder_entry.grab_focus());
    assert!(crate::pump_until(Duration::from_millis(120), || {
        crate::ui::focused_within(finder_entry)
    }));
    assert!(side.backspace_finder_kind_ghost_for_test());
    side.show_inspector(0, Vec::new(), 1);
    assert!(!side.has_finder_filter());
    assert!(!finder_box.has_css_class("finder-active"));
    assert!(!filter_frame.has_css_class("filter-results-frame"));

    // Unpinned auto-clears; pinned stays; unpinning clears immediately.
    side.show_tags_tab();
    side.apply_finder_filter("status:todo");
    side.show_inspector(0, Vec::new(), 1);
    assert!(!side.is_finder_pinned());
    assert!(side.clear_finder_if_unpinned());
    side.show_inspector(0, Vec::new(), 1);
    assert!(!side.has_finder_filter());
    assert!(!filter_frame.has_css_class("filter-results-frame"));

    side.apply_finder_filter("status:todo");
    side.show_inspector(0, Vec::new(), 1);
    pin_btn.set_active(true);
    assert!(side.is_finder_pinned());
    assert!(pin_btn.has_css_class("finder-pinned"));
    assert_eq!(pin_btn.icon_name().as_deref(), Some("edit-clear-symbolic"));
    assert_eq!(
        pin_btn.tooltip_text().as_deref(),
        Some("固定を解除してクリア")
    );
    assert!(!side.clear_finder_if_unpinned());
    assert!(side.has_finder_filter());

    pin_btn.set_active(false);
    side.show_inspector(0, Vec::new(), 1);
    assert!(!side.is_finder_pinned());
    assert!(!side.has_finder_filter());
    assert_eq!(pin_btn.icon_name().as_deref(), Some("view-pin-symbolic"));
    assert_eq!(pin_btn.tooltip_text().as_deref(), Some("絞り込みを固定"));
    assert_eq!(finder_entry.text(), "");
}

#[test]
fn right_pane_type_mode_reuses_filtered_results_and_paginates_over_twenty() {
    crate::on_gtk_thread(run_right_pane_type_pagination);
}

fn run_right_pane_type_pagination() {
    let (ctx, overlay, _seen) = setup_mutable();
    for index in 0..25 {
        let tag = parse_tag(&format!("p{index:02}:hit")).unwrap();
        assert!(ctx.db.create_tag(&tag).unwrap());
    }
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    side.apply_finder_filter("hit");
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(25));

    let filter_frame = named_widget(&side.inspector, "side-filter-frame");
    let sys_exp = named_widget(&side.inspector, "system-tags-expander");
    let user_type_labels = || {
        descendants(&filter_frame)
            .into_iter()
            .filter(|w| {
                w.is_visible()
                    && w.has_css_class("tag-chip")
                    && !w.is_ancestor(&sys_exp)
            })
            .filter_map(|w| {
                w.downcast_ref::<gtk::Label>().cloned().or_else(|| {
                    w.downcast_ref::<gtk::Box>().and_then(|b| {
                        b.first_child()
                            .and_then(|c| c.downcast::<gtk::Label>().ok())
                    })
                })
            })
            .map(|l| l.label().to_string())
            .collect::<Vec<_>>()
    };
    let user_more_btn = || {
        descendants(&filter_frame)
            .into_iter()
            .filter(|w| !w.is_ancestor(&sys_exp))
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| b.label().as_deref() == Some("さらに表示"))
            .expect("user さらに表示 button must exist")
    };

    side.show_types_tab();
    pump(Duration::from_millis(25));

    assert_eq!(user_type_labels().len(), TAG_PAGE);
    assert!(user_more_btn().is_visible());

    side.load_more(TagList::User);
    pump(Duration::from_millis(25));

    let loaded = user_type_labels();
    assert_eq!(loaded.len(), 25, "{loaded:?}");
    assert!(!user_more_btn().is_visible());

    side.show_tags_tab();
    pump(Duration::from_millis(25));

    let tag_labels = user_type_labels();
    assert_eq!(tag_labels.len(), TAG_PAGE);
    assert!(
        tag_labels.iter().all(|l| l.ends_with(":hit")),
        "{tag_labels:?}"
    );
}

#[test]
fn right_pane_trash_drag_feedback_and_library_deletion() {
    crate::on_gtk_thread(run_trash_drag_feedback_and_library_deletion);
}

fn run_trash_drag_feedback_and_library_deletion() {
    use ttfm::edit::QueryType;
    use AlwaysConfirm as Yes;

    let (ctx, overlay, _seen) = setup_mutable();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 680, &overlay);

    let trash_btn = named_widget(&side.inspector, "side-trash-button");
    let forbidden = named_widget(&trash_btn, "trash-forbidden-icon");

    assert!(!trash_btn.has_css_class("trash-drop-ready"));
    assert!(!trash_btn.has_css_class("trash-drop-forbidden"));
    assert!(!forbidden.is_visible());

    side.show_stage(&StageShelf::default(), true);
    assert!(trash_btn.has_css_class("trash-active"));

    set_focus_active(true);
    let ready = [
        Payload::Items(vec![ItemId::Stored(1)]),
        Payload::Tag(parse_tag("project:selector").unwrap(), Origin::Library),
        Payload::Type(TagType::from("project"), Origin::Library),
        Payload::StagedItems(1, vec![ItemId::Stored(1)]),
        Payload::Tag(parse_tag("status:todo").unwrap(), Origin::Inspector),
        Payload::Tag(parse_tag("path:/tmp/a").unwrap(), Origin::Inspector),
    ];
    for payload in ready {
        set_active_drag(Some(payload.clone()));
        assert!(trash_btn.has_css_class("trash-drop-ready"), "{payload:?}");
        assert!(
            !trash_btn.has_css_class("trash-drop-forbidden"),
            "{payload:?}"
        );
        assert!(!forbidden.is_visible(), "{payload:?}");
    }

    let blocked = [
        Payload::Tag(parse_tag("size:10").unwrap(), Origin::Library),
        Payload::Tag(parse_tag("name:foo").unwrap(), Origin::Library),
        Payload::Tag(parse_tag("tag:*").unwrap(), Origin::Library),
        Payload::Type(TagType::from("size"), Origin::Library),
        Payload::Type(TagType::from("name"), Origin::Library),
        Payload::Tag(
            TypedTag::new(SType::Mtime, 1_700_000_000_i64),
            Origin::Inspector,
        ),
        Payload::Query("status:todo".into()),
        Payload::Favorite(0),
    ];
    for payload in blocked {
        set_active_drag(Some(payload.clone()));
        assert!(
            trash_btn.has_css_class("trash-drop-forbidden"),
            "{payload:?}"
        );
        assert!(!trash_btn.has_css_class("trash-drop-ready"), "{payload:?}");
        assert!(forbidden.is_visible(), "{payload:?}");
    }

    set_active_drag(None);
    set_focus_active(false);
    assert!(!trash_btn.has_css_class("trash-drop-ready"));
    assert!(!trash_btn.has_css_class("trash-drop-forbidden"));
    assert!(!forbidden.is_visible());
    assert!(trash_btn.has_css_class("trash-active"));

    // End-to-end Library Tag & Type deletion on Db.
    let del_tag = parse_tag("deltag:alpha").unwrap();
    assert!(ctx.db.create_tag(&del_tag).unwrap());
    let first_item = ctx
        .db
        .items("item_kind:file")
        .unwrap()
        .into_iter()
        .next()
        .expect("sample item");
    ctx.db
        .edit(
            &format!("item_id:{}", first_item.id.as_i64()),
            Some("deltag:alpha"),
            QueryType::Tag,
            &mut Yes,
        )
        .unwrap();
    let sum = ctx.db.plan_delete_tags(&[del_tag.clone()]).unwrap();
    assert_eq!(sum.affected_items, 1);
    assert_eq!(sum.stored_tag_defs, 1);
    ctx.db.delete_library_tags(&[del_tag.clone()]).unwrap();
    assert!(ctx.db.items("deltag:alpha").unwrap().is_empty());
    assert!(ctx.db.find_tag_item(&del_tag).is_none());
    let user_tags = ctx
        .db
        .user_tag_page(&TagFilter::parse("deltag:alpha"), TagCursor::default())
        .entries;
    assert!(user_tags.is_empty());

    let del_type = TagType::from("delkind");
    let tk1 = parse_tag("delkind:one").unwrap();
    let tk2 = parse_tag("delkind:two").unwrap();
    assert!(ctx.db.create_type(&del_type).unwrap());
    assert!(ctx.db.create_tag(&tk2).unwrap());
    ctx.db
        .edit(
            &format!("item_id:{}", first_item.id.as_i64()),
            Some("delkind:one"),
            QueryType::Tag,
            &mut Yes,
        )
        .unwrap();
    let tsum = ctx.db.plan_delete_types(&[del_type.clone()]).unwrap();
    assert_eq!(tsum.affected_items, 1);
    assert_eq!(tsum.stored_tag_defs, 1);
    assert_eq!(tsum.stored_type_defs, 1);
    ctx.db.delete_library_types(&[del_type.clone()]).unwrap();
    assert!(ctx.db.items("delkind:*").unwrap().is_empty());
    assert!(!ctx.db.knows_type(&del_type));
    let kind_tags = ctx
        .db
        .user_tag_page(&TagFilter::parse("delkind:"), TagCursor::default())
        .entries;
    assert!(kind_tags.is_empty());
    let kind_types = ctx
        .db
        .type_entry_page(
            true,
            &TagFilter::parse("delkind"),
            TagCursor::default(),
        )
        .entries;
    assert!(kind_types.is_empty());
    assert!(ctx.db.find_tag_item(&tk1).is_none());
    assert!(ctx.db.find_tag_item(&tk2).is_none());
}

#[test]
fn delete_preview_mode_shows_top_bar_locks_right_pane_and_cancels_outside() {
    crate::on_gtk_thread(run_delete_preview_mode_ux);
}

fn run_delete_preview_mode_ux() {
    let (ctx, overlay, seen) = setup();
    let items = Items::new(&ctx);
    let side = Side::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let outside = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let outside_btn = gtk::Button::with_label("outside");
    outside.append(&outside_btn);
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    center.append(&items.root);
    center.append(&side.stage);
    root.append(&outside);
    root.append(&center);
    root.append(&side.inspector);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(960, 680, &overlay);

    let sample = ctx.db.items("item_kind:file").unwrap()[0].clone();
    items.show_delete_preview(Some((
        DeleteBannerIcon::Tags,
        "選択した 4 件のアイテムから project:selector を除去",
        "対象アイテム: 4 件 / 定義削除: 0 件\
             （project:selector タグは完全に消去されます）",
        true,
    )));
    items.show(false, false, &[sample.clone()], Some(false), None);
    pump(Duration::from_millis(20));

    let bar = named_widget(&items.root, "delete-preview-bar");
    assert!(bar.is_visible());
    assert!(bar.margin_end() >= 8);
    assert_eq!(items.root.first_child().as_ref(), Some(&bar));
    let confirm = named_widget(&bar, "delete-preview-confirm")
        .downcast::<gtk::Button>()
        .unwrap();
    let cancel = named_widget(&bar, "delete-preview-cancel")
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(confirm.has_css_class("destructive-action"));

    items.show_delete_preview(Some((
        DeleteBannerIcon::Tags,
        "選択した 4 件のアイテムから project:selector を除去",
        "対象アイテム: 4 件 / 定義削除: 0 件\
             （project:selector タグは完全に消去されます）",
        true,
    )));
    assert!(confirm.is_ancestor(&bar));
    assert!(cancel.is_ancestor(&bar));

    let focus_card = descendants(&items.root.clone().upcast())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .expect("focus card must exist");
    let card_labels: Vec<String> = descendants(&focus_card)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .filter_map(|b| button_text(&b))
        .collect();
    assert!(card_labels.iter().any(|l| l == "編集"));
    assert!(card_labels.iter().any(|l| l == "閉じる"));
    assert!(!card_labels.iter().any(|l| l == "削除"));
    assert!(descendants(&focus_card)
        .into_iter()
        .all(|w| w.widget_name() != "focus-stage-pin"));

    drain(&seen);
    confirm.emit_clicked();
    cancel.emit_clicked();
    let msgs = drain(&seen);
    assert!(msgs.iter().any(|m| matches!(m, Msg::ConfirmDeletePreview)));
    assert!(msgs.iter().any(|m| matches!(m, Msg::CancelDeletePreview)));

    // Right-pane read-only preview state keeps search/view & blocks edits.
    side.apply_finder_filter("newtag:demo");
    side.set_preview_readonly(true);
    assert!(side.inspector.has_css_class("side-preview-readonly"));
    assert!(is_drag_blocked());
    side.show_inspector(0, Vec::new(), 1);
    side.show_stage(&StageShelf::default(), true);
    pump(Duration::from_millis(20));
    let trash_btn = named_widget(&side.inspector, "side-trash-button");
    assert!(trash_btn.has_css_class("trash-active"));
    assert!(!named_widget(&side.inspector, "side-add-tag").is_visible());
    assert!(!named_widget(&side.inspector, "side-add-type").is_visible());
    assert!(!named_widget(&side.inspector, "side-add-attach").is_visible());

    side.show_types_tab();
    pump(Duration::from_millis(20));
    assert_eq!(side.tab(), SideTab::Types);
    side.show_tags_tab();
    side.apply_finder_filter("status:todo");
    pump(Duration::from_millis(20));
    assert_eq!(side.tab(), SideTab::Tags);

    let user_chip =
        descendants(&named_widget(&side.inspector, "side-filter-frame"))
            .into_iter()
            .find(|w| {
                w.has_css_class("tag-chip")
                    && w.is_visible()
                    && !w.is::<gtk::Button>()
            })
            .expect("visible library chip must exist");
    right_click_widget(&user_chip);
    pump(Duration::from_millis(20));
    let panel = floating_panel(&overlay);
    let menu_labels: Vec<String> = descendants(panel.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .filter_map(|b| b.label().map(|s| s.to_string()))
        .collect();
    assert_eq!(menu_labels, vec!["フォーカス", "コピー"]);
    ctx.panel.close();

    // Preview outside-click area check.
    assert!(is_click_inside_preview_area(
        Some(items.root.upcast_ref()),
        &items.root,
        &side.inspector,
        &ctx.panel,
    ));
    assert!(is_click_inside_preview_area(
        Some(user_chip.upcast_ref()),
        &items.root,
        &side.inspector,
        &ctx.panel,
    ));
    let panel_btn = gtk::Button::with_label("panel");
    ctx.panel.open(&side.inspector, 0.0, 0.0, &panel_btn);
    assert!(is_click_inside_preview_area(
        Some(panel_btn.upcast_ref()),
        &items.root,
        &side.inspector,
        &ctx.panel,
    ));
    ctx.panel.close();
    assert!(!is_click_inside_preview_area(
        Some(outside_btn.upcast_ref()),
        &items.root,
        &side.inspector,
        &ctx.panel,
    ));
    assert!(!is_click_inside_preview_area(
        Some(side.stage.upcast_ref()),
        &items.root,
        &side.inspector,
        &ctx.panel,
    ));
    assert!(!is_click_inside_preview_area(
        None,
        &items.root,
        &side.inspector,
        &ctx.panel,
    ));

    // Cleanup & preview restore.
    items.show_delete_preview(None);
    items.show(false, false, &[sample], Some(false), None);
    side.set_preview_readonly(false);
    assert!(!side.inspector.has_css_class("side-preview-readonly"));
    assert!(!is_drag_blocked());
    assert!(!bar.is_visible());

    // Allowed vs blocked messages during preview.
    let todo = parse_tag("status:todo").unwrap();
    assert!(!blocked_by_delete_preview(&Msg::ConfirmDeletePreview, true));
    assert!(!blocked_by_delete_preview(&Msg::CancelDeletePreview, true));
    assert!(!blocked_by_delete_preview(&Msg::ToggleTrash, true));
    assert!(!blocked_by_delete_preview(&Msg::Escape, true));
    assert!(!blocked_by_delete_preview(
        &Msg::FocusTag(todo.clone()),
        true
    ));
    assert!(blocked_by_delete_preview(
        &Msg::SetQuery("a:1".into()),
        true
    ));
    assert!(blocked_by_delete_preview(&Msg::DeleteFocused, true));
    assert!(blocked_by_delete_preview(&Msg::CreateTag(todo), true));
    assert!(blocked_by_delete_preview(
        &Msg::Dropped(Payload::Items(vec![]), Zone::Trash),
        true,
    ));
    assert!(!blocked_by_delete_preview(
        &Msg::SetQuery("a:1".into()),
        false
    ));
}

#[test]
fn trash_checkboxes_and_unified_delete_preview_work_in_grid_and_list() {
    crate::on_gtk_thread(run_trash_checkboxes_and_unified_preview);
}

fn trash_checkbox_widgets(root: &gtk::Widget) -> Vec<gtk::Widget> {
    descendants(root)
        .into_iter()
        .filter(|w| w.widget_name() == "trash-checkbox")
        .collect()
}

fn run_trash_checkboxes_and_unified_preview() {
    let _css = ScopedCss::load();
    let (ctx, overlay, _) = setup_mutable();
    let items = Items::new(&ctx);
    overlay.set_child(Some(&items.root));
    let _win = crate::test_window(960, 680, &overlay);

    let all_files = ctx.db.items("item_kind:file").unwrap();
    assert!(all_files.len() >= 2);
    let two = all_files[..2].to_vec();
    items.set_items(&two, false);
    items.show(false, false, &[], None, None);
    pump(Duration::from_millis(30));

    // Normal mode: checkboxes exist in grid overlay top-right, hidden.
    let grid_widget = named_widget(&items.root, "items-grid-view");
    let checkboxes = trash_checkbox_widgets(&grid_widget);
    assert_eq!(checkboxes.len(), 2);
    for cb in &checkboxes {
        assert!(!cb.is_visible());
        assert!(cb.can_target());
        assert_eq!(cb.halign(), gtk::Align::End);
        assert_eq!(cb.valign(), gtk::Align::Start);
        let parent_overlay = cb
            .parent()
            .and_downcast::<gtk::Overlay>()
            .expect("grid checkbox must be overlay child");
        assert!(parent_overlay
            .child()
            .is_some_and(|c| c.has_css_class("item-card")));
    }

    // Enter unified item delete mode: checkboxes visible, pill hidden.
    items.show_delete_preview(Some((
        DeleteBannerIcon::Items,
        "選択した 0 件のアイテムを削除する",
        "削除対象: 0 件",
        false,
    )));
    items.show(false, true, &[], None, None);
    pump(Duration::from_millis(30));

    let stack = named_widget(&items.root, "items-view-stack");
    assert!(stack.has_css_class("trash-mode"));
    let pill = descendants(items.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-action-pill"))
        .expect("pill must exist");
    assert!(!pill.is_visible());

    let bar = named_widget(&items.root, "delete-preview-bar");
    let icon_box = named_widget(&bar, "delete-preview-icon");
    let confirm = named_widget(&bar, "delete-preview-confirm")
        .downcast::<gtk::Button>()
        .unwrap();
    let detail = named_widget(&bar, "delete-preview-detail")
        .downcast::<gtk::Label>()
        .unwrap();
    assert!(detail.wraps());
    assert_eq!(detail.ellipsize(), gtk::pango::EllipsizeMode::None);
    assert!(named_widget(&icon_box, "delete-preview-icon-items").is_visible());
    assert!(!named_widget(&icon_box, "delete-preview-icon-tags").is_visible());
    assert!(!named_widget(&icon_box, "delete-preview-icon-types").is_visible());
    assert!(!confirm.is_sensitive());

    for cb in trash_checkbox_widgets(&grid_widget) {
        assert!(cb.is_visible());
        assert!(!cb.has_css_class("trash-checkbox-checked"));
        let overlay = cb
            .parent()
            .and_downcast::<gtk::Overlay>()
            .expect("overlay parent");
        let card = overlay.child().expect("item card child");
        let cb_rect = cb.compute_bounds(&overlay).expect("cb bounds");
        let card_rect = card.compute_bounds(&overlay).expect("card bounds");
        let cx = cb_rect.x() + cb_rect.width() / 2.0;
        let cy = cb_rect.y() + cb_rect.height() / 2.0;
        let card_right = card_rect.x() + card_rect.width();
        assert!(
            (cx - card_right).abs() <= 1.5,
            "checkbox center x={cx} vs card right={card_right}"
        );
        assert!(
            (cy - card_rect.y()).abs() <= 1.5,
            "checkbox center y={cy} vs card top={}",
            card_rect.y()
        );
    }

    // Select first item -> only first checkbox is checked.
    items.toggle_selected(0);
    items.show(false, true, &[], None, None);
    pump(Duration::from_millis(20));
    let checked_grid: Vec<bool> = trash_checkbox_widgets(&grid_widget)
        .into_iter()
        .map(|cb| cb.has_css_class("trash-checkbox-checked"))
        .collect();
    assert_eq!(checked_grid, vec![true, false]);

    // Switch to list view -> checkbox sits at start of row before icon.
    items.show(true, true, &[], None, None);
    pump(Duration::from_millis(30));
    let col_widget = named_widget(&items.root, "items-column-view");
    let list_cbs = trash_checkbox_widgets(&col_widget);
    assert_eq!(list_cbs.len(), 2);
    for cb in &list_cbs {
        assert!(cb.is_visible());
        assert_eq!(cb.valign(), gtk::Align::Center);
        let row = cb.parent().expect("checkbox must have row parent");
        assert_eq!(row.first_child().as_ref(), Some(cb));
        let next_is_img =
            cb.next_sibling().is_some_and(|w| w.is::<gtk::Image>());
        assert!(next_is_img);
    }
    let checked_list: Vec<bool> = list_cbs
        .into_iter()
        .map(|cb| cb.has_css_class("trash-checkbox-checked"))
        .collect();
    assert_eq!(checked_list, vec![true, false]);

    // Tag & Type preview icons and select_all.
    items.select_all();
    items.show_delete_preview(Some((
        DeleteBannerIcon::Tags,
        "選択した 2 件のアイテムから demo:tag を除去",
        "対象アイテム: 2 件 / 定義削除: 1 件\
             （demo:tag タグは完全に消去されます）",
        true,
    )));
    items.show(false, true, &[], None, None);
    pump(Duration::from_millis(20));
    assert!(named_widget(&icon_box, "delete-preview-icon-tags").is_visible());
    assert!(!named_widget(&icon_box, "delete-preview-icon-items").is_visible());
    assert!(confirm.is_sensitive());
    assert!(trash_checkbox_widgets(&grid_widget)
        .into_iter()
        .all(|cb| cb.has_css_class("trash-checkbox-checked")));

    items.show_delete_preview(Some((
        DeleteBannerIcon::Types,
        "選択した 2 件のアイテムから demo: を除去",
        "対象アイテム: 2 件 / タグ定義: 1 件 / Type 定義: 1 件\
             （demo: Type は完全に消去されます）",
        true,
    )));
    assert!(named_widget(&icon_box, "delete-preview-icon-types").is_visible());
    assert!(!named_widget(&icon_box, "delete-preview-icon-tags").is_visible());

    // Partial untag keeps definition; full delete removes definition.
    let tag = parse_tag("demo:keep").unwrap();
    let kind = TagType::from("demo");
    assert!(ctx.db.create_type(&kind).unwrap());
    assert!(ctx.db.create_tag(&tag).unwrap());
    let q_two = format!(
        "item_id:{} | item_id:{}",
        two[0].id.as_i64(),
        two[1].id.as_i64(),
    );
    ctx.db
        .edit(
            &q_two,
            Some("demo:keep"),
            ttfm::edit::QueryType::Tag,
            &mut AlwaysConfirm,
        )
        .unwrap();
    let untagged = ctx
        .db
        .untag_items_tags(&[two[0].id], &[tag.clone()])
        .unwrap();
    assert_eq!(untagged, 1);
    assert_eq!(ctx.db.items("demo:keep").unwrap().len(), 1);
    assert!(ctx.db.find_tag_item(&tag).is_some());

    let del = ctx.db.delete_library_tags(&[tag.clone()]).unwrap();
    assert_eq!(del.untagged_items, 1);
    assert_eq!(del.deleted_defs, 1);
    assert!(ctx.db.find_tag_item(&tag).is_none());
}

#[test]
fn right_pane_variable_width_wrap_fits_more_chips_per_row() {
    crate::on_gtk_thread(run_variable_width_wrap_test);
}

fn run_variable_width_wrap_test() {
    let (ctx, overlay, _seen) = setup_mutable();
    for name in ["a:1", "a:2", "a:3", "a:4", "a:5"] {
        assert!(ctx.db.create_tag(&parse_tag(name).unwrap()).unwrap());
    }
    let long_tag =
        parse_tag("project:very_long_name_that_used_to_stretch_grid").unwrap();
    assert!(ctx.db.create_tag(&long_tag).unwrap());

    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(460, 620, &overlay);
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(50));

    let short_chip = find_tag_chip(&side.inspector, "a:1");
    let long_chip = find_tag_chip(
        &side.inspector,
        "project:very_long_name_that_used_to_stretch_grid",
    );
    assert!(
        short_chip.width() < long_chip.width(),
        "short={} long={}",
        short_chip.width(),
        long_chip.width()
    );

    let chips: Vec<gtk::Widget> = ["a:1", "a:2", "a:3", "a:4", "a:5"]
        .into_iter()
        .map(|name| find_tag_chip(&side.inspector, name))
        .collect();
    let row_y = chips[0]
        .compute_point(&side.inspector, &gtk::graphene::Point::zero())
        .unwrap()
        .y();
    let same_row = chips
        .iter()
        .filter(|chip| {
            let y = chip
                .compute_point(&side.inspector, &gtk::graphene::Point::zero())
                .unwrap()
                .y();
            (y - row_y).abs() < 2.0
        })
        .count();
    assert!(
        same_row >= 4,
        "expected >= 4 short chips on first row, got {same_row}"
    );
}

#[test]
fn right_pane_click_mode_toggle_clear_button_and_modifiers() {
    crate::on_gtk_thread(run_click_mode_toggle_clear_test);
}

fn run_click_mode_toggle_clear_test() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(420, 620, &overlay);
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(30));

    let type_btn = named_widget(&side.inspector, "side-type-toggle");
    let mode_btn = named_widget(&side.inspector, "side-click-mode")
        .downcast::<gtk::Button>()
        .unwrap();
    let func_btn = named_widget(&side.inspector, "side-func-mode")
        .downcast::<gtk::Button>()
        .unwrap();
    let clear_btn = named_widget(&side.inspector, "side-clear-button")
        .downcast::<gtk::Button>()
        .unwrap();

    let parent = type_btn.parent().unwrap();
    let mut order = Vec::new();
    let mut cur = parent.first_child();
    while let Some(child) = cur {
        order.push(child.widget_name().to_string());
        cur = child.next_sibling();
    }
    let type_idx = order.iter().position(|n| n == "side-type-toggle").unwrap();
    let mode_idx = order.iter().position(|n| n == "side-click-mode").unwrap();
    let func_idx = order.iter().position(|n| n == "side-func-mode").unwrap();
    let rand_idx = order
        .iter()
        .position(|n| n == "side-random-button")
        .unwrap();
    let clear_idx =
        order.iter().position(|n| n == "side-clear-button").unwrap();
    assert_eq!(mode_idx, type_idx + 1);
    assert_eq!(func_idx, mode_idx + 1);
    assert_eq!(rand_idx, func_idx + 1);
    assert_eq!(clear_idx, rand_idx + 1);
    assert_eq!(func_btn.label().as_deref(), Some("id"));

    assert_replace_mode_icon(&mode_btn);
    assert!(!mode_btn.has_css_class("click-mode-or"));
    assert!(!mode_btn.has_css_class("click-mode-and"));
    assert!(!clear_btn.is_sensitive());

    mode_btn.emit_clicked();
    assert_eq!(mode_btn.label().as_deref(), Some("|"));
    assert!(mode_btn.has_css_class("click-mode-or"));
    assert!(!mode_btn.has_css_class("click-mode-and"));

    mode_btn.emit_clicked();
    assert_eq!(mode_btn.label().as_deref(), Some("&"));
    assert!(!mode_btn.has_css_class("click-mode-or"));
    assert!(mode_btn.has_css_class("click-mode-and"));

    mode_btn.emit_clicked();
    assert_replace_mode_icon(&mode_btn);
    assert!(!mode_btn.has_css_class("click-mode-or"));
    assert!(!mode_btn.has_css_class("click-mode-and"));

    side.set_modifier_keys_for_test(true, false);
    assert_eq!(mode_btn.label().as_deref(), Some("|"));
    assert!(mode_btn.has_css_class("click-mode-or"));

    side.set_modifier_keys_for_test(false, true);
    assert_eq!(mode_btn.label().as_deref(), Some("&"));
    assert!(mode_btn.has_css_class("click-mode-and"));

    side.set_modifier_keys_for_test(false, false);
    assert_replace_mode_icon(&mode_btn);

    side.sync_query_chips(&analyze_query_chips("status:todo"));
    assert!(clear_btn.is_sensitive());
    drain(&seen);
    clear_btn.emit_clicked();
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(m, Msg::ClearSideQuery)),
        "{msgs:?}"
    );

    side.set_focused(true);
    assert_eq!(mode_btn.label().as_deref(), Some("."));
    assert!(!clear_btn.is_sensitive());

    side.set_modifier_keys_for_test(false, true);
    assert_eq!(mode_btn.label().as_deref(), Some("."));
    side.set_modifier_keys_for_test(true, false);
    assert_eq!(mode_btn.label().as_deref(), Some("|"));
    assert!(mode_btn.has_css_class("click-mode-or"));
    side.set_modifier_keys_for_test(false, false);

    mode_btn.emit_clicked();
    assert_eq!(mode_btn.label().as_deref(), Some("|"));
    assert!(mode_btn.has_css_class("click-mode-or"));

    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();
    side.simulate_tag_click_mods(&tag_a, ClickMods::default());
    side.simulate_tag_click_mods(&tag_b, ClickMods::default());
    assert!(clear_btn.is_sensitive());
    drain(&seen);

    clear_btn.emit_clicked();
    assert!(!side.has_tag_selection());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(m, Msg::TagSelectionChanged(t) if t.is_empty())
        }),
        "{msgs:?}"
    );
    assert!(
        !msgs.iter().any(|m| matches!(m, Msg::ClearSideQuery)),
        "{msgs:?}"
    );

    side.simulate_tag_click_mods(&tag_a, ClickMods::default());
    assert!(side.has_tag_selection());
    side.set_focused(false);
    assert!(!side.has_tag_selection());
    assert_replace_mode_icon(&mode_btn);
}

#[test]
fn right_pane_compound_query_or_sync_and_shift_range() {
    crate::on_gtk_thread(run_compound_query_and_shift_test);
}

fn run_compound_query_and_shift_test() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(420, 620, &overlay);
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(30));

    let mode_btn = named_widget(&side.inspector, "side-click-mode")
        .downcast::<gtk::Button>()
        .unwrap();
    let tag_a = parse_tag("project:selector").unwrap();
    let tag_c = parse_tag("album:holiday").unwrap();
    let tag_d = parse_tag("status:done").unwrap();

    let chip_a = find_tag_chip(&side.inspector, "project:selector");
    let chip_b = find_tag_chip(&side.inspector, "status:todo");
    let chip_c = find_tag_chip(&side.inspector, "album:holiday");

    let mut qs = QueryBar::new(STAR_QUERY);
    assert!(qs.submit("project:selector & status:todo").unwrap());
    side.sync_query_chips(&analyze_query_chips(qs.base()));
    assert!(chip_a.has_css_class("tag-chip-query-and"));
    assert!(chip_b.has_css_class("tag-chip-query-and"));
    assert!(!chip_c.has_css_class("tag-chip-selected"));

    mode_btn.emit_clicked();
    assert_eq!(mode_btn.label().as_deref(), Some("|"));
    drain(&seen);
    side.simulate_tag_click_mods(&tag_c, ClickMods::default());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Or,
                target: ChipTarget::Tags(t),
            } if t == &[tag_c.clone()]
        )),
        "{msgs:?}"
    );
    let next = qs.appended_or(&[tag_c.to_string()]);
    assert!(qs.submit(&next).unwrap());
    assert_eq!(qs.base(), "project:selector & status:todo | album:holiday");
    side.sync_query_chips(&analyze_query_chips(qs.base()));
    assert!(chip_a.has_css_class("tag-chip-query-and"));
    assert!(chip_b.has_css_class("tag-chip-query-and"));
    assert!(chip_c.has_css_class("tag-chip-selected"));

    drain(&seen);
    side.simulate_tag_click_mods(&tag_c, ClickMods::default());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::RemoveChipQuery {
                role: ChipQueryRole::Or,
                func: None,
                chip: SingleChip::Tag(t),
            } if *t == tag_c
        )),
        "{msgs:?}"
    );
    let removed = remove_or_tag(qs.base(), &tag_c);
    assert_eq!(removed, "project:selector & status:todo");
    assert!(qs.submit(&removed).unwrap());
    side.sync_query_chips(&analyze_query_chips(qs.base()));
    assert!(!chip_c.has_css_class("tag-chip-selected"));
    assert!(chip_a.has_css_class("tag-chip-query-and"));

    // Mode replace replaces, mode & appends &.
    mode_btn.emit_clicked();
    mode_btn.emit_clicked();
    assert_replace_mode_icon(&mode_btn);
    drain(&seen);
    side.simulate_tag_click_mods(&tag_d, ClickMods::default());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t == &[tag_d.clone()]
        )),
        "{msgs:?}"
    );

    mode_btn.emit_clicked();
    mode_btn.emit_clicked();
    assert_eq!(mode_btn.label().as_deref(), Some("&"));
    drain(&seen);
    side.simulate_tag_click_mods(&tag_a, ClickMods::default());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::And,
                target: ChipTarget::Tags(t),
            } if t == &[tag_a.clone()]
        )),
        "{msgs:?}"
    );

    // Shift+click range selection in normal and focus modes.
    mode_btn.emit_clicked();
    assert_replace_mode_icon(&mode_btn);
    side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
    let ordered = side.visible_tag_order_for_test();
    assert!(ordered.len() >= 3);
    let (first, third) = (ordered[0].clone(), ordered[2].clone());
    let expected_range = ordered[..=2].to_vec();

    drain(&seen);
    side.simulate_tag_click_mods(&first, ClickMods::default());
    drain(&seen);
    side.simulate_tag_click_mods(
        &third,
        ClickMods {
            shift: true,
            ..Default::default()
        },
    );
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if *t == expected_range
        )),
        "{msgs:?}"
    );

    side.set_focused(true);
    drain(&seen);
    side.simulate_tag_click_mods(&first, ClickMods::default());
    drain(&seen);
    side.simulate_tag_click_mods(
        &third,
        ClickMods {
            shift: true,
            ..Default::default()
        },
    );
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TagSelectionChanged(t) if *t == expected_range
        )),
        "{msgs:?}"
    );

    assert_eq!(
        remove_or_type("project: | status:", &TagType::from("project")),
        "status:"
    );
}

#[test]
fn right_pane_focus_frame_caps_height_and_toggles_show_all() {
    crate::on_gtk_thread(run_focus_frame_caps_height_test);
}

fn run_focus_frame_caps_height_test() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 600, &overlay);
    side.set_focused(true);

    let attached: Vec<(TypedTag, usize)> = (0..40)
        .map(|i| (parse_tag(&format!("t{i:02}:value_{i:02}")).unwrap(), 1))
        .collect();
    side.show_inspector(1, attached.clone(), 1);
    pump(Duration::from_millis(50));

    let frame = named_widget(&side.inspector, "selected-tags-frame");
    let toggle = named_widget(&side.inspector, "selected-tags-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    let exp = named_widget(&frame, "selected-tags-expander")
        .downcast::<gtk::Expander>()
        .unwrap();

    let collapsed_h = frame.height();
    assert!(collapsed_h > 0 && collapsed_h <= 220, "h={collapsed_h}");
    assert!(toggle.is_visible());
    assert!(frame.has_css_class("selected-tags-frame-with-toggle"));
    let (total, vis_collapsed) = attached_wrap_counts(&frame);
    assert_eq!(total, 40);
    assert!(vis_collapsed > 0 && vis_collapsed < total);
    let expected_lbl = format!("全て表示 (残り {} 件)", total - vis_collapsed);
    assert_eq!(toggle.label().as_deref(), Some(expected_lbl.as_str()));

    toggle.emit_clicked();
    pump(Duration::from_millis(40));
    let (_, vis_expanded) = attached_wrap_counts(&frame);
    assert_eq!(vis_expanded, 40);
    assert_eq!(toggle.label().as_deref(), Some("折りたたむ"));
    assert!(frame.height() > collapsed_h);

    toggle.emit_clicked();
    pump(Duration::from_millis(40));
    let (_, vis_recollapsed) = attached_wrap_counts(&frame);
    assert_eq!(vis_recollapsed, vis_collapsed);
    assert_eq!(toggle.label().as_deref(), Some(expected_lbl.as_str()));

    exp.set_expanded(false);
    pump(Duration::from_millis(20));
    assert!(!toggle.is_visible());
    exp.set_expanded(true);
    pump(Duration::from_millis(30));
    assert!(toggle.is_visible());

    toggle.emit_clicked();
    pump(Duration::from_millis(30));
    side.show_inspector(1, attached[..35].to_vec(), 2);
    pump(Duration::from_millis(40));
    let (_, vis_switched) = attached_wrap_counts(&frame);
    assert!(vis_switched < 35);
    assert!(toggle
        .label()
        .as_deref()
        .is_some_and(|s| s.starts_with("全て表示 (残り ")));

    side.set_focused(false);
    side.show_inspector(0, Vec::new(), 3);
    pump(Duration::from_millis(20));
    assert!(!frame.is_visible());
    assert!(!toggle.is_visible());

    side.set_focused(true);
    side.show_inspector(1, attached[..2].to_vec(), 4);
    pump(Duration::from_millis(40));
    assert!(!toggle.is_visible());
    assert!(!frame.has_css_class("selected-tags-frame-with-toggle"));
    assert_eq!(attached_wrap_counts(&frame), (2, 2));

    side.show_types_tab();
    let type_attached: Vec<(TypedTag, usize)> = (0..40)
        .map(|i| (parse_tag(&format!("type_kind_{i:02}:v")).unwrap(), 1))
        .collect();
    side.show_inspector(1, type_attached, 5);
    pump(Duration::from_millis(50));
    assert!(toggle.is_visible());
    let (t_types, v_types) = attached_wrap_counts(&frame);
    assert_eq!(t_types, 40);
    assert!(v_types > 0 && v_types < 40);
    toggle.emit_clicked();
    pump(Duration::from_millis(40));
    assert_eq!(attached_wrap_counts(&frame), (40, 40));
    assert_eq!(toggle.label().as_deref(), Some("折りたたむ"));
}
