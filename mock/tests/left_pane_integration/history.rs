use super::*;

#[test]
fn history_keeps_current_row_centered_while_navigating_and_committing() {
    crate::on_gtk_thread(run_history_centered_navigation);
}

fn run_history_centered_navigation() {
    let _css = ScopedCss::load();
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let store = FavoritesStore::detached();
    let mut query = QueryBar::new(STAR_QUERY);
    for i in 0..14 {
        assert!(query.submit(&format!("q:{i:02}")).unwrap());
    }
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 680, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let history = named(&pane.root, "left-pane-history");
    let rows = children(&history);
    assert!(rows.len() >= 11, "rows={}", rows.len());
    let visible_rows = rows.len();
    let initial_ticks = ["━", "", "-", "", "━", "", "-", "", "━", "", "-"];
    assert_history_state(
        &pane,
        visible_rows,
        "q:13",
        0,
        "q:13",
        &initial_ticks,
    );

    assert!(query.select_history(3).unwrap());
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert_history_state(
        &pane,
        visible_rows,
        "q:13",
        3,
        "q:10",
        &initial_ticks,
    );

    assert!(emit_scroll(&history, 1.0));
    let sent = drain(&seen);
    assert!(
        sent.iter().any(|m| matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::ScrollHistory(1, n))
                if *n == visible_rows
        )),
        "{sent:?}"
    );
    query.scroll_history(1, visible_rows).unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    let shifted_ticks = ["", "-", "", "━", "", "-", "", "━", "", "-"];
    assert_history_state(
        &pane,
        visible_rows,
        "q:12",
        2,
        "q:10",
        &shifted_ticks,
    );

    query.scroll_history(15, visible_rows).unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    let rows = children(&history);
    let last = rows.last().unwrap();
    assert_eq!(last.tooltip_text().as_deref(), Some(STAR_QUERY));
    assert_eq!(tick_symbol(last), "-");

    assert!(query.submit("q:99").unwrap());
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert_history_state(
        &pane,
        visible_rows,
        "q:99",
        0,
        "q:99",
        &initial_ticks,
    );
    let rows = children(&history);
    assert_eq!(rows[1].tooltip_text().as_deref(), Some("q:13"));
    assert_eq!(rows[2].tooltip_text().as_deref(), Some("q:12"));

    assert!(query.submit("q:10").unwrap());
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert_history_state(
        &pane,
        visible_rows,
        "q:10",
        0,
        "q:10",
        &initial_ticks,
    );
    let rows = children(&history);
    assert_eq!(rows[1].tooltip_text().as_deref(), Some("q:99"));
    let count = rows
        .iter()
        .filter(|row| row.tooltip_text().as_deref() == Some("q:10"))
        .count();
    assert_eq!(count, 1);
}

#[test]
fn history_separator_arrows_track_scroll_and_unloaded_disk_entries() {
    crate::on_gtk_thread(run_history_separator_arrows);
}

fn run_history_separator_arrows() {
    let _css = ScopedCss::load();
    let dir = temp_home("hist-sep-arrows");
    let lines: String = (0..25).map(|i| format!("name:q{i:02}\n")).collect();
    fs::write(dir.join(HISTORY_FILE), lines).unwrap();
    let history = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
    let mut query = QueryBar::with_history(history, "name:q25").unwrap();
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    pane.show(&FavoritesStore::detached(), &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 600, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let hist_box = named(&pane.root, "left-pane-history");
    let visible_rows = children(&hist_box).len();
    assert!(visible_rows < 19, "rows={visible_rows}");
    let bottom = named(&pane.root, "left-pane-sep-bottom");
    let foot = named(&pane.root, "left-pane-sep-foot");
    let bottom_lower = marker_btn(&bottom, "left-pane-marker-lower")
        .expect("bottom lower peak");
    let foot_upper =
        marker_btn(&foot, "left-pane-marker-upper").expect("foot upper peak");
    assert!(marker_btn(&foot, "left-pane-marker-lower").is_none());
    assert!(!bottom_lower.is_visible());
    assert!(foot_upper.is_visible());

    foot_upper.emit_clicked();
    let sent = drain(&seen);
    assert!(
        sent.iter().any(|m| matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::ScrollHistory(1, n))
                if *n == visible_rows
        )),
        "{sent:?}"
    );

    let end_loaded = (19 - visible_rows) as isize;
    query.scroll_history(end_loaded, visible_rows).unwrap();
    pane.show(&FavoritesStore::detached(), &query);
    pump(Duration::from_millis(30));
    let rows = children(&hist_box);
    let last = rows.last().unwrap();
    assert_eq!(last.tooltip_text().as_deref(), Some("name:q07"));
    assert!(bottom_lower.is_visible());
    assert!(foot_upper.is_visible());

    query.scroll_history(10, visible_rows).unwrap();
    pane.show(&FavoritesStore::detached(), &query);
    pump(Duration::from_millis(30));
    let rows = children(&hist_box);
    let last = rows.last().unwrap();
    assert_eq!(last.tooltip_text().as_deref(), Some("name:q00"));
    assert!(bottom_lower.is_visible());
    assert!(!foot_upper.is_visible());

    bottom_lower.emit_clicked();
    let sent = drain(&seen);
    let back = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::ScrollHistory(-1, n)) => *n == visible_rows,
        _ => false,
    };
    assert!(sent.iter().any(back), "{sent:?}");
}

#[test]
fn history_deduplicates_reexecuted_and_disk_entries_keeping_newest() {
    crate::on_gtk_thread(run_history_dedup_ui);
}

fn history_queries(history: &gtk::Widget) -> Vec<Option<String>> {
    children(history)
        .into_iter()
        .filter(|row| row.is_sensitive())
        .map(|row| row.tooltip_text().map(|text| text.to_string()))
        .collect()
}

fn run_history_dedup_ui() {
    let _css = ScopedCss::load();
    let dir = temp_home("hist-dedup-ui");
    let seed = "name:q00\nname:q01\nname:q02\nname:q01\nname:q00\nname:q03\n";
    fs::write(dir.join(HISTORY_FILE), seed).unwrap();
    let history = HistoryStore::open_tail(dir.to_path_buf(), 2).unwrap();
    let mut query = QueryBar::with_history(history, "name:q01").unwrap();
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    pane.show(&FavoritesStore::detached(), &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 600, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let hist_box = named(&pane.root, "left-pane-history");
    let want = vec![
        Some("name:q01".into()),
        Some("name:q03".into()),
        Some("name:q00".into()),
        Some("name:q02".into()),
    ];
    assert_eq!(history_queries(&hist_box), want);
    let ticks = row_ticks(&hist_box);
    assert_eq!(&ticks[..4], ["━", "", "-", ""]);
    assert!(ticks[4..].iter().all(|tick| tick.is_empty()));

    assert!(query.select_history(2).unwrap());
    pane.show(&FavoritesStore::detached(), &query);
    pump(Duration::from_millis(30));
    assert_eq!(history_queries(&hist_box), want);
    let rows = children(&hist_box);
    assert_eq!(rows[2], named(&pane.root, "left-pane-current"));

    assert!(query.submit("name:q00").unwrap());
    pane.show(&FavoritesStore::detached(), &query);
    pump(Duration::from_millis(30));
    let promoted = vec![
        Some("name:q00".into()),
        Some("name:q01".into()),
        Some("name:q03".into()),
        Some("name:q02".into()),
    ];
    assert_eq!(history_queries(&hist_box), promoted);
    let ticks = row_ticks(&hist_box);
    assert_eq!(&ticks[..4], ["━", "", "-", ""]);
    let saved = fs::read_to_string(dir.join(HISTORY_FILE)).unwrap();
    assert_eq!(saved, format!("{seed}name:q01\nname:q00\n"));
}

#[test]
fn history_row_can_configure_and_retain_icon_without_favoriting() {
    crate::on_gtk_thread(run_history_icon_without_favoriting);
}

fn open_history_picker_with_symbol(
    ctx: &Ctx,
    overlay: &gtk::Overlay,
    pane: &LeftPane,
    seen: &RefCell<Vec<Msg>>,
    query: &str,
    symbol: &str,
) {
    pane.open_history_icon_picker(query);
    pump(Duration::from_millis(40));
    assert!(ctx.panel.is_open());
    let card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .unwrap();
    assert!(card.margin_start() > 0 && card.margin_top() > 0);
    let entry = named(overlay, "icon-symbol")
        .downcast::<gtk::Entry>()
        .unwrap();
    entry.set_text(symbol);
    entry.emit_activate();
    let sent = drain(seen);
    let picked = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::SetQuerySymbol(q, raw)) => {
            q == query && raw == symbol
        }
        _ => false,
    };
    assert!(sent.iter().any(picked), "{sent:?}");
}

fn run_history_icon_without_favoriting() {
    let dir = temp_home("hist-icon");
    let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    let history = HistoryStore::open_tail(dir.to_path_buf(), 32).unwrap();
    let mut query = QueryBar::with_history(history, "").unwrap();
    assert!(query.submit("status:wip").unwrap());
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(600, 480, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let menu = history_menu(&ctx, &history_row("status:wip", false, false));
    let expected = state(&[
        ("お気に入りに登録", true),
        ("ピン留めする", true),
        ("アイコンを変更", true),
        ("ホームに設定", true),
    ]);
    assert_eq!(menu_state(&menu), expected);
    click_menu_item(&menu, "アイコンを変更");
    let sent = drain(&seen);
    let opened = |msg: &Msg| match msg {
        Msg::LeftPane(LeftPaneMsg::OpenHistoryIconPicker(q)) => {
            q == "status:wip"
        }
        _ => false,
    };
    assert!(sent.iter().any(opened), "{sent:?}");

    open_history_picker_with_symbol(
        &ctx,
        &overlay,
        &pane,
        &seen,
        "status:wip",
        "★",
    );

    store.set_query_symbol("status:wip", "★").unwrap();
    pane.show(&store, &query);
    let current = || named(&pane.root, "left-pane-current");
    assert!(!has_fav_badge(&current()));
    assert_eq!(icon_text(&current()), "★");

    let reloaded = FavoritesStore::load(dir.to_path_buf()).unwrap();
    pane.show(&reloaded, &query);
    assert_eq!(icon_text(&current()), "★");

    assert_eq!(store.toggle_current("status:wip").unwrap(), Some(0));
    pane.show(&store, &query);
    let favorites = named(&pane.root, "left-pane-favorites");
    assert_eq!(row_icons(&favorites), ["★"]);
    assert_eq!(icon_text(&current()), "★");
    assert!(has_fav_badge(&current()));

    assert_eq!(store.toggle_current("status:wip").unwrap(), None);
    pane.show(&store, &query);
    assert!(!has_fav_badge(&current()));
    assert_eq!(icon_text(&current()), "★");

    store.clear_query_icon("status:wip").unwrap();
    pane.show(&store, &query);
    assert_eq!(icon_text(&current()), "auto");
}

fn assert_rgba(actual: gdk::RGBA, rgb: (u8, u8, u8)) {
    let eps = 0.02;
    let expected = (
        f32::from(rgb.0) / 255.0,
        f32::from(rgb.1) / 255.0,
        f32::from(rgb.2) / 255.0,
    );
    assert!((actual.red() - expected.0).abs() < eps, "{actual:?}");
    assert!((actual.green() - expected.1).abs() < eps, "{actual:?}");
    assert!((actual.blue() - expected.2).abs() < eps, "{actual:?}");
    assert!((actual.alpha() - 1.0).abs() < eps, "{actual:?}");
}

#[test]
fn identicon_follows_theme_color_and_stays_transparent() {
    crate::on_gtk_thread(run_identicon_theme_color);
}

fn theme_css(rgb: &str) -> ScopedCss {
    ScopedCss::load_str(&format!(
        ".identicon, .left-pane-history-scale {{ color: rgb({rgb}); }}"
    ))
}

fn run_identicon_theme_color() {
    let _css1 = theme_css("25, 50, 75");
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    let store = FavoritesStore::detached();
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(320, 320, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let history = named(&pane.root, "left-pane-history");
    let row0 = children(&history).into_iter().next().unwrap();
    let icon = unwrap_icon(row_icon(&row0));
    assert!(icon.has_css_class("identicon"));
    assert_rgba(icon.color(), (25, 50, 75));
    let scale = named(&pane.root, "left-pane-history-scale");
    assert!(scale.has_css_class("left-pane-history-scale"));
    assert_rgba(scale.color(), (25, 50, 75));

    let _css2 = theme_css("200, 100, 50");
    pump(Duration::from_millis(30));
    assert_rgba(icon.color(), (200, 100, 50));
    assert_rgba(scale.color(), (200, 100, 50));
}
