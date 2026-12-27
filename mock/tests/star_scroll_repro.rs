use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{Order, SType};
use ttfm::{Item, SearchOptions};

use super::helpers::{pump_once, ScopedCss};
use crate::app::Msg;
use crate::browser::prefs::CardSize;
use crate::browser::Items;
use crate::domain::db::{Db, PAGE_SIZE};
use crate::kit::overlay::Panel;
use crate::kit::UiShell;

#[test]
fn star_query_pages_to_completion_quickly() {
    let db = Db::shared_samples();
    let mut offset = 0;
    let mut pages = 0;
    let start = Instant::now();
    loop {
        let options = SearchOptions {
            n: Some(PAGE_SIZE),
            offset: Some(offset),
            order: vec![Order::desc(SType::Rank)],
            ..Default::default()
        };
        let res = db.search("*:*", options).unwrap();
        pages += 1;
        offset += res.results.len();
        if !res.has_more || pages > 30 {
            assert!(!res.has_more, "too many pages: {pages}");
            break;
        }
    }
    assert!(
        start.elapsed().as_secs_f64() < 4.0,
        "paging *:* took too long: {:?}",
        start.elapsed()
    );
}

fn star_page(db: &Db, offset: usize, n: Option<usize>) -> (Vec<Item>, bool) {
    let options = SearchOptions {
        n,
        offset: Some(offset),
        order: vec![Order::desc(SType::Rank)],
        ..Default::default()
    };
    let res = db.search("*:*", options).unwrap();
    (res.results, res.has_more)
}

fn spawn_next_page_loader(
    rx: relm4::Receiver<Msg>,
    db: Rc<Db>,
    items_ui: Rc<Items>,
    loaded: Rc<RefCell<Vec<Item>>>,
    has_more: Rc<Cell<bool>>,
    next_page_msgs: Rc<Cell<usize>>,
) {
    glib::MainContext::default().spawn_local(async move {
        while let Some(msg) = rx.recv().await {
            if !matches!(msg, Msg::NextPage) {
                continue;
            }
            next_page_msgs.set(next_page_msgs.get() + 1);
            if !has_more.get() {
                continue;
            }
            let offset = loaded.borrow().len();
            let (page, more) = star_page(&db, offset, Some(PAGE_SIZE));
            loaded.borrow_mut().extend(page);
            has_more.set(more);
            items_ui.set_items(&loaded.borrow(), more);
        }
    });
}

fn assert_fills_viewport(
    phase: &str,
    loaded: &RefCell<Vec<Item>>,
    has_more: &Cell<bool>,
    vadj: &gtk::Adjustment,
) -> usize {
    let filled = crate::pump_until(Duration::from_secs(2), || {
        let page = vadj.page_size();
        let remaining = vadj.upper() - vadj.value() - page;
        !has_more.get() || (page > 0.0 && remaining > page)
    });
    let count = loaded.borrow().len();
    assert!(
        filled,
        "{phase}: got {count}, has_more={}, v={}, p={}, u={}",
        has_more.get(),
        vadj.value(),
        vadj.page_size(),
        vadj.upper()
    );
    assert!(
        count > 2 * PAGE_SIZE,
        "{phase}: stuck at {count} (<= {})",
        2 * PAGE_SIZE
    );
    count
}

#[test]
fn star_query_grid_scroll_and_small_icon_repeated_home() {
    crate::on_gtk_thread(run_star_grid_scroll_and_small_icon_home);
}

fn run_star_grid_scroll_and_small_icon_home() {
    let _css = ScopedCss::load();
    let db = Db::shared_samples();
    let (all_items, _) = star_page(&db, 0, None);
    let total_count = all_items.len();
    assert!(
        total_count > 2 * PAGE_SIZE,
        "expected > {} items, got {total_count}",
        2 * PAGE_SIZE
    );

    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let shell = UiShell {
        tx,
        panel: Panel::new(&overlay),
    };
    let items_ui = Rc::new(Items::new(&shell, db.clone()));
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(1200, 780, &overlay);

    let scroller = items_ui
        .root
        .last_child()
        .and_downcast::<gtk::Overlay>()
        .unwrap()
        .child()
        .and_downcast::<gtk::Stack>()
        .unwrap()
        .visible_child()
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let vadj = scroller.vadjustment();

    let loaded = Rc::new(RefCell::new(Vec::<Item>::new()));
    let has_more = Rc::new(Cell::new(false));
    let next_page_msgs = Rc::new(Cell::new(0usize));
    spawn_next_page_loader(
        rx,
        db.clone(),
        items_ui.clone(),
        loaded.clone(),
        has_more.clone(),
        next_page_msgs.clone(),
    );

    let reset_to_home = || {
        let (first, more) = star_page(&db, 0, Some(PAGE_SIZE));
        *loaded.borrow_mut() = first;
        has_more.set(more);
        items_ui.set_items(&loaded.borrow(), more);
    };

    // Phase 1: IconSmall repeated home query fills viewport without flooding.
    items_ui.set_grid_size(CardSize::IconSmall);
    items_ui.show(false, false, &[], None, &[], None);

    reset_to_home();
    let baseline =
        assert_fills_viewport("initial load", &loaded, &has_more, &vadj);
    assert!(
        baseline < total_count,
        "prematurely flooded all {baseline} / {total_count} items"
    );

    reset_to_home();
    let after_first =
        assert_fills_viewport("1st home press", &loaded, &has_more, &vadj);
    assert_eq!(after_first, baseline);

    reset_to_home();
    let after_second =
        assert_fills_viewport("2nd home press", &loaded, &has_more, &vadj);
    assert_eq!(after_second, baseline);

    let filtered: Vec<Item> = all_items.into_iter().take(2).collect();
    *loaded.borrow_mut() = filtered;
    has_more.set(false);
    items_ui.set_items(&loaded.borrow(), false);
    pump_once();

    reset_to_home();
    let after_filter =
        assert_fills_viewport("from filtered query", &loaded, &has_more, &vadj);
    assert_eq!(after_filter, baseline);

    let phase1_msgs = next_page_msgs.get();
    assert!(phase1_msgs <= 30, "flooded NextPage: {phase1_msgs}");

    // Phase 2: IconLarge grid scroll reaches the end quickly without flooding.
    items_ui.set_grid_size(CardSize::IconLarge);
    reset_to_home();
    items_ui.show(false, false, &[], None, &[], None);
    crate::pump_until(Duration::from_millis(300), || {
        vadj.upper() > vadj.page_size()
    });
    pump_once();

    let t0 = Instant::now();
    for _ in 0..20 {
        let prev_len = loaded.borrow().len();
        let prev_upper = vadj.upper();
        let page = vadj.page_size();
        vadj.set_value((prev_upper - page).max(0.0));
        crate::pump_until(Duration::from_millis(25), || {
            (loaded.borrow().len() > prev_len && vadj.upper() > prev_upper)
                || !has_more.get()
        });
        if !has_more.get() {
            break;
        }
    }
    let elapsed = t0.elapsed();
    let phase2_msgs = next_page_msgs.get() - phase1_msgs;
    drop(_win);
    assert!(!has_more.get(), "should reach the end of *:*");
    assert!(phase2_msgs <= 20, "flooded NextPage: {phase2_msgs}");
    assert!(
        elapsed.as_secs_f64() < 4.0,
        "scrolling *:* stalled: {elapsed:?}"
    );
}
