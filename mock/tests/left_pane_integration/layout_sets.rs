use super::*;

fn area_counts(pane: &LeftPane) -> (usize, usize, usize) {
    let p = children(&named(&pane.root, "left-pane-pinned")).len();
    let f = children(&named(&pane.root, "left-pane-favorites")).len();
    let h = children(&named(&pane.root, "left-pane-history")).len();
    (p, f, h)
}

fn total_rows(pane: &LeftPane) -> usize {
    let (p, f, h) = area_counts(pane);
    p + f + h
}

fn seed_store(pinned: usize, favs: usize) -> FavoritesStore {
    let mut store = FavoritesStore::detached();
    for i in 0..pinned {
        store.add(&format!("pin:{i}"), Some(i)).unwrap();
    }
    for i in 0..favs {
        store.add(&format!("fav:{i}"), None).unwrap();
    }
    store
}

fn seed_history(count: usize) -> QueryBar {
    let mut query = QueryBar::new(STAR_QUERY);
    for i in 1..count {
        assert!(query.submit(&format!("h:{i:02}")).unwrap());
    }
    query
}

fn has_drop_target(widget: &gtk::Widget) -> bool {
    has_controller::<gtk::DropTarget>(widget)
}

fn header_btn(pane: &LeftPane, name: &str) -> gtk::Button {
    named(&pane.root, name).downcast::<gtk::Button>().unwrap()
}

fn find_click_gesture(widget: &gtk::Widget, btn: u32) -> gtk::GestureClick {
    let ctrls = widget.observe_controllers();
    for index in 0..ctrls.n_items() {
        let item = ctrls.item(index);
        let Some(click) = item.and_downcast::<gtk::GestureClick>() else {
            continue;
        };
        if click.button() == btn {
            return click;
        }
    }
    panic!("missing click gesture for button {btn}");
}

fn emit_middle_release(widget: &gtk::Widget) {
    let click = find_click_gesture(widget, gdk::BUTTON_MIDDLE);
    click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
}

fn emit_secondary_press(widget: &gtk::Widget) {
    let click = find_click_gesture(widget, gdk::BUTTON_SECONDARY);
    click.emit_by_name::<()>("pressed", &[&1i32, &8.0f64, &8.0f64]);
}

fn find_drag_gesture(widget: &gtk::Widget) -> gtk::GestureDrag {
    let ctrls = widget.observe_controllers();
    for index in 0..ctrls.n_items() {
        let item = ctrls.item(index);
        if let Some(drag) = item.and_downcast::<gtk::GestureDrag>() {
            return drag;
        }
    }
    panic!("missing drag gesture");
}

fn header_label_visible(btn: &gtk::Button) -> bool {
    for child in descendants(btn.upcast_ref()) {
        if child.has_css_class("left-pane-header-title") {
            return gtk::prelude::WidgetExt::is_visible(&child);
        }
    }
    false
}

fn has_class_descendant(root: &gtk::Widget, class: &str) -> bool {
    descendants(root)
        .into_iter()
        .any(|w| w.has_css_class(class))
}

fn assert_header_bg_fills(hdr: &gtk::Button) {
    let bg = descendants(hdr.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("left-pane-header-bg"))
        .expect("header bg exists");
    assert!(gtk::prelude::WidgetExt::is_visible(&bg));
    assert!(!bg.can_target());
    let outer = hdr.compute_bounds(hdr).expect("header bounds");
    let inner = bg.compute_bounds(hdr).expect("bg bounds");
    assert!((inner.width() - outer.width()).abs() <= 0.5, "{inner:?}");
    assert!((inner.height() - outer.height()).abs() <= 0.5, "{inner:?}");
}

fn visible_sep_count(root: &gtk::Widget) -> usize {
    descendants(root)
        .into_iter()
        .filter(|w| w.is::<gtk::Separator>())
        .filter(|w| gtk::prelude::WidgetExt::is_visible(w))
        .count()
}

fn assert_headers_visible(pane: &LeftPane, want: bool) {
    let names = [
        "left-pane-header-pinned",
        "left-pane-header-favorites",
        "left-pane-header-history",
    ];
    for name in names {
        let btn = header_btn(pane, name);
        assert_eq!(gtk::prelude::WidgetExt::is_visible(&btn), want, "{name}");
    }
}

fn has_focus_msg(msgs: &[Msg], area: PaneArea) -> bool {
    msgs.iter().any(|msg| {
        matches!(
            msg,
            Msg::LeftPane(LeftPaneMsg::TogglePaneFocus(found))
                if *found == area
        )
    })
}

fn take_split_msg(msgs: &[Msg]) -> Option<PaneSplit> {
    for msg in msgs {
        if let Msg::LeftPane(LeftPaneMsg::SetLeftPaneSplit(split)) = msg {
            return Some(*split);
        }
    }
    None
}

#[test]
fn left_pane_headers_toggle_focus_keep_empty_pinned_and_hide_via_prefs() {
    crate::on_gtk_thread(run_left_pane_headers_and_focus);
}

fn run_left_pane_headers_and_focus() {
    let _css = ScopedCss::load();
    let (ctx, overlay, _rx) = ctx_with_overlay();
    let pane = LeftPane::new(&ctx);
    let store = seed_store(8, 8);
    let query = seed_history(12);
    pane.show(&store, &query);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.set_hexpand(true);
    body.append(&pane.root);
    body.append(&right);

    overlay.set_child(Some(&body));
    let _win = crate::test_window(400, 600, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    assert_headers_visible(&pane, true);
    assert!(pane.root.width() <= 56);
    let pin_hdr = header_btn(&pane, "left-pane-header-pinned");
    let fav_hdr = header_btn(&pane, "left-pane-header-favorites");
    let hist_hdr = header_btn(&pane, "left-pane-header-history");
    for hdr in [&pin_hdr, &fav_hdr, &hist_hdr] {
        let has =
            has_class_descendant(hdr.upcast_ref(), "left-pane-header-band");
        assert!(has);
        assert_header_bg_fills(hdr);
    }
    let middle = named(&pane.root, "left-pane-sep-middle");
    assert_eq!(visible_sep_count(&middle), 2);
    assert!(!header_label_visible(&pin_hdr));

    hist_hdr.emit_clicked();
    pump(Duration::from_millis(30));
    assert!(hist_hdr.has_css_class("left-pane-header-focused"));
    assert!(pane.root.width() <= 56);
    hist_hdr.emit_clicked();
    pump(Duration::from_millis(30));
    assert!(!hist_hdr.has_css_class("left-pane-header-focused"));

    let toggle = header_btn(&pane, "left-pane-toggle");
    toggle.emit_clicked();
    wait_for_width(fav_hdr.upcast_ref(), 200);
    assert!(header_label_visible(&pin_hdr));
    assert!(header_label_visible(&fav_hdr));
    assert!(header_label_visible(&hist_hdr));
    assert_header_bg_fills(&fav_hdr);

    let base = area_counts(&pane);
    hist_hdr.emit_clicked();
    let hist_focus = area_counts(&pane);
    assert_eq!((hist_focus.0, hist_focus.1), (1, 1));
    assert!(hist_focus.2 > base.2, "{hist_focus:?} vs {base:?}");
    assert!(hist_hdr.has_css_class("left-pane-header-focused"));

    fav_hdr.emit_clicked();
    let fav_focus = area_counts(&pane);
    assert!(fav_focus.1 > 1, "{fav_focus:?}");
    assert!(fav_hdr.has_css_class("left-pane-header-focused"));
    assert!(!hist_hdr.has_css_class("left-pane-header-focused"));

    fav_hdr.emit_clicked();
    assert_eq!(area_counts(&pane), base);
    assert!(!fav_hdr.has_css_class("left-pane-header-focused"));

    let no_pin = seed_store(0, 8);
    pane.show(&no_pin, &query);
    pump(Duration::from_millis(30));
    assert!(gtk::prelude::WidgetExt::is_visible(&pin_hdr));
    assert!(has_drop_target(pin_hdr.upcast_ref()));
    pin_hdr.emit_clicked();
    assert!(!pin_hdr.has_css_class("left-pane-header-focused"));
    assert_eq!(area_counts(&pane).0, 0);

    let before_hide = total_rows(&pane);
    pane.set_show_headers(false);
    pump(Duration::from_millis(30));
    assert_headers_visible(&pane, false);
    assert_eq!(visible_sep_count(&middle), 1);
    assert!(total_rows(&pane) > before_hide);
}

#[test]
fn left_pane_middle_click_and_area_menu_toggle_focus_and_reset_split() {
    crate::on_gtk_thread(run_middle_click_and_area_menu);
}

fn run_middle_click_and_area_menu() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let store = seed_store(8, 8);
    let query = seed_history(12);
    pane.set_show_headers(false);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(320, 600, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let base = area_counts(&pane);
    let history = named(&pane.root, "left-pane-history");
    emit_middle_release(&history);
    let expanded = area_counts(&pane);
    assert_eq!((expanded.0, expanded.1), (1, 1));
    assert!(expanded.2 > base.2, "{expanded:?} vs {base:?}");

    emit_middle_release(&history);
    assert_eq!(area_counts(&pane), base);

    let no_pin = seed_store(0, 8);
    pane.show(&no_pin, &query);
    let pinned = named(&pane.root, "left-pane-pinned");
    let empty_base = area_counts(&pane);
    emit_middle_release(&pinned);
    assert_eq!(area_counts(&pane), empty_base);

    let menu = area_menu(&ctx, PaneArea::Favorites, None, true, true);
    assert_eq!(
        menu_state(&menu),
        state(&[("お気に入りを広げる", true), ("配分をリセット", true)])
    );
    click_menu_item(&menu, "お気に入りを広げる");
    click_menu_item(&menu, "配分をリセット");
    let msgs = drain(&seen);
    assert!(has_focus_msg(&msgs, PaneArea::Favorites), "{msgs:?}");
    assert_eq!(take_split_msg(&msgs), Some(PaneSplit::default()));

    let empty_menu = area_menu(&ctx, PaneArea::Pinned, None, false, false);
    assert_eq!(
        menu_state(&empty_menu),
        state(&[("ピン留めを広げる", false), ("配分をリセット", false)])
    );
    let back = Some(PaneArea::History);
    let focused_menu = area_menu(&ctx, PaneArea::History, back, true, false);
    assert_eq!(
        menu_state(&focused_menu),
        state(&[("元の高さに戻す", true), ("配分をリセット", false)])
    );

    let favorites = named(&pane.root, "left-pane-favorites");
    let row = children(&favorites).into_iter().next().unwrap();
    emit_secondary_press(&row);
    pump(Duration::from_millis(30));
    assert!(ctx.panel.is_open());
    let card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .unwrap();
    let panel_menu = card.first_child().and_downcast::<gtk::Box>().unwrap();
    let labels: Vec<String> = menu_state(&panel_menu)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert!(labels.contains(&"アイコンを変更".to_string()), "{labels:?}");
    assert!(
        labels.contains(&"お気に入りを広げる".to_string()),
        "{labels:?}"
    );
    assert!(labels.contains(&"配分をリセット".to_string()), "{labels:?}");
    ctx.panel.close();
}

fn sep_center_in_scroller(
    scroller: &gtk::Widget,
    sep: &gtk::Widget,
) -> (f64, f64) {
    let local = gtk::graphene::Point::new(
        sep.width() as f32 / 2.0,
        sep.height() as f32 / 2.0,
    );
    let mapped = sep.compute_point(scroller, &local).unwrap();
    (f64::from(mapped.x()), f64::from(mapped.y()))
}

fn emit_drag_step(drag: &gtk::GestureDrag, x: f64, y: f64, dy: f64) {
    drag.emit_by_name::<()>("drag-begin", &[&x, &y]);
    drag.emit_by_name::<()>("drag-update", &[&0.0f64, &dy]);
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &dy]);
}

fn emit_drag_cancel(drag: &gtk::GestureDrag) {
    let seq: Option<&gdk::EventSequence> = None;
    drag.emit_by_name::<()>("cancel", &[&seq]);
}

fn assert_header_drag_dirs(
    pane: &LeftPane,
    want_fav: (bool, bool),
    want_hist: (bool, bool),
) {
    let pin = header_btn(pane, "left-pane-header-pinned");
    let fav = header_btn(pane, "left-pane-header-favorites");
    let hist = header_btn(pane, "left-pane-header-history");
    assert!(!pin.has_css_class("left-pane-header-drag-up"));
    assert!(!pin.has_css_class("left-pane-header-drag-down"));
    assert_eq!(fav.has_css_class("left-pane-header-drag-up"), want_fav.0);
    assert_eq!(fav.has_css_class("left-pane-header-drag-down"), want_fav.1);
    assert_eq!(hist.has_css_class("left-pane-header-drag-up"), want_hist.0);
    assert_eq!(
        hist.has_css_class("left-pane-header-drag-down"),
        want_hist.1
    );
}

#[test]
fn left_pane_separator_drag_updates_split_clears_focus_and_emits_save() {
    crate::on_gtk_thread(run_left_pane_separator_drag);
}

fn run_left_pane_separator_drag() {
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let store = seed_store(8, 8);
    let query = seed_history(12);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(320, 600, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let base = area_counts(&pane);
    pane.toggle_focus(PaneArea::History);
    pump(Duration::from_millis(40));
    let hist_hdr = header_btn(&pane, "left-pane-header-history");
    assert!(hist_hdr.has_css_class("left-pane-header-focused"));
    let focused_counts = area_counts(&pane);

    let scroller = named(&pane.root, "left-pane-scroller");
    let drag = find_drag_gesture(&scroller);
    let (hx, hy) = sep_center_in_scroller(&scroller, hist_hdr.upcast_ref());

    assert_header_drag_dirs(&pane, (false, false), (false, false));
    drag.emit_by_name::<()>("drag-begin", &[&hx, &hy]);
    assert!(hist_hdr.has_css_class("left-pane-header-focused"));
    assert_header_drag_dirs(&pane, (false, false), (false, true));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &0.0f64]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));

    emit_drag_step(&drag, hx, hy, 2.0);
    assert_eq!(area_counts(&pane), focused_counts);
    assert!(hist_hdr.has_css_class("left-pane-header-focused"));
    assert!(take_split_msg(&drain(&seen)).is_none());

    drag.emit_by_name::<()>("drag-begin", &[&hx, &hy]);
    assert_header_drag_dirs(&pane, (false, false), (false, true));
    drag.emit_by_name::<()>("drag-update", &[&0.0f64, &64.0f64]);
    assert!(!hist_hdr.has_css_class("left-pane-header-focused"));
    assert_header_drag_dirs(&pane, (false, false), (true, true));
    drag.emit_by_name::<()>("drag-update", &[&0.0f64, &0.0f64]);
    assert_header_drag_dirs(&pane, (false, false), (false, true));
    drag.emit_by_name::<()>("drag-update", &[&0.0f64, &640.0f64]);
    assert_header_drag_dirs(&pane, (false, false), (true, false));
    drag.emit_by_name::<()>("drag-update", &[&0.0f64, &64.0f64]);
    assert_header_drag_dirs(&pane, (false, false), (true, true));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &64.0f64]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));
    let after = area_counts(&pane);
    assert_eq!(after.0, focused_counts.0);
    assert_eq!(after.1, focused_counts.1 + 2);
    assert_eq!(after.2, focused_counts.2 - 2);
    let split = take_split_msg(&drain(&seen)).expect("saved custom split");
    assert!(split.is_custom());

    let fav_hdr = header_btn(&pane, "left-pane-header-favorites");
    let (fx, fy) = sep_center_in_scroller(&scroller, fav_hdr.upcast_ref());
    drag.emit_by_name::<()>("drag-begin", &[&fx, &fy]);
    assert_header_drag_dirs(&pane, (false, true), (false, false));
    emit_drag_cancel(&drag);
    assert_header_drag_dirs(&pane, (false, false), (false, false));

    let pin_hdr = header_btn(&pane, "left-pane-header-pinned");
    let (px, py) = sep_center_in_scroller(&scroller, pin_hdr.upcast_ref());
    drag.emit_by_name::<()>("drag-begin", &[&px, &py]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &0.0f64]);

    emit_drag_step(&drag, fx, fy, 32.0);
    let mid = area_counts(&pane);
    assert_eq!(mid, (after.0 + 1, after.1 - 1, after.2));
    assert!(take_split_msg(&drain(&seen)).is_some());

    let (fx, fy) = sep_center_in_scroller(&scroller, fav_hdr.upcast_ref());
    drag.emit_by_name::<()>("drag-begin", &[&fx, &fy]);
    assert_header_drag_dirs(&pane, (true, true), (false, false));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &0.0f64]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));

    pane.set_split(PaneSplit::default());
    assert_eq!(area_counts(&pane), base);

    pane.set_show_headers(false);
    pump(Duration::from_millis(30));
    let hidden_base = area_counts(&pane);
    let bottom = named(&pane.root, "left-pane-sep-bottom");
    let (bx, by) = sep_center_in_scroller(&scroller, &bottom);
    emit_drag_step(&drag, bx, by, -32.0);
    assert_eq!(area_counts(&pane).2, hidden_base.2 + 1);
    assert!(take_split_msg(&drain(&seen)).is_some());

    pane.set_show_headers(true);
    pane.show(&seed_store(0, 8), &query);
    pump(Duration::from_millis(30));
    let (fx, fy) = sep_center_in_scroller(&scroller, fav_hdr.upcast_ref());
    drag.emit_by_name::<()>("drag-begin", &[&fx, &fy]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &0.0f64]);

    pane.show(&seed_store(1, 8), &query);
    pump(Duration::from_millis(30));
    let (fx, fy) = sep_center_in_scroller(&scroller, fav_hdr.upcast_ref());
    drag.emit_by_name::<()>("drag-begin", &[&fx, &fy]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &0.0f64]);

    pane.show(&seed_store(0, 1), &query);
    pump(Duration::from_millis(30));
    let (hx, hy) = sep_center_in_scroller(&scroller, hist_hdr.upcast_ref());
    drag.emit_by_name::<()>("drag-begin", &[&hx, &hy]);
    assert_header_drag_dirs(&pane, (false, false), (false, false));
    drag.emit_by_name::<()>("drag-end", &[&0.0f64, &0.0f64]);
}

fn header_title_text(btn: &gtk::Button) -> String {
    for child in descendants(btn.upcast_ref()) {
        if child.has_css_class("left-pane-header-title") {
            let label = child.downcast::<gtk::Label>().unwrap();
            return label.text().to_string();
        }
    }
    panic!("missing header title label");
}

fn header_icon_text(btn: &gtk::Button) -> String {
    for child in descendants(btn.upcast_ref()) {
        if child.has_css_class("left-pane-header-symbol") {
            let label = child.downcast::<gtk::Label>().unwrap();
            return label.text().to_string();
        }
        if let Some(image) = child.downcast_ref::<gtk::Image>() {
            return image.icon_name().unwrap_or_default().to_string();
        }
    }
    panic!("missing header icon widget");
}

fn panel_menu_items(overlay: &gtk::Overlay) -> Vec<(String, bool)> {
    let card = children(overlay.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("floating-panel"))
        .expect("floating panel exists");
    let menu = card.first_child().and_downcast::<gtk::Box>().unwrap();
    menu_state(&menu)
}

fn assert_arrow_state(pane: &LeftPane, want_prev: bool, want_next: bool) {
    let prev = header_btn(pane, "left-pane-pin-set-prev");
    let next = header_btn(pane, "left-pane-pin-set-next");
    assert!(prev.can_target());
    assert!(next.can_target());
    assert!(!prev.property::<bool>("focus-on-click"));
    assert!(!next.property::<bool>("focus-on-click"));
    assert_eq!(gtk::prelude::WidgetExt::is_visible(&prev), want_prev);
    assert_eq!(gtk::prelude::WidgetExt::is_visible(&next), want_next);
}

fn fav_queries(pane: &LeftPane, area_name: &str) -> Vec<String> {
    let box_ = named(&pane.root, area_name);
    children(&box_)
        .into_iter()
        .filter_map(|row| row.tooltip_text().map(|t| t.to_string()))
        .collect()
}

fn has_menu_item(
    items: &[(String, bool)],
    label: &str,
    sensitive: Option<bool>,
) -> bool {
    items
        .iter()
        .any(|item| item.0 == label && sensitive.is_none_or(|s| item.1 == s))
}

fn has_step_pin_set(msgs: &[Msg], expected: isize) -> bool {
    msgs.iter().any(|m| {
        matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::StepPinSet(d)) if *d == expected
        )
    })
}

fn has_default_pin_icon_msg(msgs: &[Msg]) -> bool {
    msgs.iter().any(|m| {
        matches!(m, Msg::LeftPane(LeftPaneMsg::SetPinSetIcon(0, None)))
    })
}

fn has_theme_pin_icon_msg(msgs: &[Msg], icon: &str) -> bool {
    msgs.iter().any(|m| {
        matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::SetPinSetIcon(0, Some(n)))
                if n == icon
        )
    })
}

fn has_symbol_pin_icon_msg(msgs: &[Msg], sym: &str) -> bool {
    msgs.iter().any(|m| {
        matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::SetPinSetSymbol(0, s)) if s == sym
        )
    })
}

fn has_rename_pin_set_msg(msgs: &[Msg], name: &str) -> bool {
    msgs.iter().any(|m| {
        matches!(
            m,
            Msg::LeftPane(LeftPaneMsg::RenamePinSet(0, s)) if s == name
        )
    })
}

fn seed_overlapping_pin_sets(store: &mut FavoritesStore) {
    store.add("a:1", None).unwrap();
    store.add("b:2", None).unwrap();
    store.add("c:3", None).unwrap();
    assert_eq!(store.create_pin_set().unwrap(), 1);
    assert_eq!(store.create_pin_set().unwrap(), 2);
    store.select_pin_set(0).unwrap();
    store.pin_at(0, None).unwrap();
    store.pin_at(1, None).unwrap();
    store.select_pin_set(1).unwrap();
    store.pin_at(0, None).unwrap();
    store.select_pin_set(0).unwrap();
}

fn assert_pin_set_header_menu(
    ctx: &Ctx,
    overlay: &gtk::Overlay,
    pin_hdr: &gtk::Button,
    want_rename: bool,
    want_delete: bool,
) {
    emit_secondary_press(pin_hdr.upcast_ref());
    pump(Duration::from_millis(30));
    assert!(ctx.panel.is_open());
    let items = panel_menu_items(overlay);
    assert_eq!(
        has_menu_item(&items, "セット名を変更", None),
        want_rename,
        "{items:?}"
    );
    assert!(has_menu_item(&items, "このセットを削除", Some(want_delete)));
    assert!(has_menu_item(&items, "新しいセットを作成", Some(true)));
    assert!(has_menu_item(&items, "アイコンを変更", Some(true)));
    ctx.panel.close();
}

fn run_pin_sets_switching() {
    let _css = ScopedCss::load();
    let dir = temp_home("int-pin-sets");
    let mut store = FavoritesStore::load(dir.to_path_buf()).unwrap();
    let query = QueryBar::new(STAR_QUERY);
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    pane.show(&store, &query);

    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
    right.set_hexpand(true);
    body.append(&pane.root);
    body.append(&right);

    overlay.set_child(Some(&body));
    let _win = crate::test_window(400, 600, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    assert!(pane.root.width() <= 56);
    let pin_hdr = header_btn(&pane, "left-pane-header-pinned");
    let tip = pin_hdr.tooltip_text().unwrap();
    assert!(tip.contains("ピン留め"));
    assert_arrow_state(&pane, false, false);
    assert!(!emit_scroll(pin_hdr.upcast_ref(), 0.0));
    assert!(emit_scroll(pin_hdr.upcast_ref(), 1.0));
    assert!(emit_scroll(pin_hdr.upcast_ref(), -1.0));
    assert!(drain(&seen).is_empty());
    assert_pin_set_header_menu(&ctx, &overlay, &pin_hdr, false, false);

    seed_overlapping_pin_sets(&mut store);
    pane.show(&store, &query);
    pump(Duration::from_millis(30));

    let prev = header_btn(&pane, "left-pane-pin-set-prev");
    let next = header_btn(&pane, "left-pane-pin-set-next");
    assert_arrow_state(&pane, false, true);
    assert_eq!(fav_queries(&pane, "left-pane-pinned"), ["a:1", "b:2"]);
    assert_eq!(fav_queries(&pane, "left-pane-favorites"), ["c:3"]);
    assert!(emit_scroll(pin_hdr.upcast_ref(), -1.0));
    assert!(drain(&seen).is_empty());
    assert!(emit_scroll(pin_hdr.upcast_ref(), 1.0));
    assert!(has_step_pin_set(&drain(&seen), 1));
    assert!(emit_scroll(next.upcast_ref(), 1.0));
    assert!(has_step_pin_set(&drain(&seen), 1));
    next.emit_clicked();
    assert!(has_step_pin_set(&drain(&seen), 1));
    assert!(!pin_hdr.has_css_class("left-pane-header-focused"));

    store.select_pin_set(1).unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert_arrow_state(&pane, true, true);
    assert_eq!(fav_queries(&pane, "left-pane-pinned"), ["a:1"]);
    assert_eq!(fav_queries(&pane, "left-pane-favorites"), ["b:2", "c:3"]);
    assert!(emit_scroll(pin_hdr.upcast_ref(), -1.0));
    assert!(has_step_pin_set(&drain(&seen), -1));
    assert!(emit_scroll(pin_hdr.upcast_ref(), 1.0));
    assert!(has_step_pin_set(&drain(&seen), 1));
    prev.emit_clicked();
    assert!(has_step_pin_set(&drain(&seen), -1));
    assert!(!pin_hdr.has_css_class("left-pane-header-focused"));
    next.emit_clicked();
    assert!(has_step_pin_set(&drain(&seen), 1));

    pane.toggle_focus(PaneArea::Pinned);
    assert!(pin_hdr.has_css_class("left-pane-header-focused"));
    store.select_pin_set(2).unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert!(!pin_hdr.has_css_class("left-pane-header-focused"));
    assert!(gtk::prelude::WidgetExt::is_visible(&pin_hdr));
    assert!(has_drop_target(pin_hdr.upcast_ref()));
    assert_arrow_state(&pane, true, false);
    assert!(emit_scroll(pin_hdr.upcast_ref(), 1.0));
    assert!(drain(&seen).is_empty());
    assert!(emit_scroll(pin_hdr.upcast_ref(), -1.0));
    assert!(has_step_pin_set(&drain(&seen), -1));
    prev.emit_clicked();
    assert!(has_step_pin_set(&drain(&seen), -1));
    assert!(fav_queries(&pane, "left-pane-pinned").is_empty());
    assert_eq!(
        fav_queries(&pane, "left-pane-favorites"),
        ["a:1", "b:2", "c:3"]
    );

    let toggle = header_btn(&pane, "left-pane-toggle");
    toggle.emit_clicked();
    wait_for_width(pin_hdr.upcast_ref(), 200);
    assert_pin_set_header_menu(&ctx, &overlay, &pin_hdr, true, true);

    store.select_pin_set(1).unwrap();
    pane.set_show_headers(false);
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    let pinned_box = named(&pane.root, "left-pane-pinned");
    let row = children(&pinned_box).into_iter().next().unwrap();
    emit_secondary_press(&row);
    pump(Duration::from_millis(30));
    let items = panel_menu_items(&overlay);
    assert!(has_menu_item(&items, "ピン留め", Some(true)));
    assert!(has_menu_item(&items, "✓ ピン留め2", Some(false)));
    assert!(has_menu_item(&items, "ピン留め3", Some(true)));
    assert!(!has_menu_item(&items, "セット名を変更", None));
    ctx.panel.close();

    assert_eq!(store.delete_pin_set(1).unwrap(), 1);
    assert_eq!(store.entries.len(), 3);
    let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    prefs.set_active_pin_set(1).unwrap();
    let reloaded_favs = FavoritesStore::load(dir.to_path_buf()).unwrap();
    let reloaded_prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded_favs.pin_sets().len(), 2);
    assert_eq!(reloaded_prefs.data.active_pin_set, 1);
}

#[test]
fn pin_sets_switch_via_wheel_and_menu_show_edge_arrows_and_filter_favorites() {
    crate::on_gtk_thread(run_pin_sets_switching);
}

fn find_pin_set_entry(pane: &LeftPane) -> gtk::Entry {
    named(&pane.root, "left-pane-pin-set-entry")
        .downcast::<gtk::Entry>()
        .unwrap()
}

fn widget_has_default_pin_image(btn: &gtk::Button) -> bool {
    for child in descendants(btn.upcast_ref()) {
        let Some(img) = child.downcast_ref::<gtk::Image>() else {
            continue;
        };
        if img.icon_name().as_deref() == Some(DEFAULT_PIN_SET_ICON) {
            return true;
        }
    }
    false
}

fn verify_pin_set_picker_parts(
    ctx: &Ctx,
    seen: &RefCell<Vec<Msg>>,
    icons: &[String],
) {
    let target = IconTarget::PinSet(0);
    let (content, _filter) = picker_parts_for(ctx, &target, Some("🔥"), icons);
    let default_btn = named(&content, "icon-default")
        .downcast::<gtk::Button>()
        .unwrap();
    assert!(!has_class_descendant(default_btn.upcast_ref(), "identicon"));
    assert!(widget_has_default_pin_image(&default_btn));
    default_btn.emit_clicked();
    assert!(has_default_pin_icon_msg(&drain(seen)));

    let grid = named(&content, "icon-grid")
        .downcast::<gtk::GridView>()
        .unwrap();
    grid.emit_by_name::<()>("activate", &[&0u32]);
    let sent = drain(seen);
    assert!(has_theme_pin_icon_msg(&sent, &icons[0]), "{sent:?}");

    let symbol = named(&content, "icon-symbol")
        .downcast::<gtk::Entry>()
        .unwrap();
    symbol.set_text("🔥");
    symbol.emit_activate();
    assert!(has_symbol_pin_icon_msg(&drain(seen), "🔥"));
}

fn run_pin_set_rename_and_icon() {
    let _css = ScopedCss::load();
    let (ctx, overlay, rx) = ctx_with_overlay();
    let seen = listen(rx);
    let pane = LeftPane::new(&ctx);
    let mut store = FavoritesStore::detached();
    let query = QueryBar::new(STAR_QUERY);
    pane.show(&store, &query);

    overlay.set_child(Some(&pane.root));
    let _win = crate::test_window(400, 480, &overlay);
    wait_for_height(&pane.root.last_child().unwrap());

    let pin_hdr = header_btn(&pane, "left-pane-header-pinned");
    assert_eq!(header_icon_text(&pin_hdr), DEFAULT_PIN_SET_ICON);

    pane.begin_rename_pin_set();
    let entry = find_pin_set_entry(&pane);
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));

    let toggle = header_btn(&pane, "left-pane-toggle");
    toggle.emit_clicked();
    wait_for_width(pin_hdr.upcast_ref(), 200);

    store.create_pin_set().unwrap();
    store.select_pin_set(0).unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(20));
    let next = header_btn(&pane, "left-pane-pin-set-next");
    assert!(gtk::prelude::WidgetExt::is_visible(&next));

    pane.begin_rename_pin_set();
    assert!(gtk::prelude::WidgetExt::is_visible(&entry));
    assert!(!gtk::prelude::WidgetExt::is_visible(&pin_hdr));
    assert!(!gtk::prelude::WidgetExt::is_visible(&next));
    assert_eq!(entry.text(), "ピン留め");
    entry.set_text("取り消し");
    press_key(&entry, gdk::Key::Escape);
    assert!(drain(&seen).is_empty());
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));
    assert!(gtk::prelude::WidgetExt::is_visible(&pin_hdr));
    assert!(gtk::prelude::WidgetExt::is_visible(&next));

    pane.begin_rename_pin_set();
    entry.set_text("仕事");
    entry.emit_activate();
    assert!(has_rename_pin_set_msg(&drain(&seen), "仕事"));
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));

    pane.begin_rename_pin_set();
    entry.set_text("開発");
    leave_focus(&entry);
    assert!(has_rename_pin_set_msg(&drain(&seen), "開発"));

    store.rename_pin_set(0, "仕事").unwrap();
    let icons = collect_symbolic_icons(&pane.root.display());
    let theme_icon = icons[0].clone();
    verify_pin_set_picker_parts(&ctx, &seen, &icons[..1]);

    pane.open_pin_set_icon_picker();
    pump(Duration::from_millis(30));
    assert!(ctx.panel.is_open());
    ctx.panel.close();

    pane.set_show_headers(false);
    pane.begin_rename_pin_set();
    assert!(!gtk::prelude::WidgetExt::is_visible(&entry));
    pane.open_pin_set_icon_picker();
    pump(Duration::from_millis(30));
    assert!(ctx.panel.is_open());
    ctx.panel.close();
    pane.set_show_headers(true);

    store.set_pin_set_theme_icon(0, &theme_icon).unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert_eq!(header_title_text(&pin_hdr), "仕事");
    assert_eq!(header_icon_text(&pin_hdr), theme_icon);

    store.set_pin_set_symbol(0, "🔥").unwrap();
    pane.show(&store, &query);
    pump(Duration::from_millis(30));
    assert_eq!(header_icon_text(&pin_hdr), "🔥");
    let resolved = store.resolve_pin_set_icon(0, |_| false);
    assert_eq!(resolved, PinSetIcon::Symbol("🔥".to_string()));
}

#[test]
fn pin_set_inline_rename_and_icon_picker_update_pinned_header() {
    crate::on_gtk_thread(run_pin_set_rename_and_icon);
}
