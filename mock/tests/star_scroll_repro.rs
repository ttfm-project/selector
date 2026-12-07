use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{Order, SType};
use ttfm::SearchOptions;

use super::helpers::pump;
use crate::app::Msg;
use crate::model::db::{Db, PAGE_SIZE};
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
        elapsed.as_secs_f64() < 2.0,
        "scrolling *:* stalled: {elapsed:?}"
    );
}
