use super::*;

#[test]
fn bottom_pane_stacks_emit_staged_clicked_and_open_stack_focus_card() {
    crate::on_gtk_thread(run_bottom_pane_stacks);
}

fn run_bottom_pane_stacks() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    let items_ui = Items::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    items_ui.root.set_vexpand(true);
    root.append(&items_ui.root);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(900, 600, &overlay);

    let mut shelf = StageShelf::default();
    let id0 = shelf
        .push_explicit(Staged::Items(vec![
            (ItemId::Stored(10), "alpha.rs".into()),
            (ItemId::Stored(11), "beta.rs".into()),
            (ItemId::Stored(12), "gamma.rs".into()),
        ]))
        .unwrap();
    let tag_stack = Staged::Tags(vec![
        parse_tag("project:selector").unwrap(),
        parse_tag("status:todo").unwrap(),
        parse_tag("status:done").unwrap(),
    ]);
    let id1 = shelf.push_explicit(tag_stack).unwrap();
    shelf
        .push_explicit(Staged::single_tag(parse_tag("album:holiday").unwrap()));
    shelf.sync_selected_items(vec![
        (ItemId::Stored(20), "tmp1.rs".into()),
        (ItemId::Stored(21), "tmp2.rs".into()),
    ]);
    let temp_stack_id = shelf.temp()[0].id;
    side.show_stage(&shelf, false);
    pump(Duration::from_millis(30));

    assert!(
        !descendants(side.stage.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .any(|l| l.label() == "仮置き:"),
        "text label must be replaced by toggle icon button"
    );
    let toggle = named_widget(&side.stage, "stage-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    assert_eq!(toggle.icon_name().as_deref(), Some("go-up-symbolic"));

    let chips = stage_chip_buttons(&side.stage);
    assert_eq!(chips.len(), 4);
    assert!(chips[0].has_css_class("stack-chip"));
    assert!(chips[1].has_css_class("stack-chip"));
    assert!(chips[2].has_css_class("tag-chip"));
    assert!(chips[3].has_css_class("stack-chip"));
    assert!(chips[3].has_css_class("stage-temp"));
    assert!(descendants(chips[0].upcast_ref())
        .iter()
        .any(|w| w.is::<gtk::DrawingArea>()));
    assert!(descendants(chips[0].upcast_ref())
        .iter()
        .filter_map(|w| w.downcast_ref::<gtk::Label>())
        .any(|l| l.label() == "alpha.rs (+2)"));

    chips[0].emit_clicked();
    chips[1].emit_clicked();
    chips[3].emit_clicked();
    pump(Duration::from_millis(20));
    assert!(!ctx.panel.is_open(), "stack click must not open balloon");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::StagedClicked(id) if *id == id0)),
        "{msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::StagedClicked(id) if *id == id1)),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| {
            matches!(m, Msg::StagedClicked(id) if *id == temp_stack_id)
        }),
        "{msgs:?}"
    );

    let all_files = ctx.db.items("item_kind:file").unwrap();
    assert!(all_files.len() >= 2);
    let f0 = all_files[0].clone();
    let f1 = all_files[1].clone();
    let expected_or = format!("item_id:{} | item_id:{}", f0.id, f1.id);

    items_ui.show(false, false, &[f0.clone(), f1.clone()], Some(false), None);
    pump(Duration::from_millis(30));

    let card = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .expect("stack focus card must exist");
    let stack_icon = named_widget(&card, "focus-stack-icon")
        .downcast::<gtk::DrawingArea>()
        .unwrap();
    assert_eq!(stack_icon.content_width(), 48);
    assert_eq!(stack_icon.content_height(), 48);
    assert!(descendants(&card)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .any(|l| l.label() == "アイテムスタック (2 件)"));

    let buttons = focus_card_buttons(&items_ui.root);
    let labels: Vec<String> = buttons.iter().filter_map(button_text).collect();
    assert!(labels.iter().any(|l| l == "選択"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "開く"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "削除"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "仮留"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "▾"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "& 追加"), "{labels:?}");

    button_with_label(&buttons, &item_title(&f0)).emit_clicked();
    button_with_label(&buttons, "選択").emit_clicked();
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| { matches!(m, Msg::FocusItems(ids) if ids == &[f0.id]) }),
        "{msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::SetQuery(q) if q == &expected_or)),
        "{msgs:?}"
    );

    let mut bar = QueryBar::new(STAR_QUERY);
    assert!(bar.submit(&expected_or).unwrap());
    let found = ctx
        .db
        .search(&expected_or, SearchOptions::default())
        .unwrap();
    let mut found_ids: Vec<_> = found.results.iter().map(|i| i.id).collect();
    found_ids.sort_by_key(|id| id.as_i64());
    let mut want_ids = vec![f0.id, f1.id];
    want_ids.sort_by_key(|id| id.as_i64());
    assert_eq!(found_ids, want_ids);

    let proj = parse_tag("project:selector").unwrap();
    let todo = parse_tag("status:todo").unwrap();
    let t0 = virtual_tag_item(&proj);
    let t1 = virtual_tag_item(&todo);
    items_ui.show(false, false, &[t0, t1], Some(true), None);
    pump(Duration::from_millis(30));

    let card = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .expect("tag stack focus card must exist");
    let stack_icon = named_widget(&card, "focus-stack-icon")
        .downcast::<gtk::DrawingArea>()
        .unwrap();
    assert_eq!(stack_icon.content_width(), 48);
    assert_eq!(stack_icon.content_height(), 48);
    assert!(descendants(&card)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .any(|l| l.label() == "タグスタック (2 件)"));

    let buttons = focus_card_buttons(&items_ui.root);
    let pin_btn = named_widget(&items_ui.root, "focus-stage-pin")
        .downcast::<gtk::Button>()
        .unwrap();
    assert_eq!(button_text(&pin_btn).as_deref(), Some("解除"));
    button_with_label(&buttons, "project:selector").emit_clicked();
    button_with_label(&buttons, "選択").emit_clicked();
    button_with_label(&buttons, "& 追加").emit_clicked();
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::FocusTag(t) if *t == proj)),
        "{msgs:?}"
    );
    assert!(msgs.iter().any(|m| {
        matches!(
            m,
            Msg::SetQuery(q) if q == "project:selector | status:todo"
        )
    }));
    assert!(msgs.iter().any(|m| {
        matches!(
            m,
            Msg::AppendQuery(op, q)
                if op == "&" && q == "project:selector | status:todo"
        )
    }));
}

#[test]
fn right_pane_tag_click_replaces_or_appends_query_without_floating_pill() {
    crate::on_gtk_thread(run_right_pane_tag_click);
}

fn run_right_pane_tag_click() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_hexpand(true);
    row.append(&spacer);
    row.append(&side.inspector);
    overlay.set_child(Some(&row));

    let _win = crate::test_window(1020, 620, &overlay);

    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(25));

    let has_pill = || {
        descendants(overlay.upcast_ref())
            .into_iter()
            .any(|w| w.has_css_class("floating-action-pill"))
    };
    assert!(!has_pill(), "right pane must not create floating pill");

    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();
    let chip_a = find_tag_chip(&side.inspector, "project:selector");
    let chip_b = find_tag_chip(&side.inspector, "status:todo");

    // Plain click selects tag A and replaces query with [tag A].
    click_chip(&chip_a);
    pump(Duration::from_millis(20));
    assert!(side.has_tag_selection());
    assert!(chip_a.has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(
                m,
                Msg::ApplyChipQuery {
                    mode: QueryApplyMode::Replace,
                    target: ChipTarget::Tags(t),
                } if t == &[tag_a.clone()]
            )
        }),
        "{msgs:?}"
    );

    // Re-clicking selected tag A deselects it and emits empty Replace.
    click_chip(&chip_a);
    pump(Duration::from_millis(20));
    assert!(!side.has_tag_selection());
    assert!(!chip_a.has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(
                m,
                Msg::ApplyChipQuery {
                    mode: QueryApplyMode::Replace,
                    target: ChipTarget::Tags(t),
                } if t.is_empty()
            )
        }),
        "{msgs:?}"
    );

    // Alt+click on unselected tag B appends tag B with &.
    side.simulate_tag_click_mods(
        &tag_b,
        ClickMods {
            alt: true,
            ..Default::default()
        },
    );
    pump(Duration::from_millis(20));
    assert!(!side.has_tag_selection());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(
                m,
                Msg::ApplyChipQuery {
                    mode: QueryApplyMode::And,
                    target: ChipTarget::Tags(t),
                } if t == &[tag_b.clone()]
            )
        }),
        "{msgs:?}"
    );

    // Ctrl+click on unselected tag B appends tag B with |.
    side.simulate_tag_click(&tag_b, true);
    pump(Duration::from_millis(20));
    assert!(side.has_tag_selection());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(
                m,
                Msg::ApplyChipQuery {
                    mode: QueryApplyMode::Or,
                    target: ChipTarget::Tags(t),
                } if t == &[tag_b.clone()]
            )
        }),
        "{msgs:?}"
    );

    // Non-focus rubberband selection selects both and updates query to OR.
    side.simulate_rubberband_select(&[tag_a.clone(), tag_b.clone()]);
    pump(Duration::from_millis(20));
    assert!(side.has_tag_selection());
    assert!(chip_a.has_css_class("tag-chip-selected"));
    assert!(chip_b.has_css_class("tag-chip-selected"));
    assert!(!has_pill());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(
                m,
                Msg::ApplyChipQuery {
                    mode: QueryApplyMode::Replace,
                    target: ChipTarget::Tags(t),
                } if t == &[tag_a.clone(), tag_b.clone()]
            )
        }),
        "{msgs:?}"
    );

    // Plain click on selected tag B deselects only B, leaving [tag A].
    click_chip(&chip_b);
    pump(Duration::from_millis(20));
    assert!(side.has_tag_selection());
    assert!(chip_a.has_css_class("tag-chip-selected"));
    assert!(!chip_b.has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(
                m,
                Msg::ApplyChipQuery {
                    mode: QueryApplyMode::Replace,
                    target: ChipTarget::Tags(t),
                } if t == &[tag_a.clone()]
            )
        }),
        "{msgs:?}"
    );
}

#[test]
fn focus_card_omits_tags_and_right_pane_click_selects_single_while_focused() {
    crate::on_gtk_thread(run_focus_omits_tags_and_single_select);
}

fn run_focus_omits_tags_and_single_select() {
    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    let items_ui = Items::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    root.append(&items_ui.root);
    root.append(&side.inspector);
    overlay.set_child(Some(&root));

    let _win = crate::test_window(1100, 660, &overlay);

    let main_rs = ctx.db.items("name:main.rs").unwrap()[0].clone();
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(50));

    items_ui.show(
        false,
        false,
        std::slice::from_ref(&main_rs),
        Some(false),
        None,
    );
    pump(Duration::from_millis(30));
    let focus = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .expect("focus card must exist");
    let focus_tag_chips: Vec<_> = descendants(&focus)
        .into_iter()
        .filter(|w| {
            w.has_css_class("tag-chip") || w.has_css_class("tag-chip-forbidden")
        })
        .collect();
    assert!(focus_tag_chips.is_empty(), "focus card must omit tag chips");
    let focus_labels = visible_label_texts(&focus);
    assert!(focus_labels.iter().any(|t| t == &item_title(&main_rs)));
    assert!(!focus_labels.iter().any(|t| {
        t.starts_with("場所:")
            || t.contains("サイズ:")
            || t.contains("更新日:")
            || t.contains("Rank:")
    }));

    let size_tag = TypedTag::new(SType::Size, 1500_i64);
    let mtime_tag = TypedTag::new(SType::Mtime, 1_700_000_000_i64);
    let mtime_display = format_tag_display(&mtime_tag);
    assert!(!mtime_display.contains("1700000000"));
    side.show_inspector(1, vec![(size_tag, 1), (mtime_tag, 1)], 1);
    pump(Duration::from_millis(30));
    let inspector_labels = visible_label_texts(side.inspector.upcast_ref());
    assert!(inspector_labels.iter().any(|t| t == "size:1.50KB"));
    assert!(!inspector_labels.iter().any(|t| t == "size:1500"));
    assert!(inspector_labels.iter().any(|t| t == &mtime_display));
    assert!(!inspector_labels.iter().any(|t| t.contains("1700000000")));
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(30));

    side.set_focused(true);
    let tag_a = parse_tag("project:selector").unwrap();
    let tag_b = parse_tag("status:todo").unwrap();
    let chip_a = find_tag_chip(&side.inspector, "project:selector");
    let chip_b = find_tag_chip(&side.inspector, "status:todo");
    drain(&seen);

    click_chip(&chip_a);
    pump(Duration::from_millis(20));
    assert!(side.has_tag_selection());
    assert!(chip_a.has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        !msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(_),
            }
        )),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TagSelectionChanged(t) if t == &[tag_a.clone()]
        )),
        "{msgs:?}"
    );

    click_chip(&chip_b);
    pump(Duration::from_millis(20));
    assert!(!chip_a.has_css_class("tag-chip-selected"));
    assert!(chip_b.has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        !msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(_),
            }
        )),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TagSelectionChanged(t) if t == &[tag_b.clone()]
        )),
        "{msgs:?}"
    );

    // In focus mode, Ctrl+click toggles/adds selection without query edits.
    side.simulate_tag_click(&tag_b, true);
    pump(Duration::from_millis(20));
    assert!(!side.has_tag_selection());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| {
            matches!(m, Msg::TagSelectionChanged(t) if t.is_empty())
        }),
        "{msgs:?}"
    );
    assert!(
        !msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                target: ChipTarget::Tags(_),
                ..
            }
        )),
        "{msgs:?}"
    );

    side.simulate_tag_click(&tag_a, true);
    pump(Duration::from_millis(20));
    assert!(side.has_tag_selection());
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TagSelectionChanged(t) if t == &[tag_a.clone()]
        )),
        "{msgs:?}"
    );
    assert!(
        !msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                target: ChipTarget::Tags(_),
                ..
            }
        )),
        "{msgs:?}"
    );
    side.simulate_tag_click(&tag_b, true);
    pump(Duration::from_millis(20));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TagSelectionChanged(t)
                if t == &[tag_a.clone(), tag_b.clone()]
        )),
        "{msgs:?}"
    );
    side.clear_tag_selection();
    drain(&seen);

    side.show_types_tab();
    pump(Duration::from_millis(30));
    let type_chips: Vec<gtk::Label> = descendants(side.inspector.upcast_ref())
        .into_iter()
        .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
        .filter_map(|w| w.downcast::<gtk::Label>().ok())
        .take(2)
        .collect();
    assert_eq!(type_chips.len(), 2);
    let type_0 = TagType::from(
        type_chips[0]
            .label()
            .strip_suffix(':')
            .expect("type chip must end with ':'")
            .to_string(),
    );
    let type_1 = TagType::from(
        type_chips[1]
            .label()
            .strip_suffix(':')
            .expect("type chip must end with ':'")
            .to_string(),
    );
    drain(&seen);

    click_chip(type_chips[0].upcast_ref());
    pump(Duration::from_millis(20));
    assert!(side.has_type_selection());
    assert!(type_chips[0].has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        !msgs.iter().any(|m| matches!(m, Msg::SetQuery(_))),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TypeSelectionChanged(t) if t == &[type_0.clone()]
        )),
        "{msgs:?}"
    );

    click_chip(type_chips[1].upcast_ref());
    pump(Duration::from_millis(20));
    assert!(!type_chips[0].has_css_class("tag-chip-selected"));
    assert!(type_chips[1].has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        !msgs.iter().any(|m| matches!(m, Msg::SetQuery(_))),
        "{msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::TypeSelectionChanged(t) if t == &[type_1.clone()]
        )),
        "{msgs:?}"
    );

    side.set_focused(false);
    click_chip(type_chips[0].upcast_ref());
    pump(Duration::from_millis(20));
    assert!(side.has_type_selection());
    assert!(type_chips[0].has_css_class("tag-chip-selected"));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Types(t),
            } if t == &[type_0.clone()]
        )),
        "{msgs:?}"
    );

    side.show_tags_tab();
    pump(Duration::from_millis(30));
    let chip_a2 = find_tag_chip(&side.inspector, "project:selector");
    drain(&seen);
    click_chip(&chip_a2);
    pump(Duration::from_millis(20));
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Tags(t),
            } if t == &[tag_a.clone()]
        )),
        "{msgs:?}"
    );
}

#[test]
fn bottom_pane_hides_overflow_without_shrinking_and_fades_older_temp() {
    crate::on_gtk_thread(run_bottom_pane_overflow_and_fade);
}

fn run_bottom_pane_overflow_and_fade() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(420, 500, &overlay);

    let mut shelf = StageShelf::default();
    shelf.set_keep_zero_rank(true);
    shelf.push_explicit(Staged::single_type(TagType::from("extension")));
    for group in [
        vec![parse_tag("album:holiday").unwrap()],
        vec![parse_tag("status:todo").unwrap()],
        vec![parse_tag("project:selector").unwrap()],
        vec![parse_tag("status:done").unwrap()],
        vec![
            parse_tag("album:holiday").unwrap(),
            parse_tag("status:todo").unwrap(),
        ],
        vec![
            parse_tag("project:selector").unwrap(),
            parse_tag("status:done").unwrap(),
        ],
    ] {
        shelf.sync_selected_tags(group);
    }
    side.show_stage(&shelf, false);
    pump(Duration::from_millis(30));

    let chips = stage_chip_buttons(&side.stage);
    assert_eq!(chips.len(), 5);
    let pin_icon = named_widget(&chips[0], "stage-pin-icon")
        .downcast::<gtk::Image>()
        .unwrap();
    assert_eq!(pin_icon.icon_name().as_deref(), Some("view-pin-symbolic"));
    for chip in &chips {
        let labels: Vec<gtk::Label> = descendants(chip.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .collect();
        assert!(
            labels
                .iter()
                .all(|l| l.ellipsize() == gtk::pango::EllipsizeMode::None),
            "collapsed stage chips must not ellipsize"
        );
    }

    let vis: Vec<bool> = chips.iter().map(|c| c.is_visible()).collect();
    assert!(vis[0], "explicit chip should stay visible: {vis:?}");
    assert!(!vis[4], "overflowing chip must be hidden: {vis:?}");
    let hidden_at = vis.iter().position(|v| !v).unwrap();
    assert!(vis[hidden_at..].iter().all(|v| !v), "{vis:?}");

    let collapsed_ranks = [
        "stage-temp-rank-10",
        "stage-temp-rank-9",
        "stage-temp-rank-8",
        "stage-temp-rank-7",
    ];
    for (idx, class_name) in collapsed_ranks.iter().enumerate() {
        let chip = &chips[idx + 1];
        assert!(chip.has_css_class("stage-temp"));
        assert!(
            chip.has_css_class(class_name),
            "temp idx {idx} missing {class_name}"
        );
    }

    named_widget(&side.stage, "stage-toggle")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    pump(Duration::from_millis(40));
    let expanded = named_widget(&side.stage, "stage-expanded");
    let exp_chips: Vec<gtk::Button> = descendants(&expanded)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .collect();
    assert_eq!(exp_chips.len(), 7);
    assert!(exp_chips.iter().all(|c| c.is_visible()));
    let expanded_ranks = [
        "stage-temp-rank-10",
        "stage-temp-rank-9",
        "stage-temp-rank-8",
        "stage-temp-rank-7",
        "stage-temp-rank-7",
        "stage-temp-rank-7",
    ];
    for (idx, class_name) in expanded_ranks.iter().enumerate() {
        let chip = &exp_chips[idx + 1];
        assert!(chip.has_css_class("stage-temp"));
        assert!(
            chip.has_css_class(class_name),
            "expanded temp idx {idx} missing {class_name}"
        );
    }
}

#[test]
fn bottom_pane_temp_entries_and_vertical_expand_with_search_filter() {
    crate::on_gtk_thread(run_bottom_pane_temp_and_expand);
}

fn run_bottom_pane_temp_and_expand() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(900, 600, &overlay);

    let mut shelf = StageShelf::default();
    shelf
        .push_explicit(Staged::single_tag(parse_tag("album:holiday").unwrap()));
    shelf.sync_selected_items(vec![
        (ItemId::Stored(1), "alpha.rs".into()),
        (ItemId::Stored(2), "beta.rs".into()),
        (ItemId::Stored(3), "gamma.rs".into()),
    ]);
    shelf.sync_selected_tags(vec![
        parse_tag("project:selector").unwrap(),
        parse_tag("status:todo").unwrap(),
    ]);
    side.show_stage(&shelf, false);
    pump(Duration::from_millis(30));

    let chips = stage_chip_buttons(&side.stage);
    assert_eq!(chips.len(), 3);
    assert!(!chips[0].has_css_class("stage-temp"));
    assert!(chips[1].has_css_class("stage-temp"));
    assert!(chips[2].has_css_class("stage-temp"));

    let toggle = named_widget(&side.stage, "stage-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    let search = named_widget(&side.stage, "stage-search")
        .downcast::<gtk::Entry>()
        .unwrap();
    let expanded = named_widget(&side.stage, "stage-expanded");
    let is_vis = |w: &gtk::Entry| gtk::prelude::WidgetExt::is_visible(w);
    assert!(!side.is_stage_expanded());
    assert!(!is_vis(&search));
    assert!(!expanded.is_visible());

    toggle.emit_clicked();
    pump(Duration::from_millis(30));
    assert!(side.is_stage_expanded());
    assert_eq!(toggle.icon_name().as_deref(), Some("go-down-symbolic"));
    assert!(is_vis(&search));
    assert!(expanded.is_visible());

    let expanded_chips = || -> Vec<gtk::Button> {
        descendants(&expanded)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .collect()
    };
    assert_eq!(expanded_chips().len(), 3);

    search.set_text("beta");
    pump(Duration::from_millis(30));
    let filtered = expanded_chips();
    assert_eq!(filtered.len(), 1);
    assert!(filtered[0].has_css_class("stage-temp"));

    search.set_text("");
    pump(Duration::from_millis(30));
    assert_eq!(expanded_chips().len(), 3);

    toggle.emit_clicked();
    pump(Duration::from_millis(30));
    assert!(!side.is_stage_expanded());
    assert_eq!(toggle.icon_name().as_deref(), Some("go-up-symbolic"));
    assert!(!is_vis(&search));
    assert!(!expanded.is_visible());
}

#[test]
fn bottom_pane_uses_box_layout_and_shows_resize_handle_only_when_expanded() {
    crate::on_gtk_thread(run_bottom_pane_resize_handle_visibility);
}

fn run_bottom_pane_resize_handle_visibility() {
    let (ctx, overlay, _seen) = setup();
    let side = Side::new(&ctx);
    let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let filler = gtk::Box::new(gtk::Orientation::Vertical, 0);
    filler.set_vexpand(true);
    center.append(&filler);
    center.append(&side.stage);
    side.bind_stage_container(&center);
    overlay.set_child(Some(&center));
    let _win = crate::test_window(900, 600, &overlay);
    pump(Duration::from_millis(20));

    let sep = named_widget(&side.stage, "stage-collapsed-separator");
    let handle = named_widget(&side.stage, "stage-resize-handle");
    let expanded = named_widget(&side.stage, "stage-expanded");
    let toggle = named_widget(&side.stage, "stage-toggle")
        .downcast::<gtk::Button>()
        .unwrap();

    assert!(sep.is_visible());
    assert!(!handle.is_visible());
    assert!(!expanded.is_visible());

    toggle.emit_clicked();
    pump(Duration::from_millis(30));
    assert!(side.is_stage_expanded());
    assert!(!sep.is_visible());
    assert!(handle.is_visible());
    assert!(!handle.compute_expand(gtk::Orientation::Vertical));
    assert!(!side.stage.compute_expand(gtk::Orientation::Vertical));
    assert_eq!(handle.margin_top(), 3);
    assert_eq!(handle.margin_bottom(), 3);
    assert_eq!(handle.height_request(), 6);
    let deadline = std::time::Instant::now() + Duration::from_millis(1000);
    while handle.height() == 0 && std::time::Instant::now() < deadline {
        pump(Duration::from_millis(20));
    }
    assert_eq!(handle.height(), 6);
    assert!(expanded.is_visible());
    assert!(expanded.height_request() >= 100);

    toggle.emit_clicked();
    pump(Duration::from_millis(30));
    assert!(!side.is_stage_expanded());
    assert!(sep.is_visible());
    assert!(!handle.is_visible());
    assert!(!expanded.is_visible());
    assert_eq!(expanded.height_request(), -1);
}

#[test]
fn focus_card_shows_per_kind_actions_and_stage_pin_toggle() {
    crate::on_gtk_thread(run_focus_card_actions);
}

fn run_focus_card_actions() {
    let (ctx, overlay, seen) = setup_mutable();
    let items_ui = Items::new(&ctx);
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(900, 600, &overlay);

    let tag = parse_tag("project:beta").unwrap();
    assert!(ctx.db.create_tag(&tag).unwrap());
    let tag_item = ctx.db.find_tag_item(&tag).unwrap();
    let slice = std::slice::from_ref(&tag_item);

    items_ui.show(false, false, slice, Some(false), None);
    pump(Duration::from_millis(30));

    let buttons = focus_card_buttons(&items_ui.root);
    let labels: Vec<String> = buttons.iter().filter_map(button_text).collect();
    assert!(labels.iter().any(|l| l == "選択"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "& 追加"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "削除"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "仮留"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "▾"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "閉じる"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "開く"), "{labels:?}");

    button_with_label(&buttons, "選択").emit_clicked();
    button_with_label(&buttons, "& 追加").emit_clicked();
    named_widget(&items_ui.root, "focus-stage-pin")
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let msgs = drain(&seen);
    assert!(msgs
        .iter()
        .any(|m| { matches!(m, Msg::SetQuery(q) if q == "project:beta") }));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::AppendQuery(op, q) if op == "&" && q == "project:beta"
    )));
    assert!(msgs.iter().any(|m| matches!(m, Msg::ToggleFocusedStagePin)));

    // Re-render the SAME item with stage_pin toggled to true.
    items_ui.show(false, false, slice, Some(true), None);
    pump(Duration::from_millis(20));
    let pin_btn = named_widget(&items_ui.root, "focus-stage-pin")
        .downcast::<gtk::Button>()
        .unwrap();
    assert_eq!(button_text(&pin_btn).as_deref(), Some("解除"));

    // Volatile type item gets 選択/& and no delete button.
    let type_item = virtual_type_item(&TagType::from("project"));
    items_ui.show(
        false,
        false,
        std::slice::from_ref(&type_item),
        Some(false),
        None,
    );
    pump(Duration::from_millis(20));
    let buttons = focus_card_buttons(&items_ui.root);
    let labels: Vec<String> = buttons.iter().filter_map(button_text).collect();
    assert!(!labels.iter().any(|l| l == "削除"), "{labels:?}");
    button_with_label(&buttons, "選択").emit_clicked();
    button_with_label(&buttons, "& 追加").emit_clicked();
    let msgs = drain(&seen);
    assert!(msgs
        .iter()
        .any(|m| { matches!(m, Msg::SetQuery(q) if q == "project:*") }));
    assert!(msgs.iter().any(|m| matches!(
        m,
        Msg::AppendQuery(op, q) if op == "&" && q == "project:*"
    )));

    // Regular editable text file defaults to 編集 (Selector) and omits 選択/&.
    let files = ctx.db.items("name:main.rs").unwrap();
    let main_rs = files[0].clone();
    items_ui.show(
        false,
        false,
        std::slice::from_ref(&main_rs),
        Some(false),
        None,
    );
    pump(Duration::from_millis(20));
    let buttons = focus_card_buttons(&items_ui.root);
    let labels: Vec<String> = buttons.iter().filter_map(button_text).collect();
    assert!(labels.iter().any(|l| l == "編集"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "選択"), "{labels:?}");
    assert!(!labels.iter().any(|l| l == "& 追加"), "{labels:?}");
}

#[test]
fn mouse_down_temp_stage_and_right_click_menus_on_tags_and_types() {
    crate::on_gtk_thread(run_mouse_down_stage_and_menus);
}

fn run_mouse_down_stage_and_menus() {
    let (ctx, overlay, seen) = setup_mutable();
    let side = Side::new(&ctx);
    let items_ui = Items::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    root.append(&items_ui.root);
    root.append(&side.inspector);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(1100, 700, &overlay);

    let proj_tag = parse_tag("project:selector").unwrap();
    let todo_tag = parse_tag("status:todo").unwrap();
    let kind_tag = parse_tag("item_kind:file").unwrap();
    let main_rs = ctx.db.items("name:main.rs").unwrap()[0].clone();
    ctx.db.create_tag(&todo_tag).unwrap();
    let tag_item = ctx.db.find_tag_item(&todo_tag).unwrap();
    items_ui.set_items(&[main_rs.clone(), tag_item.clone()], false);
    side.show_inspector(0, Vec::new(), 1);
    pump(Duration::from_millis(40));

    // 1. Right pane: All Tags tab mouse-down & right-click menu.
    let lib_chip = find_tag_chip(&side.inspector, "status:todo");
    press_chip(&lib_chip);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::StageTempTags(tags) if tags == &[todo_tag.clone()]
        )),
        "{msgs:?}"
    );
    right_click_widget(&lib_chip);
    pump(Duration::from_millis(20));
    let labels = panel_button_labels(&overlay);
    assert_eq!(
        labels,
        vec![
            "タグを編集",
            "クエリ入れ替え (↑)",
            "クエリへ & 追加",
            "下ペインへ仮置き",
            "詳細を表示",
            "アイテムとして表示",
            "コピー",
        ]
    );
    click_panel_button(&overlay, "コピー");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::CopyText(t) if t == "status:todo")),
        "{msgs:?}"
    );
    right_click_widget(&lib_chip);
    pump(Duration::from_millis(20));
    click_panel_button(&overlay, "詳細を表示");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::FocusTag(t) if *t == todo_tag)),
        "{msgs:?}"
    );

    // 2. Right pane: Selected tab removable vs non-editable tag menu.
    side.show_inspector(
        1,
        vec![(todo_tag.clone(), 1), (kind_tag.clone(), 1)],
        1,
    );
    pump(Duration::from_millis(20));
    let attached_todo = find_tag_chip(&side.inspector, "status:todo");
    press_chip(&attached_todo);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::StageTempTags(tags) if tags == &[todo_tag.clone()]
        )),
        "{msgs:?}"
    );
    right_click_widget(&attached_todo);
    pump(Duration::from_millis(20));
    let labels = panel_button_labels(&overlay);
    assert_eq!(
        labels,
        vec![
            "タグを編集",
            "クエリ入れ替え (↑)",
            "クエリへ & 追加",
            "下ペインへ仮置き",
            "詳細を表示",
            "アイテムとして表示",
            "コピー",
            "タグを外す",
        ]
    );
    click_panel_button(&overlay, "タグを外す");
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(
                Payload::Tag(t, Origin::Inspector),
                Zone::Trash,
            ) if *t == todo_tag
        )),
        "{msgs:?}"
    );

    let attached_kind = descendants(side.inspector.upcast_ref())
        .into_iter()
        .find(|w| {
            w.has_css_class("tag-chip-forbidden")
                && has_chip_text(w, "item_kind:file")
        })
        .expect("forbidden attached chip must exist");
    right_click_widget(&attached_kind);
    pump(Duration::from_millis(20));
    let labels = panel_button_labels(&overlay);
    assert!(!labels.iter().any(|l| l == "タグを外す"), "{labels:?}");
    ctx.panel.close();

    // 3. Right pane: Type mode click replaces query + mouse-down + menu.
    let target_type = ctx
        .db
        .type_entry_page(
            true,
            &crate::model::db::TagFilter::default(),
            TagCursor::default(),
        )
        .entries
        .into_iter()
        .next()
        .expect("page 1 must contain at least one type")
        .tag_type;
    let type_text = format!("{target_type}:");
    side.show_types_tab();
    pump(Duration::from_millis(30));
    let kind_chip = descendants(side.inspector.upcast_ref())
        .into_iter()
        .find(|w| {
            w.has_css_class("tag-chip")
                && w.downcast_ref::<gtk::Label>()
                    .is_some_and(|l| l.label() == type_text)
        })
        .expect("first page type chip must exist");
    press_chip(&kind_chip);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::StageTempTypes(types) if types == &[target_type.clone()]
        )),
        "{msgs:?}"
    );
    click_chip(&kind_chip);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::ApplyChipQuery {
                mode: QueryApplyMode::Replace,
                target: ChipTarget::Types(types),
            } if types == &[target_type.clone()]
        )),
        "{msgs:?}"
    );
    right_click_widget(&kind_chip);
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec![
            "クエリ入れ替え (↑)",
            "クエリへ & 追加",
            "下ペインへ仮置き",
            "詳細を表示",
            "アイテムとして表示",
        ]
    );
    click_panel_button(&overlay, "詳細を表示");
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::FocusType(t) if *t == target_type
        )),
        "{msgs:?}"
    );

    // 4. Center pane item handle press + tag chip + cell + focus chips.
    let card = item_card_widget(&items_ui.root, &main_rs);
    let stack = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.is::<gtk::Stack>())
        .expect("items stack must exist");
    let bounds = card.compute_bounds(&stack).expect("card bounds");
    let press_x = f64::from(bounds.x() + bounds.width() / 2.0);
    let press_y = f64::from(bounds.y() + 6.0);
    let stack_click = find_click_for_button(&stack, gdk::BUTTON_PRIMARY);
    stack_click.emit_by_name::<()>("pressed", &[&1i32, &press_x, &press_y]);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::StageTempItems(ids) if ids == &[main_rs.id]
        )),
        "{msgs:?}"
    );

    let card_tag = descendants(&card)
        .into_iter()
        .find(|w| {
            w.has_css_class("card-tag-icon")
                && matches!(
                    w.tooltip_text().as_deref(),
                    Some("project:selector" | "status:todo")
                )
        })
        .expect("card tag icon must exist");
    let expected_tag =
        if card_tag.tooltip_text().as_deref() == Some("project:selector") {
            proj_tag.clone()
        } else {
            todo_tag.clone()
        };
    press_chip(&card_tag);
    let msgs = drain(&seen);
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Msg::StageTempTags(tags) if tags == &[expected_tag.clone()]
        )),
        "{msgs:?}"
    );
    right_click_widget(&card_tag);
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec![
            "タグを編集",
            "クエリ入れ替え (↑)",
            "クエリへ & 追加",
            "下ペインへ仮置き",
            "詳細を表示",
            "アイテムとして表示",
            "コピー",
        ]
    );
    ctx.panel.close();

    // Single ItemKind::Tag result cell opens tag_menu on right-click.
    let tag_card = item_card_widget(&items_ui.root, &tag_item);
    let tag_cell = tag_card.parent().expect("grid item wrapper cell");
    right_click_widget(&tag_cell);
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec![
            "タグを編集",
            "クエリ入れ替え (↑)",
            "クエリへ & 追加",
            "下ペインへ仮置き",
            "詳細を表示",
            "アイテムとして表示",
            "コピー",
            "「タグ」のアイコンを変更",
            "アイコン種類: デフォルト ▸",
        ]
    );
    ctx.panel.close();

    // Focus card omits tag chips and shows metadata/actions only.
    items_ui.show(
        false,
        false,
        std::slice::from_ref(&main_rs),
        Some(false),
        None,
    );
    pump(Duration::from_millis(20));
    let focus = descendants(items_ui.root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("focus-card"))
        .unwrap();
    let focus_tags: Vec<_> = descendants(&focus)
        .into_iter()
        .filter(|w| {
            w.has_css_class("tag-chip") || w.has_css_class("tag-chip-forbidden")
        })
        .collect();
    assert!(
        focus_tags.is_empty(),
        "focus card must not render tag chips"
    );
    let focus_labels = visible_label_texts(&focus);
    assert!(focus_labels.iter().any(|t| t == &item_title(&main_rs)));
    assert!(!focus_labels.iter().any(|t| {
        t.starts_with("場所:")
            || t.contains("サイズ:")
            || t.contains("更新日:")
            || t.contains("Rank:")
    }));
}

#[test]
fn query_history_undo_redo_steps_through_left_pane_entries() {
    let mut bar = QueryBar::new(STAR_QUERY);
    assert!(bar.submit("status:todo").unwrap());
    assert!(bar.submit("project:selector").unwrap());
    assert_eq!(bar.committed, "project:selector");
    assert_eq!(bar.selected_age(), 0);

    assert!(bar.undo_history().unwrap());
    assert_eq!(bar.committed, "status:todo");
    assert_eq!(bar.selected_age(), 1);

    assert!(bar.undo_history().unwrap());
    assert_eq!(bar.committed, "*:*");
    assert_eq!(bar.selected_age(), 2);

    assert!(!bar.undo_history().unwrap());
    assert_eq!(bar.selected_age(), 2);

    assert!(bar.redo_history().unwrap());
    assert_eq!(bar.committed, "status:todo");
    assert_eq!(bar.selected_age(), 1);

    assert!(bar.redo_history().unwrap());
    assert_eq!(bar.committed, "project:selector");
    assert_eq!(bar.selected_age(), 0);

    assert!(!bar.redo_history().unwrap());

    let ctrl = gdk::ModifierType::CONTROL_MASK;
    let ctrl_shift = ctrl | gdk::ModifierType::SHIFT_MASK;
    assert!(matches!(
        key_action(gdk::Key::z, ctrl, false, false),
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
    assert!(key_action(gdk::Key::z, ctrl, true, false).is_none());
    assert!(key_action(gdk::Key::z, ctrl, false, true).is_none());

    let mut shelf = StageShelf::default();
    let pin_id = shelf
        .push_explicit(Staged::single_item(
            ItemId::Stored(1),
            "pinned.rs".into(),
        ))
        .unwrap();
    shelf.record_temp(Staged::single_type(TagType::from("project")));
    assert_eq!(shelf.explicit().len(), 1);
    assert_eq!(shelf.explicit()[0].id, pin_id);
    assert_eq!(
        shelf.temp()[0].staged,
        Staged::single_type(TagType::from("project"))
    );
}

#[test]
fn stage_rank_sorting_threshold_glow_pin_menu_and_zero_rank_pref() {
    crate::on_gtk_thread(run_stage_rank_and_menu);
}

fn run_stage_rank_and_menu() {
    let dir = TempHome::new("stage-keep-zero-rank");
    let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!prefs.data.keep_zero_rank_stage);
    prefs.set_keep_zero_rank_stage(true).unwrap();
    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(reloaded.data.keep_zero_rank_stage);

    let (ctx, overlay, seen) = setup();
    let side = Side::new(&ctx);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&side.stage);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(900, 500, &overlay);

    // Rank 0 auto-prunes by default when 11 distinct temp items arrive.
    let mut shelf = StageShelf::default();
    for n in 101..=111 {
        shelf.record_temp(Staged::single_item(
            ItemId::Stored(n),
            format!("f{n}.rs"),
        ));
    }
    assert_eq!(shelf.temp().len(), 10);
    assert!(shelf.temp().iter().all(|e| e.staged.text() != "f101.rs"));

    // Consecutive record_temp on the same latest item adds +10 (max 15).
    let latest = Staged::single_item(ItemId::Stored(111), "f111.rs".into());
    shelf.record_temp(latest);
    assert_eq!(shelf.temp()[0].staged.text(), "f111.rs");
    assert_eq!(shelf.temp()[0].rank, 15);
    assert_eq!(shelf.temp().len(), 9);

    // Retain rank 0 when enabled; next addition decays f103.rs to rank 0.
    shelf.set_keep_zero_rank(true);
    shelf.record_temp(Staged::single_item(
        ItemId::Stored(112),
        "f112.rs".into(),
    ));
    assert_eq!(shelf.temp().len(), 10);
    let tail_id = shelf.temp().last().unwrap().id;
    assert_eq!(shelf.temp().last().unwrap().rank, 0);
    // Pin an entry and push one more; tail_id remains retained at rank 0.
    let extra =
        shelf.push_explicit(Staged::single_type(TagType::from("album")));
    let pin_id = extra.unwrap();
    shelf.record_temp(Staged::single_type(TagType::from("name")));
    assert!(shelf.temp().iter().any(|e| e.id == tail_id && e.rank == 0));

    // Low-rank (< 10) click jumps rank to 13 without opening and glows.
    assert_eq!(
        shelf.click_stage(tail_id),
        StageClickOutcome::BoostedOnly { new_rank: 13 }
    );
    // Second click (>= 10) opens and lifts rank to 15.
    assert_eq!(
        shelf.click_stage(tail_id),
        StageClickOutcome::BoostedAndOpen { new_rank: 15 }
    );
    assert_eq!(shelf.temp()[0].id, tail_id);

    side.show_stage(&shelf, false);
    let chips = stage_chip_buttons(&side.stage);
    assert!(chips[1].has_css_class("stage-rank-boost"));
    let deadline = Instant::now() + Duration::from_millis(2000);
    while chips[1].has_css_class("stage-rank-boost")
        && Instant::now() < deadline
    {
        pump(Duration::from_millis(20));
    }
    assert!(!chips[1].has_css_class("stage-rank-boost"));

    // Right-click pinned chip -> "固定解除" -> Msg::ToggleStagePin(pin_id).
    right_click_widget(chips[0].upcast_ref());
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定解除", "アイテムとして表示"]
    );
    click_panel_button(&overlay, "固定解除");
    let msgs = drain(&seen);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Msg::ToggleStagePin(id) if *id == pin_id)),
        "{msgs:?}"
    );

    // Demoting moves pinned entry to temp[0] with rank 15.
    assert!(shelf.demote_by_id(pin_id));
    assert_eq!(shelf.temp()[0].id, pin_id);
    assert_eq!(shelf.temp()[0].rank, 15);

    side.show_stage(&shelf, false);
    pump(Duration::from_millis(20));
    let chips = stage_chip_buttons(&side.stage);
    assert!(chips[0].has_css_class("stage-temp-rank-15"));
    right_click_widget(chips[0].upcast_ref());
    pump(Duration::from_millis(20));
    assert_eq!(
        panel_button_labels(&overlay),
        vec!["固定する", "削除", "アイテムとして表示"]
    );
    ctx.panel.close();
}

#[test]
fn stage_flash_fires_for_pinned_and_temp_adds_without_hover_mute() {
    crate::on_gtk_thread(run_stage_flash_for_adds_and_pins);
}

fn run_stage_flash_for_adds_and_pins() {
    let db = Db::shared_samples();
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let side = Side::new(&ctx);
    let mut shelf = StageShelf::default();

    shelf.sync_selected_items(vec![(ItemId::Stored(1), "a.png".into())]);
    side.show_stage(&shelf, false);
    assert!(!side.stage.has_css_class("stage-hover-muted"));
    let chips = stage_chip_buttons(&side.stage);
    assert!(chips[0].has_css_class("stage-rank-boost"));

    shelf.push_explicit(Staged::Tags(vec![
        parse_tag("project:selector").unwrap()
    ]));
    side.show_stage(&shelf, false);
    assert!(!side.stage.has_css_class("stage-hover-muted"));
    let chips = stage_chip_buttons(&side.stage);
    assert!(chips[0].has_css_class("stage-pinned"));
    assert!(chips[0].has_css_class("stage-rank-boost"));

    // Multi-selection stack chip gets stronger 3-blink stack classes.
    shelf.sync_selected_items(vec![
        (ItemId::Stored(1), "a.png".into()),
        (ItemId::Stored(2), "b.png".into()),
    ]);
    side.show_stage(&shelf, false);
    let chips = stage_chip_buttons(&side.stage);
    let stack_chip = chips
        .iter()
        .find(|b| b.has_css_class("stack-chip"))
        .expect("stack chip");
    assert!(stack_chip.has_css_class("stage-rank-boost"));
    assert!(stack_chip.has_css_class("stage-rank-boost-stack"));
    assert!(stack_chip.has_css_class("stage-boost-pulsing"));

    // Verify single-chip flash remains active beyond 300ms (extended 4x).
    shelf.sync_selected_items(vec![(ItemId::Stored(3), "c.png".into())]);
    side.show_stage(&shelf, false);
    let single_chip = stage_chip_buttons(&side.stage)
        .into_iter()
        .find(|b| {
            b.has_css_class("stage-temp") && b.has_css_class("stage-rank-boost")
        })
        .expect("glowing single temp chip");
    pump(Duration::from_millis(320));
    assert!(single_chip.has_css_class("stage-rank-boost"));
}
