use std::cell::Cell;

use relm4::gtk;
use relm4::gtk::prelude::{ButtonExt, Cast, WidgetExt};

use super::{
    area_menu, drag_delta_rows, fixed_chrome_height, header_corners,
    history_rows, paint_header_band, peak_bounds, pin_set_menu,
    pin_set_wheel_delta, snapshot, visible, ActiveDrag, HeaderCornerColor,
    HeaderCorners, HistoryRow, PinSetSummary,
};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::favorites::{
    FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
    DEFAULT_PIN_SET_NAME,
};
use crate::model::history::HistoryStore;
use crate::model::identicon::Identicon;
use crate::model::pane_layout::{
    DragDirections, PaneAllocation, PaneArea, SplitHandle,
};
use crate::model::query::{QueryBar, STAR_QUERY};
use crate::ui::history_scale::HistoryTick;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

#[test]
fn snapshot_splits_pinned_favorites_and_history() {
    let mut store = FavoritesStore::detached();
    store.add("project:selector", None).unwrap();
    store.add("status:todo", Some(0)).unwrap();
    store.add("extension:rs", None).unwrap();
    store.set_query_symbol("extension:rs", "♪").unwrap();
    store.set_query_symbol("status:done", "★").unwrap();
    store.set_name(0, "Selector").unwrap();
    let history = HistoryStore::in_memory("status:done");
    let mut query = QueryBar::with_history(history, "").unwrap();
    assert!(query.submit("status:todo").unwrap());
    let has_icon = |_: &str| false;
    let shot = snapshot(&store, &query, &has_icon);

    assert!(shot.home.empty && !shot.home.active);
    assert_eq!(shot.home.query, STAR_QUERY);
    let pinned: Vec<usize> = shot.pinned.iter().map(|r| r.fav_index).collect();
    assert_eq!(pinned, [1]);
    assert!(shot.pinned[0].active && shot.pinned[0].pinned);
    assert_eq!(shot.favorites[0].label, "Selector");
    assert_eq!(
        shot.favorites[0].icon,
        FavoriteIcon::Auto(Identicon::for_query("project:selector"))
    );
    let symbol = FavoriteIcon::Symbol("♪".to_string());
    assert_eq!(shot.favorites[1].icon, symbol);
    assert_eq!(shot.favorites[1].symbol.as_deref(), Some("♪"));

    assert_eq!(shot.history.len(), 3);
    let cur = &shot.history[0];
    assert!(cur.current && cur.registered && cur.pinned);
    assert_eq!(cur.query, "status:todo");
    assert_eq!(shot.history[1].query, STAR_QUERY);
    assert_eq!(shot.history[2].query, "status:done");
    assert!(!shot.history[2].registered);
    assert_eq!(shot.history[2].icon, FavoriteIcon::Symbol("★".into()));
    assert_eq!(shot.history[2].symbol.as_deref(), Some("★"));
    assert!(!shot.history_has_older);
    let ticks: Vec<_> = shot.history.iter().map(|row| row.tick).collect();
    assert_eq!(
        ticks,
        [Some(HistoryTick::Medium), None, Some(HistoryTick::Minor)]
    );
}

#[test]
fn visible_clamps_the_offset_and_keeps_area_slots() {
    let mut store = FavoritesStore::detached();
    for query in ["a:1", "b:2", "c:3", "d:4"] {
        store.add(query, None).unwrap();
    }
    let query = QueryBar::new(STAR_QUERY);
    let has_icon = |_: &str| false;
    let rows = snapshot(&store, &query, &has_icon).favorites;
    let offset = Cell::new(9);
    let shown = visible(&offset, 3, &rows);
    assert_eq!(offset.get(), 1);
    let slots: Vec<usize> = shown.iter().map(|(slot, _)| *slot).collect();
    assert_eq!(slots, [1, 2, 3]);
    assert_eq!(shown[0].1.query, "b:2");
    assert!(visible(&Cell::new(0), 0, &rows).is_empty());
}

fn rows_shape(rows: &[HistoryRow]) -> (Vec<&str>, Vec<bool>, Vec<bool>) {
    let queries = rows.iter().map(|r| r.query.as_str()).collect();
    let current = rows.iter().map(|r| r.current).collect();
    let enabled = rows.iter().map(|r| r.enabled).collect();
    (queries, current, enabled)
}

fn rows_ticks(rows: &[HistoryRow]) -> Vec<Option<HistoryTick>> {
    rows.iter().map(|row| row.tick).collect()
}

#[test]
fn history_rows_lists_newest_first_with_scroll_and_pads_bottom() {
    let mut store = FavoritesStore::detached();
    store.add("a:1", None).unwrap();
    store.set_query_symbol("a:1", "♪").unwrap();
    let has_icon = |_: &str| false;
    let alloc = PaneAllocation {
        pinned_rows: 0,
        fav_rows: 1,
        history_rows: 7,
    };

    let mut query = QueryBar::new(STAR_QUERY);
    let single = history_rows(&snapshot(&store, &query, &has_icon), &alloc);
    assert_eq!(
        rows_ticks(&single),
        [
            Some(HistoryTick::Medium),
            None,
            None,
            None,
            None,
            None,
            None
        ]
    );

    assert!(query.submit("a:1").unwrap());
    let rows = history_rows(&snapshot(&store, &query, &has_icon), &alloc);
    assert_eq!(rows.len(), 7);
    assert_eq!(
        rows_shape(&rows),
        (
            vec!["a:1", STAR_QUERY, "", "", "", "", ""],
            vec![true, false, false, false, false, false, false],
            vec![true, true, false, false, false, false, false],
        )
    );
    assert_eq!(
        rows_ticks(&rows),
        [
            Some(HistoryTick::Medium),
            None,
            None,
            None,
            None,
            None,
            None
        ]
    );
    assert_eq!(rows[0].icon, FavoriteIcon::Symbol("♪".to_string()));
    assert!(rows[0].registered);

    let mut query = QueryBar::new("q:0");
    for i in 1..=10 {
        assert!(query.submit(&format!("q:{i}")).unwrap());
    }
    assert!(query.select_history(3).unwrap());
    let narrow = PaneAllocation {
        pinned_rows: 0,
        fav_rows: 1,
        history_rows: 5,
    };
    let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
    assert_eq!(
        rows_shape(&rows),
        (
            vec!["q:10", "q:9", "q:8", "q:7", "q:6"],
            vec![false, false, false, true, false],
            vec![true; 5],
        )
    );
    assert_eq!(
        rows_ticks(&rows),
        [
            Some(HistoryTick::Medium),
            None,
            Some(HistoryTick::Minor),
            None,
            Some(HistoryTick::Medium),
        ]
    );

    query.scroll_history(2, 5).unwrap();
    let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
    assert_eq!(
        rows_shape(&rows),
        (
            vec!["q:8", "q:7", "q:6", "q:5", "q:4"],
            vec![false, true, false, false, false],
            vec![true; 5],
        )
    );
    assert_eq!(
        rows_ticks(&rows),
        [
            Some(HistoryTick::Minor),
            None,
            Some(HistoryTick::Medium),
            None,
            Some(HistoryTick::Minor),
        ]
    );

    query.scroll_history(4, 5).unwrap();
    let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
    assert_eq!(
        rows_shape(&rows),
        (
            vec!["q:4", "q:3", "q:2", "q:1", "q:0"],
            vec![false; 5],
            vec![true; 5],
        )
    );
    assert_eq!(
        rows_ticks(&rows),
        [
            Some(HistoryTick::Minor),
            None,
            Some(HistoryTick::Medium),
            None,
            Some(HistoryTick::Minor),
        ]
    );
}

#[test]
fn drag_delta_rows_snaps_to_row_height() {
    assert_eq!(drag_delta_rows(0.0), 0);
    assert_eq!(drag_delta_rows(15.0), 0);
    assert_eq!(drag_delta_rows(16.0), 1);
    assert_eq!(drag_delta_rows(32.0), 1);
    assert_eq!(drag_delta_rows(-15.0), 0);
    assert_eq!(drag_delta_rows(-16.0), -1);
    assert_eq!(drag_delta_rows(-32.0), -1);
    assert_eq!(drag_delta_rows(48.0), 2);
    assert_eq!(drag_delta_rows(-48.0), -2);
    assert_eq!(drag_delta_rows(f64::NAN), 0);
}

fn menu_labels(menu: &gtk::Box) -> Vec<(String, bool)> {
    let mut items = Vec::new();
    let mut child = menu.first_child();
    while let Some(node) = child {
        if let Some(btn) = node.downcast_ref::<gtk::Button>() {
            let text = btn.label().unwrap_or_default().to_string();
            items.push((text, btn.is_sensitive()));
        }
        child = node.next_sibling();
    }
    items
}

fn run_area_menu_cases() {
    let db = Db::shared_samples();
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };

    let pin = area_menu(&ctx, PaneArea::Pinned, None, true, false);
    let exp = vec![
        ("ピン留めを広げる".to_string(), true),
        ("配分をリセット".to_string(), false),
    ];
    assert_eq!(menu_labels(&pin), exp);

    let pin_empty = area_menu(&ctx, PaneArea::Pinned, None, false, false);
    assert!(!menu_labels(&pin_empty)[0].1);

    let fav = area_menu(&ctx, PaneArea::Favorites, None, true, false);
    assert_eq!(menu_labels(&fav)[0].0, "お気に入りを広げる");

    let hist = area_menu(&ctx, PaneArea::History, None, true, false);
    assert_eq!(menu_labels(&hist)[0].0, "履歴を広げる");

    let back = Some(PaneArea::History);
    let focused = area_menu(&ctx, PaneArea::History, back, true, true);
    let exp = vec![
        ("元の高さに戻す".to_string(), true),
        ("配分をリセット".to_string(), true),
    ];
    assert_eq!(menu_labels(&focused), exp);
}

#[test]
fn area_menu_reflects_focus_empty_and_custom_split() {
    crate::on_gtk_thread(run_area_menu_cases);
}

#[test]
fn fixed_chrome_height_tracks_unified_boundaries_and_headers() {
    assert_eq!(fixed_chrome_height(false), 80);
    assert_eq!(fixed_chrome_height(true), 155);
}

#[test]
fn peak_bounds_anchors_upper_and_lower_to_fixed_bands() {
    assert_eq!(peak_bounds(48, 46, true), (4, 0, 40, 10));
    assert_eq!(peak_bounds(48, 46, false), (4, 36, 40, 10));
    assert_eq!(peak_bounds(48, 21, true), (4, 0, 40, 10));
    assert_eq!(peak_bounds(48, 21, false), (4, 11, 40, 10));
    assert_eq!(peak_bounds(240, 36, false), (100, 26, 40, 10));
    assert_eq!(peak_bounds(24, 11, true), (0, 0, 24, 10));
}

fn render_band(w: i32, h: i32, corners: HeaderCorners) -> Vec<u8> {
    let fmt = gtk::cairo::Format::ARgb32;
    let mut surface = gtk::cairo::ImageSurface::create(fmt, w, h).unwrap();
    let cr = gtk::cairo::Context::new(&surface).unwrap();
    paint_header_band(&cr, w, h, corners);
    drop(cr);
    surface.flush();
    let bytes = surface.data().unwrap().to_vec();
    bytes
}

fn pixel_argb(data: &[u8], w: usize, x: usize, y: usize) -> (u8, u8, u8, u8) {
    let off = (y * w + x) * 4;
    let bytes = [data[off], data[off + 1], data[off + 2], data[off + 3]];
    let val = u32::from_ne_bytes(bytes);
    let a = (val >> 24) as u8;
    let r = (val >> 16) as u8;
    let g = (val >> 8) as u8;
    (a, r, g, val as u8)
}

fn is_dark_band(px: (u8, u8, u8, u8)) -> bool {
    (50..=58).contains(&px.0) && px.1 == 0 && px.2 == 0 && px.3 == 0
}

fn corners(top: HeaderCornerColor, bottom: HeaderCornerColor) -> HeaderCorners {
    HeaderCorners { top, bottom }
}

fn expected_px(color: HeaderCornerColor) -> (u8, u8, u8, u8) {
    match color {
        HeaderCornerColor::Cutout => (0, 0, 0, 0),
        HeaderCornerColor::White => (255, 255, 255, 255),
        HeaderCornerColor::Blue => (255, 53, 132, 228),
    }
}

fn assert_band_corners(
    data: &[u8],
    top: HeaderCornerColor,
    bottom: HeaderCornerColor,
) {
    let top_px = expected_px(top);
    let bot_px = expected_px(bottom);
    for (x, y) in [(1, 1), (46, 1)] {
        let px = pixel_argb(data, 48, x, y);
        assert_eq!(px, top_px);
    }
    for (x, y) in [(1, 22), (46, 22)] {
        let px = pixel_argb(data, 48, x, y);
        assert_eq!(px, bot_px);
    }
    for (x, y) in [(1, 12), (46, 12), (24, 12), (24, 1)] {
        let px = pixel_argb(data, 48, x, y);
        assert!(is_dark_band(px), "at ({x},{y}) got {px:?}");
    }
}

#[test]
fn paint_header_band_paints_top_and_bottom_corner_pairs() {
    let cases = [
        (HeaderCornerColor::Cutout, HeaderCornerColor::Cutout),
        (HeaderCornerColor::White, HeaderCornerColor::White),
        (HeaderCornerColor::Blue, HeaderCornerColor::Blue),
        (HeaderCornerColor::Blue, HeaderCornerColor::Cutout),
        (HeaderCornerColor::Cutout, HeaderCornerColor::Blue),
        (HeaderCornerColor::White, HeaderCornerColor::Blue),
        (HeaderCornerColor::Blue, HeaderCornerColor::White),
    ];
    for (top, bottom) in cases {
        let data = render_band(48, 24, corners(top, bottom));
        assert_band_corners(&data, top, bottom);
    }
}

fn drag(handle: SplitHandle, up: bool, down: bool) -> Option<ActiveDrag> {
    let dirs = DragDirections { up, down };
    Some(ActiveDrag { handle, dirs })
}

fn assert_corners(
    area: PaneArea,
    focused: Option<PaneArea>,
    active: Option<ActiveDrag>,
    top: HeaderCornerColor,
    bottom: HeaderCornerColor,
) {
    let got = header_corners(area, focused, active);
    let want = corners(top, bottom);
    assert_eq!(got, want);
}

#[test]
fn header_corners_overlays_blue_only_on_movable_directions() {
    let pin = PaneArea::Pinned;
    let fav = PaneArea::Favorites;
    let hist = PaneArea::History;
    let cut = HeaderCornerColor::Cutout;
    let white = HeaderCornerColor::White;
    let blue = HeaderCornerColor::Blue;

    assert_corners(pin, None, None, cut, cut);
    let mid_both = drag(SplitHandle::Middle, true, true);
    assert_corners(pin, None, mid_both, cut, cut);
    assert_corners(pin, Some(pin), mid_both, white, white);

    let mid_up = drag(SplitHandle::Middle, true, false);
    let mid_down = drag(SplitHandle::Middle, false, true);
    let mid_none = drag(SplitHandle::Middle, false, false);
    assert_corners(fav, None, mid_up, blue, cut);
    assert_corners(fav, None, mid_down, cut, blue);
    assert_corners(fav, None, mid_both, blue, blue);
    assert_corners(fav, None, mid_none, cut, cut);

    let bot_down = drag(SplitHandle::Bottom, false, true);
    let bot_up = drag(SplitHandle::Bottom, true, false);
    let bot_both = drag(SplitHandle::Bottom, true, true);
    let bot_none = drag(SplitHandle::Bottom, false, false);
    assert_corners(hist, Some(hist), bot_down, white, blue);
    assert_corners(hist, Some(hist), bot_up, blue, white);
    assert_corners(hist, Some(hist), bot_none, white, white);
    assert_corners(hist, Some(hist), bot_both, blue, blue);
    assert_corners(fav, Some(fav), bot_both, white, white);
}

#[test]
fn pin_set_wheel_delta_stops_at_both_ends() {
    assert_eq!(pin_set_wheel_delta(0.0, true, true), None);
    assert_eq!(pin_set_wheel_delta(1.0, false, false), None);
    assert_eq!(pin_set_wheel_delta(-1.0, false, true), None);
    assert_eq!(pin_set_wheel_delta(1.0, false, true), Some(1));
    assert_eq!(pin_set_wheel_delta(-1.0, true, false), Some(-1));
    assert_eq!(pin_set_wheel_delta(1.0, true, false), None);
}

#[test]
fn snapshot_tracks_pin_sets_active_index_and_icons() {
    let mut store = FavoritesStore::detached();
    store.add("a:1", Some(0)).unwrap();
    store.add("b:2", None).unwrap();
    assert_eq!(store.create_pin_set().unwrap(), 1);
    store.pin_at(1, None).unwrap();
    store.set_pin_set_theme_icon(0, "folder-symbolic").unwrap();
    store.set_pin_set_symbol(1, "🔥").unwrap();

    let query = QueryBar::new(STAR_QUERY);
    let has_icon = |name: &str| name == "folder-symbolic";
    let shot = snapshot(&store, &query, &has_icon);
    assert_eq!(shot.active_pin_set, 1);
    assert_eq!(shot.pin_sets.len(), 2);
    assert_eq!(shot.pin_sets[0].name, DEFAULT_PIN_SET_NAME);
    assert_eq!(
        shot.pin_sets[0].icon,
        PinSetIcon::Theme("folder-symbolic".to_string())
    );
    assert!(!shot.pin_sets[0].active);
    assert_eq!(shot.pin_sets[1].icon, PinSetIcon::Symbol("🔥".into()));
    assert!(shot.pin_sets[1].active);
    assert_eq!(shot.pinned.len(), 1);
    assert_eq!(shot.pinned[0].query, "b:2");
    assert_eq!(shot.favorites.len(), 1);
    assert_eq!(shot.favorites[0].query, "a:1");
}

fn summary(index: usize, name: &str, active: bool) -> PinSetSummary {
    PinSetSummary {
        index,
        name: name.to_string(),
        icon: PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.to_string()),
        symbol: None,
        active,
    }
}

fn run_pin_set_menu_cases() {
    let db = Db::shared_samples();
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let single = vec![summary(0, "ピン留め", true)];
    let collapsed = pin_set_menu(&ctx, &single, false, true);
    assert_eq!(
        menu_labels(&collapsed),
        vec![
            ("✓ ピン留め".to_string(), false),
            ("新しいセットを作成".to_string(), true),
            ("アイコンを変更".to_string(), true),
            ("このセットを削除".to_string(), false),
        ]
    );

    let multi = vec![summary(0, "仕事", true), summary(1, "ピン留め2", false)];
    let expanded = pin_set_menu(&ctx, &multi, true, true);
    assert_eq!(
        menu_labels(&expanded),
        vec![
            ("✓ 仕事".to_string(), false),
            ("ピン留め2".to_string(), true),
            ("新しいセットを作成".to_string(), true),
            ("セット名を変更".to_string(), true),
            ("アイコンを変更".to_string(), true),
            ("このセットを削除".to_string(), true),
        ]
    );

    let hidden = pin_set_menu(&ctx, &multi, true, false);
    let hidden_labels = menu_labels(&hidden);
    let has_rename =
        hidden_labels.iter().any(|item| item.0 == "セット名を変更");
    let has_set2 = hidden_labels
        == vec![
            ("✓ 仕事".to_string(), false),
            ("ピン留め2".to_string(), true),
            ("新しいセットを作成".to_string(), true),
            ("アイコンを変更".to_string(), true),
            ("このセットを削除".to_string(), true),
        ];
    assert!(!has_rename && has_set2, "{hidden_labels:?}");
}

#[test]
fn pin_set_menu_lists_sets_respects_rename_condition_and_delete_guard() {
    crate::on_gtk_thread(run_pin_set_menu_cases);
}
