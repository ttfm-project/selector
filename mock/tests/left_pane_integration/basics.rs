use super::*;

#[test]
fn header_bar_omits_star_handle_and_step_buttons() {
    crate::on_gtk_thread(run_header_bar_cleanup);
}

fn run_header_bar_cleanup() {
    let (ctx, _rx) = ctx_with_rx();
    let bar = Bar::new(&ctx);
    let widgets = descendants(bar.header.upcast_ref());
    let removed = [
        "starred-symbolic",
        "go-previous-symbolic",
        "go-next-symbolic",
    ];
    for widget in &widgets {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            let icon = button.icon_name().unwrap_or_default();
            assert!(!removed.contains(&icon.as_str()), "{icon}");
        }
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            assert_ne!(label.label(), "⠿");
        }
    }
}

#[test]
fn left_pane_renders_home_pinned_favorites_and_history_areas() {
    crate::on_gtk_thread(run_left_pane_areas);
}

fn run_left_pane_areas() {
    let dir = temp_home("left-pane");
    fs::write(dir.join(FAVORITES_FILE), SAMPLE).unwrap();
    let lines = "name:q00\nname:q01\nname:q02\n";
    fs::write(dir.join(HISTORY_FILE), lines).unwrap();
    let store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    let history = HistoryStore::open_tail(dir.to_path_buf(), 32).unwrap();
    let query = QueryBar::with_history(history, store.home_query());
    let query = query.unwrap();
    let (ctx, _rx) = ctx_with_rx();
    let pane = LeftPane::new(&ctx);
    pane.show(&store, &query);

    let home = named(&pane.root, "left-pane-home");
    assert!(home.has_css_class("left-pane-row-active"));
    let home_icon = descendants(&home)
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Image>().ok())
        .any(|image| {
            image.icon_name().as_deref() == Some("user-home-symbolic")
        });
    assert!(home_icon);

    let theme = gtk::IconTheme::for_display(&pane.root.display());
    let selector = match theme.has_icon("folder-symbolic") {
        true => "folder-symbolic",
        false => "auto",
    };
    let pinned = row_icons(&named(&pane.root, "left-pane-pinned"));
    assert_eq!(pinned, ["♪", selector]);
    let favorites = row_icons(&named(&pane.root, "left-pane-favorites"));
    assert_eq!(favorites, ["auto"]);
    let hist_box = named(&pane.root, "left-pane-history");
    assert_eq!(row_icons(&hist_box), history_icons(21, 4));
    let hist_rows = children(&hist_box);
    assert_eq!(hist_rows[0], named(&pane.root, "left-pane-current"));
    assert!(has_current_frame(&hist_rows[0]));
    assert!(hist_rows[..4].iter().all(|row| row.is_sensitive()));
    assert!(hist_rows[4..].iter().all(|row| !row.is_sensitive()));
    assert!(!has_named(&pane.root, "left-pane-history-pointer"));
    let scale = named(&pane.root, "left-pane-history-scale");
    assert!(!scale.can_target());
    let ticks = row_ticks(&hist_box);
    assert_eq!(&ticks[..5], ["━", "", "-", "", ""]);
    assert!(ticks[4..].iter().all(|tick| tick.is_empty()));
    let saved = fs::read_to_string(dir.join(HISTORY_FILE)).unwrap();
    assert_eq!(saved, format!("{lines}status:todo\n"));
}

#[test]
fn star_toggles_favorite_and_updates_menu_sensitivity() {
    crate::on_gtk_thread(run_star_toggle);
}

fn run_star_toggle() {
    let dir = temp_home("left-star");
    let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    let history = HistoryStore::open_tail(dir.to_path_buf(), 32).unwrap();
    let mut query = QueryBar::with_history(history, "").unwrap();
    assert!(query.submit("project:selector").unwrap());
    let (ctx, rx) = ctx_with_rx();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    pane.show(&store, &query);
    let current = || named(&pane.root, "left-pane-current");
    assert_eq!(icon_text(&current()), "auto");
    assert!(!has_fav_badge(&current()));
    assert!(has_current_frame(&current()));

    trigger_long_press(&current());
    let sent = drain(&seen);
    assert!(
        sent.iter().any(|m| matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::ToggleFavorite(q))
                if q == "project:selector"
        )),
        "{sent:?}"
    );
    assert!(
        sent.iter().all(|m| !matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::SelectHistory(_))
        )),
        "{sent:?}"
    );

    let committed = query.committed.clone();
    assert_eq!(store.toggle_current(&committed).unwrap(), Some(0));
    pane.show(&store, &query);
    assert_eq!(icon_text(&current()), "auto");
    assert!(has_fav_badge(&current()));
    let favorites = named(&pane.root, "left-pane-favorites");
    assert_eq!(row_icons(&favorites), ["auto"]);
    let first = favorites.first_child().unwrap();
    assert!(first.has_css_class("left-pane-row-active"));

    store.set_query_symbol(&committed, "♪").unwrap();
    pane.show(&store, &query);
    assert_eq!(icon_text(&current()), "♪");
    assert!(has_fav_badge(&current()));
    store.clear_query_icon(&committed).unwrap();
    pane.show(&store, &query);
    assert_eq!(icon_text(&current()), "auto");

    let menu = history_menu(&ctx, &history_row(&committed, true, false));
    let expected = state(&[
        ("お気に入りに登録", false),
        ("ピン留めする", true),
        ("アイコンを変更", true),
        ("ホームに設定", true),
    ]);
    assert_eq!(menu_state(&menu), expected);

    store.pin_at(0, None).unwrap();
    pane.show(&store, &query);
    let pinned = named(&pane.root, "left-pane-pinned");
    assert_eq!(row_icons(&pinned), ["auto"]);
    let favorites = named(&pane.root, "left-pane-favorites");
    assert!(row_icons(&favorites).is_empty());
    let menu = history_menu(&ctx, &history_row(&committed, true, true));
    let items = menu_state(&menu);
    assert!(!items[1].1);
    assert!(items[2].1);

    let row = FavoriteRow {
        fav_index: 0,
        icon: FavoriteIcon::Auto(Identicon::for_query(&committed)),
        label: committed.clone(),
        query: committed.clone(),
        symbol: None,
        pinned: true,
        active: true,
    };
    let labels = |expanded: bool| -> Vec<String> {
        let menu = favorite_menu(&ctx, &row, expanded);
        menu_state(&menu)
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    };
    let collapsed = ["ピン留めを外す", "アイコンを変更", "ホームに設定"];
    assert_eq!(labels(false)[..3], collapsed);
    assert_eq!(labels(false).last().unwrap(), "お気に入りから削除");
    assert!(!labels(false).contains(&"名前を編集".to_string()));
    assert!(labels(true).contains(&"名前を編集".to_string()));

    let home = HomeRow {
        query: STAR_QUERY.to_string(),
        current: committed.clone(),
        active: false,
        empty: true,
    };
    let expected_collapsed =
        state(&[("現在のクエリを設定", true), ("ホームを空に戻す", false)]);
    assert_eq!(
        menu_state(&home_menu(&ctx, &home, false)),
        expected_collapsed
    );
    let expected_expanded = state(&[
        ("ホームを編集", true),
        ("現在のクエリを設定", true),
        ("ホームを空に戻す", false),
    ]);
    assert_eq!(menu_state(&home_menu(&ctx, &home, true)), expected_expanded);

    assert_eq!(store.toggle_current(&committed).unwrap(), None);
    pane.show(&store, &query);
    assert!(!has_fav_badge(&current()));
}

#[test]
fn icon_picker_lists_and_filters_symbolic_theme_icons() {
    crate::on_gtk_thread(run_icon_picker);
}

fn run_icon_picker() {
    let display = gtk::gdk::Display::default().unwrap();
    let icons = collect_symbolic_icons(&display);
    assert!(!icons.is_empty());
    assert!(icons.iter().all(|name| name.ends_with("-symbolic")));
    assert!(icons.windows(2).all(|pair| pair[0] < pair[1]));

    let (ctx, rx) = ctx_with_rx();
    let seen = listen(rx);
    let icons: Vec<String> = [
        "edit-find-symbolic",
        "folder-symbolic",
        "user-home-symbolic",
    ]
    .map(String::from)
    .into();
    let (content, _filter) =
        picker_parts(&ctx, "extension:rs", Some("♪"), &icons);
    let default_btn = named(&content, "icon-default")
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(descendants(default_btn.upcast_ref()).into_iter().any(|w| {
        w.is::<gtk::DrawingArea>() && w.has_css_class("identicon")
    }));

    let symbol = named(&content, "icon-symbol");
    let symbol = symbol.downcast::<gtk::Entry>().unwrap();
    assert_eq!(symbol.text(), "♪");

    let grid = named(&content, "icon-grid")
        .downcast::<gtk::GridView>()
        .unwrap();
    let model = grid.model().unwrap();
    assert_eq!(model.n_items(), 3);
    let filter = named(&content, "icon-filter")
        .downcast::<gtk::Entry>()
        .unwrap();
    filter.set_text("home");
    assert_eq!(model.n_items(), 1);
    grid.emit_by_name::<()>("activate", &[&0u32]);
    let sent = drain(&seen);
    let chosen = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::SetQueryIcon(q, Some(name))) => {
            q == "extension:rs" && name == "user-home-symbolic"
        }
        _ => false,
    };
    assert!(sent.iter().any(chosen), "{sent:?}");

    default_btn.emit_clicked();
    let sent = drain(&seen);
    let unset = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::SetQueryIcon(q, None)) => {
            q == "extension:rs"
        }
        _ => false,
    };
    assert!(sent.iter().any(unset), "{sent:?}");

    symbol.set_text("★x");
    symbol.emit_activate();
    let sent = drain(&seen);
    let typed = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::SetQuerySymbol(q, text)) => {
            q == "extension:rs" && text == "★x"
        }
        _ => false,
    };
    assert!(sent.iter().any(typed), "{sent:?}");
}

fn toggle_btn(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::ToggleButton {
    named(root, name).downcast::<gtk::ToggleButton>().unwrap()
}

fn string_pos(
    model: &impl IsA<gtk::gio::ListModel>,
    target: &str,
) -> Option<u32> {
    let count = model.n_items();
    for index in 0..count {
        let item = model.item(index).and_downcast::<gtk::StringObject>()?;
        if item.string() == target {
            return Some(index);
        }
    }
    None
}

#[test]
fn icon_picker_switches_to_emoji_tab_filters_and_selects_emoji() {
    crate::on_gtk_thread(run_emoji_picker);
}

fn run_emoji_picker() {
    let (ctx, rx) = ctx_with_rx();
    let seen = listen(rx);
    let icons = vec!["folder-symbolic".to_string()];
    let (content, filter) =
        picker_parts(&ctx, "extension:rs", Some("♪"), &icons);
    let stack = named(&content, "icon-stack")
        .downcast::<gtk::Stack>()
        .unwrap();
    let tab_theme = toggle_btn(&content, "icon-tab-theme");
    let tab_emoji = toggle_btn(&content, "icon-tab-emoji");
    assert_eq!(stack.visible_child_name().as_deref(), Some("theme"));
    assert!(tab_theme.is_active() && !tab_emoji.is_active());

    tab_emoji.set_active(true);
    assert_eq!(stack.visible_child_name().as_deref(), Some("emoji"));
    let hint = filter.placeholder_text();
    assert_eq!(hint.as_deref(), Some("絵文字を英語名で絞り込み"));

    let grid = named(&content, "emoji-grid")
        .downcast::<gtk::GridView>()
        .unwrap();
    let model = grid.model().unwrap();
    let all_count = emojis::iter().count() as u32;
    assert_eq!(model.n_items(), all_count);

    toggle_btn(&content, "emoji-group-travel").set_active(true);
    let travel_count = emojis::Group::TravelAndPlaces.emojis().count() as u32;
    assert_eq!(model.n_items(), travel_count);

    toggle_btn(&content, "emoji-group-all").set_active(true);
    assert_eq!(model.n_items(), all_count);

    filter.set_text("rocket");
    let found_count = model.n_items();
    assert!(found_count > 0 && found_count < 20, "{found_count}");
    let pos = string_pos(&model, "🚀").expect("rocket emoji visible");
    grid.emit_by_name::<()>("activate", &[&pos]);
    let sent = drain(&seen);
    let picked = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::SetQuerySymbol(q, text)) => {
            q == "extension:rs" && text == "🚀"
        }
        _ => false,
    };
    assert!(sent.iter().any(picked), "{sent:?}");

    tab_theme.set_active(true);
    assert_eq!(stack.visible_child_name().as_deref(), Some("theme"));
    let theme_hint = filter.placeholder_text();
    assert_eq!(theme_hint.as_deref(), Some("アイコン名で絞り込み"));
}

#[test]
fn raw_entry_tracks_draft_and_commits_on_focus_out() {
    crate::on_gtk_thread(run_raw_entry_draft);
}

fn apply(query: &mut QueryBar, sent: Vec<Msg>) {
    for msg in sent {
        match msg {
            Msg::UpdateDraft(text) => query.set_draft(&text),
            Msg::CommitDraft => {
                let draft = query.draft.clone();
                assert!(query.submit(&draft).unwrap());
            }
            _ => {}
        }
    }
}

fn run_raw_entry_draft() {
    let (ctx, rx) = ctx_with_rx();
    let seen = listen(rx);
    let bar = Bar::new(&ctx);
    let pane = LeftPane::new(&ctx);
    let store = FavoritesStore::detached();
    let mut query = QueryBar::new(STAR_QUERY);
    bar.show(&query);
    pane.show(&store, &query);
    let raw = descendants(bar.header.upcast_ref())
        .into_iter()
        .find_map(|widget| widget.downcast::<gtk::Entry>().ok())
        .expect("the query bar has a raw entry");

    raw.set_text("project:sel");
    apply(&mut query, drain(&seen));
    assert_eq!(query.draft, "project:sel");
    assert_eq!(query.committed, STAR_QUERY);
    bar.show(&query);
    pane.show(&store, &query);
    let current = named(&pane.root, "left-pane-current");
    assert_eq!(current.tooltip_text().as_deref(), Some("project:sel"));
    let back = named(&pane.root, "left-pane-history");
    assert_eq!(row_icons(&back), history_icons(23, 1));
    let initial_rows = children(&back);
    assert_eq!(initial_rows[0], current);
    assert!(initial_rows[0].is_sensitive());
    assert!(initial_rows[1..].iter().all(|row| !row.is_sensitive()));

    leave_focus(&raw);
    apply(&mut query, drain(&seen));
    assert_eq!(query.committed, "project:sel");
    pane.show(&store, &query);
    let history = named(&pane.root, "left-pane-history");
    assert_eq!(row_icons(&history), history_icons(23, 2));
    let rows = children(&history);
    assert_eq!(rows[0], named(&pane.root, "left-pane-current"));
    assert!(rows[0].is_sensitive() && rows[1].is_sensitive());
    assert!(rows[2..].iter().all(|row| !row.is_sensitive()));
    let previous = rows[1].tooltip_text();
    assert_eq!(previous.as_deref(), Some(STAR_QUERY));
}

fn has_drag_source(widget: &gtk::Widget) -> bool {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items()).any(|index| {
        controllers
            .item(index)
            .and_downcast::<gtk::DragSource>()
            .is_some()
    })
}

fn emit_click_release(widget: &gtk::Widget) {
    let controllers = widget.observe_controllers();
    let gesture = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .find_map(|item| item.downcast::<gtk::GestureClick>().ok())
        .expect("the label must watch click release");
    gesture.emit_by_name::<()>("released", &[&1i32, &2.0f64, &2.0f64]);
}

#[test]
fn left_pane_buttons_keep_raw_focus_off_click_and_sync_jump() {
    crate::on_gtk_thread(run_left_pane_buttons_off_focus);
}

fn run_left_pane_buttons_off_focus() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let bar = Bar::new(&ctx);
    let pane = LeftPane::new(&ctx);
    let store = FavoritesStore::detached();
    let mut query = QueryBar::new("a:1");
    assert!(query.submit("b:2").unwrap());
    bar.show(&query);
    pane.show(&store, &query);

    let window = gtk::Window::new();
    window.set_titlebar(Some(&bar.header));
    overlay.set_child(Some(&pane.root));
    window.set_child(Some(&overlay));
    window.present();
    pump(Duration::from_millis(30));

    let buttons: Vec<gtk::Button> = descendants(pane.root.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Button>().ok())
        .collect();
    assert!(!buttons.is_empty());
    assert!(buttons
        .iter()
        .all(|b| !b.property::<bool>("focus-on-click")));

    let raw = descendants(bar.header.upcast_ref())
        .into_iter()
        .find_map(|widget| widget.downcast::<gtk::Entry>().ok())
        .unwrap();
    raw.set_visible(true);
    raw.grab_focus();
    raw.set_text("c:3");
    apply(&mut query, drain(&seen));

    let history = named(&pane.root, "left-pane-history");
    let rows = children(&history);
    assert_eq!(rows[0], named(&pane.root, "left-pane-current"));
    assert_eq!(icon_text(&rows[0]), "auto");
    assert_eq!(icon_text(&rows[1]), "auto");
    let back_btn = rows[1].clone().downcast::<gtk::Button>().unwrap();
    back_btn.emit_clicked();
    let sent = drain(&seen);
    assert!(
        sent.iter().all(|m| !matches!(m, Msg::CommitDraft)),
        "{sent:?}"
    );
    assert!(sent
        .iter()
        .any(|m| matches!(m, Msg::LeftPane(LeftPaneMsg::SelectHistory(1)))));

    assert!(query.select_history(1).unwrap());
    bar.show(&query);
    assert_eq!(raw.text(), "a:1");
    window.close();
}

#[test]
fn area_drag_source_survives_clear_and_zero_wheel_ignored() {
    crate::on_gtk_thread(run_area_drag_source_and_wheel);
}

fn run_area_drag_source_and_wheel() {
    let (ctx, _rx) = ctx_with_rx();
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    for i in 0..5 {
        store.add(&format!("a:{i}"), Some(i)).unwrap();
        store.add(&format!("b:{i}"), None).unwrap();
    }
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    for name in [
        "left-pane-pinned",
        "left-pane-favorites",
        "left-pane-history",
    ] {
        let area = named(&pane.root, name);
        assert!(has_drag_source(&area), "{name}");
        for row in children(&area) {
            assert!(!has_drag_source(&row), "{name} child");
        }
    }
    let pinned = named(&pane.root, "left-pane-pinned");
    assert!(!emit_scroll(&pinned, 0.0));
    assert!(emit_scroll(&pinned, 1.0));
}

#[test]
fn home_editor_preserves_cursor_opens_below_and_cancels_on_collapse() {
    crate::on_gtk_thread(run_home_editor_lifecycle);
}

fn run_home_editor_lifecycle() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    store.set_home("status:todo").unwrap();
    let query = QueryBar::new("status:todo");
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(500, 500, &overlay);
    pump(Duration::from_millis(20));

    let toggle = named(&pane.root, "left-pane-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    toggle.emit_clicked();
    pump(Duration::from_millis(40));

    let label = named(&pane.root, "left-pane-home-label");
    let entry = named(&pane.root, "left-pane-home-entry")
        .downcast::<gtk::Entry>()
        .unwrap();
    // Clicking the expanded home label navigates to home instead of editing.
    emit_click_release(&label);
    pump(Duration::from_millis(40));
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));
    assert!(label.is_visible());
    let sent = drain(&seen);
    assert!(
        sent.iter()
            .any(|m| matches!(m, Msg::SetQuery(q) if q == "status:todo")),
        "{sent:?}"
    );

    pane.start_home_edit();
    pump(Duration::from_millis(60));

    assert!(gtk::prelude::WidgetExt::is_visible(&entry));
    assert!(!label.is_visible());
    let first_card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .unwrap();
    let home = named(&pane.root, "left-pane-home");
    let bounds = home.compute_bounds(&overlay).unwrap();
    assert!(
        (first_card.margin_top() as f32) >= bounds.y() + bounds.height() - 1.0,
        "first margin_top={} bounds={bounds:?}",
        first_card.margin_top()
    );

    entry.set_text("status:");
    pump(Duration::from_millis(40));
    assert!(ctx.panel.is_open());

    let card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .unwrap();
    let home = named(&pane.root, "left-pane-home");
    let bounds = home.compute_bounds(&overlay).unwrap();
    assert!(
        (card.margin_top() as f32) >= bounds.y() + bounds.height() - 1.0,
        "margin_top={} bounds={bounds:?}",
        card.margin_top()
    );
    assert!(card.height() < 160, "card.height={}", card.height());

    let mut pos = 2;
    entry.set_position(2);
    entry.insert_text("x", &mut pos);
    pump(Duration::from_millis(20));
    assert_eq!(entry.text(), "stxatus:");
    assert_eq!(entry.position(), 2);
    assert!(crate::ui::focused_within(&entry));

    entry.set_text("a:1 |");
    entry.emit_activate();
    assert!(entry.has_css_class("left-pane-entry-error"));
    assert!(gtk::prelude::WidgetExt::is_visible(&entry));

    toggle.emit_clicked();
    pump(Duration::from_millis(20));
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));
    assert!(!entry.has_css_class("left-pane-entry-error"));
    assert!(!ctx.panel.is_open());
}

#[test]
fn separator_peaks_keep_upper_and_lower_in_distinct_halves() {
    crate::on_gtk_thread(run_separator_peaks_halves);
}

fn run_separator_peaks_halves() {
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    for i in 0..8 {
        store.add(&format!("p:{i}"), Some(i)).unwrap();
        store.add(&format!("f:{i}"), None).unwrap();
    }
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(320, 360, &overlay);
    pump(Duration::from_millis(25));

    let favorites = named(&pane.root, "left-pane-favorites");
    emit_scroll(&favorites, 1.0);
    pump(Duration::from_millis(40));

    let middle = named(&pane.root, "left-pane-sep-middle");
    assert!(!has_motion_controller(&middle));
    let fav_hdr = named(&middle, "left-pane-header-favorites");
    let upper = marker_btn(&middle, "left-pane-marker-upper").unwrap();
    let lower = marker_btn(&middle, "left-pane-marker-lower").unwrap();
    assert!(upper.is_visible() && lower.is_visible());
    let up_b = upper.compute_bounds(&middle).unwrap();
    let fav_b = fav_hdr.compute_bounds(&middle).unwrap();
    let lo_b = lower.compute_bounds(&middle).unwrap();
    assert!(up_b.y() + up_b.height() <= fav_b.y() + 0.5);
    assert!(fav_b.y() + fav_b.height() <= lo_b.y() + 0.5);

    pane.set_show_headers(false);
    pump(Duration::from_millis(30));
    assert!(!gtk::prelude::WidgetExt::is_visible(&fav_hdr));
    let up_b = upper.compute_bounds(&middle).unwrap();
    let lo_b = lower.compute_bounds(&middle).unwrap();
    assert!(up_b.y() + up_b.height() <= lo_b.y() + 0.5);
}

#[test]
fn icon_picker_after_flash_end_anchors_inside_window() {
    crate::on_gtk_thread(run_icon_picker_after_flash);
}

fn run_icon_picker_after_flash() {
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    store.add("project:selector", None).unwrap();
    let query = QueryBar::new(STAR_QUERY);
    pane.flash_favorite(0);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(600, 480, &overlay);
    pump(crate::ui::left_pane::FLASH + Duration::from_millis(50));

    pane.open_icon_picker(0);
    pump(Duration::from_millis(40));
    assert!(ctx.panel.is_open());
    let filter = named(&overlay, "icon-filter")
        .downcast::<gtk::Entry>()
        .unwrap();
    assert!(crate::ui::focused_within(&filter));
    let card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .unwrap();
    assert!(card.margin_start() > 0 && card.margin_top() > 0);
}

#[test]
fn renamer_edits_and_cancels_favorite_name() {
    crate::on_gtk_thread(run_renamer_edits);
}

fn run_renamer_edits() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    store.add("project:selector", None).unwrap();
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 400, &overlay);
    pump(Duration::from_millis(20));

    let toggle = named(&pane.root, "left-pane-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    toggle.emit_clicked();
    pump(Duration::from_millis(20));

    pane.begin_rename(0);
    let favorites = named(&pane.root, "left-pane-favorites");
    let entry = descendants(&favorites)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Entry>().ok())
        .expect("rename entry exists");
    entry.set_text("Aborted");
    press_key(&entry, gdk::Key::Escape);
    let sent = drain(&seen);
    let has_rename = |msgs: &[Msg]| {
        msgs.iter().any(|m| {
            matches!(m, Msg::LeftPane(LeftPaneMsg::RenameFavorite(..)))
        })
    };
    assert!(!has_rename(&sent), "{sent:?}");
    assert!(descendants(&favorites)
        .into_iter()
        .all(|w| !w.is::<gtk::Entry>()));

    pane.begin_rename(0);
    let entry = descendants(&favorites)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Entry>().ok())
        .expect("rename entry exists again");
    entry.set_text("Custom Name");
    entry.emit_activate();
    let sent = drain(&seen);
    let renamed = sent.iter().any(|msg| {
        matches!(
            msg,
            Msg::LeftPane(LeftPaneMsg::RenameFavorite(0, text))
                if text == "Custom Name"
        )
    });
    assert!(renamed, "{sent:?}");
}

#[test]
fn left_pane_stays_collapsed_beside_body_with_compact_separators() {
    crate::on_gtk_thread(run_left_pane_collapsed_and_separators);
}

fn run_left_pane_collapsed_and_separators() {
    let _css = ScopedCss::load();
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    let store = FavoritesStore::detached();
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.set_hexpand(true);
    right.set_vexpand(true);
    body.append(&pane.root);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&right);

    overlay.set_child(Some(&body));
    let _win = crate::test_window(1200, 780, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    assert!(!pane.root.compute_expand(gtk::Orientation::Horizontal));
    assert!(
        pane.root.width() <= 56,
        "collapsed left pane width={}",
        pane.root.width()
    );
    let bounds = [
        ("left-pane-sep-top", 40),
        ("left-pane-sep-middle", 50),
        ("left-pane-sep-bottom", 50),
        ("left-pane-sep-foot", 16),
    ];
    for (sep, limit) in bounds {
        let widget = named(&pane.root, sep);
        assert!(widget.height() <= limit, "{sep} h={}", widget.height());
    }
    pane.set_show_headers(false);
    pump(Duration::from_millis(40));
    for (sep, _) in bounds {
        let widget = named(&pane.root, sep);
        assert!(widget.height() <= 24, "{sep} off h={}", widget.height());
    }
    pane.set_show_headers(true);
    pump(Duration::from_millis(40));

    let history = named(&pane.root, "left-pane-history");
    let rows = children(&history);
    assert!(rows.len() >= 3);
    assert_eq!(row_icons(&history), history_icons(rows.len(), 1));
    assert!(rows[0].is_sensitive());
    assert!(rows[1..].iter().all(|row| !row.is_sensitive()));
    assert!(!has_named(&pane.root, "left-pane-history-pointer"));
    let scale = named(&pane.root, "left-pane-history-scale");
    assert!(gtk::prelude::WidgetExt::is_visible(&scale));
    assert!(!scale.can_target());
    let ticks = row_ticks(&history);
    assert_eq!(ticks[0], "━");
    assert!(ticks[1..].iter().all(|tick| tick.is_empty()));

    let toggle = named(&pane.root, "left-pane-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    toggle.emit_clicked();
    pump(Duration::from_millis(60));
    assert!(
        pane.root.width() <= 248 && pane.root.width() >= 200,
        "expanded left pane width={}",
        pane.root.width()
    );

    toggle.emit_clicked();
    pump(Duration::from_millis(60));
    assert!(
        pane.root.width() <= 56,
        "re-collapsed left pane width={}",
        pane.root.width()
    );
}

#[test]
fn home_editor_settles_when_candidate_panel_closes_after_taking_focus() {
    crate::on_gtk_thread(run_home_editor_panel_focus_settle);
}

fn run_home_editor_panel_focus_settle() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let store = FavoritesStore::detached();
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(500, 500, &overlay);
    pump(Duration::from_millis(20));

    let toggle = named(&pane.root, "left-pane-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    toggle.emit_clicked();
    pump(Duration::from_millis(30));

    let label = named(&pane.root, "left-pane-home-label");
    let entry = named(&pane.root, "left-pane-home-entry")
        .downcast::<gtk::Entry>()
        .unwrap();
    pane.start_home_edit();
    pump(Duration::from_millis(60));

    entry.set_text("status:");
    pump(Duration::from_millis(40));
    assert!(ctx.panel.is_open());

    let card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .unwrap();
    let scroller = descendants(&card)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
        .unwrap();
    assert!(crate::pump_until(Duration::from_secs(2), || {
        scroller.is_mapped()
    }));
    scroller.set_can_focus(true);
    assert!(scroller.grab_focus());
    pump(Duration::from_millis(30));
    assert!(gtk::prelude::WidgetExt::is_visible(&entry));

    ctx.panel.close();
    pump(Duration::from_millis(50));
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));
    assert!(label.is_visible());
    let sent = drain(&seen);
    assert!(
        sent.iter().any(|m| matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::SetHome(t)) if t == "status:"
        )),
        "{sent:?}"
    );
}

#[test]
fn flash_end_does_not_interrupt_active_favorite_rename() {
    crate::on_gtk_thread(run_flash_end_during_rename);
}

fn run_flash_end_during_rename() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    store.add("project:selector", None).unwrap();
    let query = QueryBar::new(STAR_QUERY);
    pane.flash_favorite(0);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 400, &overlay);
    pump(Duration::from_millis(20));

    let toggle = named(&pane.root, "left-pane-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    toggle.emit_clicked();
    pump(Duration::from_millis(20));

    pane.begin_rename(0);
    let favorites = named(&pane.root, "left-pane-favorites");
    let entry = descendants(&favorites)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Entry>().ok())
        .expect("rename entry exists");
    entry.set_text("Typing");
    pump(crate::ui::left_pane::FLASH + Duration::from_millis(50));

    let entry_now = descendants(&favorites)
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Entry>().ok());
    assert!(entry_now.is_some());
    assert_eq!(entry_now.unwrap().text(), "Typing");
    assert!(drain(&seen).is_empty());
}

#[test]
fn home_editor_escape_reflects_external_home_update() {
    crate::on_gtk_thread(run_home_editor_escape_sync);
}

fn run_home_editor_escape_sync() {
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    store.set_home("status:todo").unwrap();
    let query = QueryBar::new("status:todo");
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 400, &overlay);
    pump(Duration::from_millis(20));

    let toggle = named(&pane.root, "left-pane-toggle")
        .downcast::<gtk::Button>()
        .unwrap();
    toggle.emit_clicked();
    pump(Duration::from_millis(20));

    let label = named(&pane.root, "left-pane-home-label")
        .downcast::<gtk::Label>()
        .unwrap();
    let entry = named(&pane.root, "left-pane-home-entry")
        .downcast::<gtk::Entry>()
        .unwrap();
    pane.start_home_edit();
    pump(Duration::from_millis(40));

    store.set_home("extension:rs").unwrap();
    pane.show(&store, &query);
    press_key(&entry, gdk::Key::Escape);
    assert_eq!(label.text(), "extension:rs");
}
