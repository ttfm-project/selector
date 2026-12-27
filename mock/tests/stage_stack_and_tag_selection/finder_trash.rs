use super::*;

#[test]
fn right_pane_finder_shows_filter_frame_pin_ghost_and_auto_clears() {
    crate::on_gtk_thread(run_right_pane_finder_ux);
}

fn run_right_pane_finder_ux() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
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
    let stage = crate::stage::StagePane::new(&ctx.shell());
    assert!(!descendants(stage.root.upcast_ref())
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
    pump_once();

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
    pump_once();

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

    assert!(crate::pump_until(Duration::from_millis(500), || {
        crate::kit::focused_within(finder_entry)
    }));
    assert_eq!(finder_entry.text(), "status:");
    assert_eq!(finder_entry.position(), 7);
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("*"));
    assert!(side.has_finder_filter());
    assert!(filter_frame.has_css_class("filter-results-frame"));

    click_blank_in_inspector();
    assert!(crate::pump_until(Duration::from_millis(500), || {
        !crate::kit::focused_within(finder_entry)
    }));
    assert_eq!(finder_entry.text(), "status:");
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("*"));

    assert!(!crate::kit::focused_within(finder_entry));
    assert!(finder_entry.grab_focus());
    assert!(crate::pump_until(Duration::from_millis(500), || {
        crate::kit::focused_within(finder_entry)
    }));
    assert_eq!(finder_entry.text(), "");
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("status:"));
    assert!(side.has_finder_filter());
    assert!(filter_frame.has_css_class("filter-results-frame"));
    finder_entry.set_text("proj");
    assert_eq!(finder_entry.placeholder_text().as_deref(), Some("*"));
    assert!(crate::pump_until(Duration::from_secs(2), || {
        side.show_inspector(1, Vec::new(), 1);
        filter_heading.label() == "絞り込み中: proj"
    }));

    click_blank_in_inspector();
    assert!(crate::pump_until(Duration::from_millis(500), || {
        !crate::kit::focused_within(finder_entry)
    }));
    assert!(!crate::kit::focused_within(finder_entry));
    assert!(finder_entry.grab_focus());
    assert!(crate::pump_until(Duration::from_millis(500), || {
        crate::kit::focused_within(finder_entry)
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
fn trash_checkboxes_and_unified_delete_preview_work_in_grid_and_list() {
    let db = Db::with_samples().unwrap();
    crate::on_gtk_thread(move || run_trash_checkboxes_and_unified_preview(db));
}

fn trash_checkbox_widgets(root: &gtk::Widget) -> Vec<gtk::Widget> {
    descendants(root)
        .into_iter()
        .filter(|w| w.widget_name() == "trash-checkbox")
        .collect()
}

fn run_trash_checkboxes_and_unified_preview(db: Db) {
    let _css = ScopedCss::load();
    let (ctx, overlay, _) = setup_with_db(db);
    let items = Items::new(&ctx.shell(), ctx.db.clone());
    overlay.set_child(Some(&items.root));
    let _win = crate::test_window(960, 680, &overlay);

    let all_files = ctx.db.items("item_kind:file").unwrap();
    assert!(all_files.len() >= 2);
    let two = all_files[..2].to_vec();
    items.set_items(&two, false);
    items.show(false, false, &[], None, &[], None);
    pump_layout();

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
    items.show(false, true, &[], None, &[], None);
    pump_layout();

    let stack = named_widget(&items.root, "items-view-stack");
    assert!(stack.has_css_class("trash-mode"));
    let has_pill = descendants(items.root.upcast_ref())
        .into_iter()
        .any(|w| w.has_css_class("floating-action-pill"));
    assert!(!has_pill);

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
    items.show(false, true, &[], None, &[], None);
    pump_layout();
    let checked_grid: Vec<bool> = trash_checkbox_widgets(&grid_widget)
        .into_iter()
        .map(|cb| cb.has_css_class("trash-checkbox-checked"))
        .collect();
    assert_eq!(checked_grid, vec![true, false]);

    // Switch to list view -> checkbox sits at start of row before icon.
    items.show(true, true, &[], None, &[], None);
    pump_layout();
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
    items.show(false, true, &[], None, &[], None);
    pump_layout();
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
    let db = Db::with_samples().unwrap();
    for name in ["a:1", "a:2", "a:3", "a:4", "a:5"] {
        assert!(db.create_tag(&parse_tag(name).unwrap()).unwrap());
    }
    let long_tag =
        parse_tag("project:very_long_name_that_used_to_stretch_grid").unwrap();
    assert!(db.create_tag(&long_tag).unwrap());
    crate::on_gtk_thread(move || run_variable_width_wrap_test(db));
}

fn run_variable_width_wrap_test(db: Db) {
    let (ctx, overlay, _seen) = setup_with_db(db);

    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(460, 620, &overlay);
    side.show_tags_tab();
    side.show_inspector(0, Vec::new(), 1);
    pump_once();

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
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(420, 620, &overlay);
    side.show_inspector(0, Vec::new(), 1);
    pump_once();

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
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(420, 620, &overlay);
    side.show_inspector(0, Vec::new(), 1);
    pump_once();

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
    let side = Side::new(&ctx.shell(), ctx.db.clone(), ctx.db.clone());
    overlay.set_child(Some(&side.inspector));
    let _win = crate::test_window(360, 600, &overlay);
    side.set_focused(true);

    let attached: Vec<(TypedTag, usize)> = (0..40)
        .map(|i| (parse_tag(&format!("t{i:02}:value_{i:02}")).unwrap(), 1))
        .collect();
    side.show_inspector(1, attached.clone(), 1);
    pump_layout();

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
    pump_layout();
    let (_, vis_expanded) = attached_wrap_counts(&frame);
    assert_eq!(vis_expanded, 40);
    assert_eq!(toggle.label().as_deref(), Some("折りたたむ"));
    assert!(frame.height() > collapsed_h);

    toggle.emit_clicked();
    pump_layout();
    let (_, vis_recollapsed) = attached_wrap_counts(&frame);
    assert_eq!(vis_recollapsed, vis_collapsed);
    assert_eq!(toggle.label().as_deref(), Some(expected_lbl.as_str()));

    exp.set_expanded(false);
    pump_layout();
    assert!(!toggle.is_visible());
    exp.set_expanded(true);
    pump_layout();
    assert!(toggle.is_visible());

    toggle.emit_clicked();
    pump_layout();
    side.show_inspector(1, attached[..35].to_vec(), 2);
    pump_layout();
    let (_, vis_switched) = attached_wrap_counts(&frame);
    assert!(vis_switched < 35);
    assert!(toggle
        .label()
        .as_deref()
        .is_some_and(|s| s.starts_with("全て表示 (残り ")));

    side.set_focused(false);
    side.show_inspector(0, Vec::new(), 3);
    pump_layout();
    assert!(!frame.is_visible());
    assert!(!toggle.is_visible());

    side.set_focused(true);
    side.show_inspector(1, attached[..2].to_vec(), 4);
    pump_layout();
    assert!(!toggle.is_visible());
    assert!(!frame.has_css_class("selected-tags-frame-with-toggle"));
    assert_eq!(attached_wrap_counts(&frame), (2, 2));

    side.show_types_tab();
    let type_attached: Vec<(TypedTag, usize)> = (0..40)
        .map(|i| (parse_tag(&format!("type_kind_{i:02}:v")).unwrap(), 1))
        .collect();
    side.show_inspector(1, type_attached, 5);
    pump_layout();
    assert!(toggle.is_visible());
    let (t_types, v_types) = attached_wrap_counts(&frame);
    assert_eq!(t_types, 40);
    assert!(v_types > 0 && v_types < 40);
    toggle.emit_clicked();
    pump_layout();
    assert_eq!(attached_wrap_counts(&frame), (40, 40));
    assert_eq!(toggle.label().as_deref(), Some("折りたたむ"));
}
