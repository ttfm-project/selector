use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{Order, SType};
use ttfm::{Item, SearchOptions};

use super::helpers::{pump, ScopedCss};
use crate::app::Msg;
use crate::model::db::{Db, PAGE_SIZE};
use crate::model::view_prefs::CardSize;
use crate::ui::items::Items;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

#[test]
fn star_query_pages_to_completion_quickly() {
    let db = Db::with_samples().unwrap();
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

#[test]
fn scrolling_star_query_in_grid_view_does_not_flood_or_stall() {
    crate::on_gtk_thread(run_scrolling_star_query);
}

fn run_scrolling_star_query() {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db: db.clone(),
        panel: Panel::new(&overlay),
    };
    let items_ui = Rc::new(Items::new(&ctx));
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(1200, 780, &overlay);

    let first = db
        .search(
            "*:*",
            SearchOptions {
                n: Some(PAGE_SIZE),
                offset: Some(0),
                order: vec![Order::desc(SType::Rank)],
                ..Default::default()
            },
        )
        .unwrap();
    let loaded = Rc::new(std::cell::RefCell::new(first.results));
    let has_more = Rc::new(Cell::new(first.has_more));
    items_ui.set_items(&loaded.borrow(), has_more.get());
    items_ui.show(false, false, &[], None, None);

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
    crate::pump_until(Duration::from_millis(300), || {
        vadj.upper() > vadj.page_size()
    });
    pump(Duration::from_millis(20));
    let next_page_msgs = Rc::new(Cell::new(0usize));
    {
        let (loaded, has_more, db, items_ui, count_ref) = (
            loaded.clone(),
            has_more.clone(),
            db.clone(),
            items_ui.clone(),
            next_page_msgs.clone(),
        );
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                if matches!(msg, Msg::NextPage) {
                    count_ref.set(count_ref.get() + 1);
                    if has_more.get() {
                        let offset = loaded.borrow().len();
                        let res = db
                            .search(
                                "*:*",
                                SearchOptions {
                                    n: Some(PAGE_SIZE),
                                    offset: Some(offset),
                                    order: vec![Order::desc(SType::Rank)],
                                    ..Default::default()
                                },
                            )
                            .unwrap();
                        loaded.borrow_mut().extend(res.results);
                        has_more.set(res.has_more);
                        items_ui.set_items(&loaded.borrow(), has_more.get());
                        items_ui.show(false, false, &[], None, None);
                    }
                }
            }
        });
    }

    let t0 = Instant::now();
    for _ in 0..20 {
        let upper = vadj.upper();
        let page = vadj.page_size();
        vadj.set_value((upper - page).max(0.0));
        pump(Duration::from_millis(25));
    }
    let elapsed = t0.elapsed();
    drop(_win);
    assert!(!has_more.get(), "should reach the end of *:*");
    assert!(
        next_page_msgs.get() <= 20,
        "flooded NextPage: {}",
        next_page_msgs.get()
    );
    assert!(
        elapsed.as_secs_f64() < 4.0,
        "scrolling *:* stalled: {elapsed:?}"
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
fn small_icon_repeated_home_query_loads_full_items() {
    crate::on_gtk_thread(run_small_icon_repeated_home);
}

fn run_small_icon_repeated_home() {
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
    let ctx = Ctx {
        tx,
        db: db.clone(),
        panel: Panel::new(&overlay),
    };
    let items_ui = Rc::new(Items::new(&ctx));
    overlay.set_child(Some(&items_ui.root));
    let _win = crate::test_window(1200, 780, &overlay);

    items_ui.set_grid_size(CardSize::IconSmall);
    items_ui.show(false, false, &[], None, None);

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
    pump(Duration::from_millis(50));

    reset_to_home();
    let after_filter =
        assert_fills_viewport("from filtered query", &loaded, &has_more, &vadj);
    assert_eq!(after_filter, baseline);

    drop(_win);
    assert!(
        next_page_msgs.get() <= 30,
        "flooded NextPage: {}",
        next_page_msgs.get()
    );
}
