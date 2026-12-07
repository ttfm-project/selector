#[allow(dead_code)]
mod app;
#[allow(dead_code)]
mod drops;
#[allow(dead_code)]
mod model;
#[allow(dead_code)]
mod ui;

#[cfg(test)]
mod test_support;

#[cfg(test)]
type GtkJob = Box<dyn FnOnce() + Send>;

#[cfg(test)]
fn run_gtk_loop(rx: std::sync::mpsc::Receiver<GtkJob>) {
    relm4::gtk::init().unwrap();
    crate::ui::install_default_icon_theme();
    while let Ok(job) = rx.recv() {
        job();
    }
}

#[cfg(test)]
fn start_gtk_worker() -> std::sync::mpsc::Sender<GtkJob> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("gtk-main".into())
        .spawn(move || run_gtk_loop(rx))
        .unwrap();
    tx
}

#[cfg(test)]
fn run_gtk_job(
    run: impl FnOnce() + Send + 'static,
    done_tx: std::sync::mpsc::SyncSender<std::thread::Result<()>>,
) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    done_tx.send(res).expect("caller waits on done_rx");
}

#[cfg(test)]
fn on_gtk_thread(run: impl FnOnce() + Send + 'static) {
    use std::sync::{mpsc, OnceLock};

    static TX: OnceLock<mpsc::Sender<GtkJob>> = OnceLock::new();
    let tx = TX.get_or_init(start_gtk_worker);
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let job: GtkJob = Box::new(move || run_gtk_job(run, done_tx));
    tx.send(job).unwrap();
    if let Err(payload) = done_rx.recv().unwrap() {
        std::panic::resume_unwind(payload);
    }
}

#[cfg(test)]
pub(crate) fn pump_until(
    timeout: std::time::Duration,
    mut ready: impl FnMut() -> bool,
) -> bool {
    use relm4::gtk::glib;
    let ctx = glib::MainContext::default();
    let deadline = std::time::Instant::now() + timeout;
    loop {
        while ctx.iteration(false) {}
        if ready() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(test)]
pub(crate) fn assert_replace_mode_icon(btn: &relm4::gtk::Button) {
    use relm4::gtk::{self, prelude::*};

    assert!(btn.label().is_none());
    let img = btn
        .child()
        .and_downcast::<gtk::Image>()
        .expect("replace mode button must show icon");
    assert_eq!(img.widget_name(), "click-replace-icon");
    assert!(img.has_css_class("icon-rotate-replace"));
}

#[cfg(test)]
pub(crate) fn widget_descendants(
    root: &relm4::gtk::Widget,
) -> Vec<relm4::gtk::Widget> {
    use relm4::gtk::prelude::*;

    let mut out = vec![root.clone()];
    let mut index = 0;
    while index < out.len() {
        let mut child = out[index].first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            out.push(widget);
        }
        index += 1;
    }
    out
}

#[cfg(test)]
pub(crate) struct TestWindowGuard(relm4::gtk::Window, relm4::gtk::Paned);

#[cfg(test)]
impl Drop for TestWindowGuard {
    fn drop(&mut self) {
        use relm4::gtk::{glib, prelude::*, Widget};
        GtkWindowExt::set_focus(&self.0, None::<&Widget>);
        self.1.set_start_child(None::<&Widget>);
        let ctx = glib::MainContext::default();
        while ctx.iteration(false) {}
    }
}

#[cfg(test)]
#[derive(Clone)]
struct TestStage {
    window: relm4::gtk::Window,
    h_paned: relm4::gtk::Paned,
    v_paned: relm4::gtk::Paned,
}

#[cfg(test)]
pub(crate) fn test_window(
    width: i32,
    height: i32,
    child: &impl relm4::gtk::prelude::IsA<relm4::gtk::Widget>,
) -> TestWindowGuard {
    use relm4::gtk::{self, prelude::*, Orientation, Widget};
    use std::cell::RefCell;
    use std::time::Duration;

    thread_local! {
        static SHARED_STAGE: RefCell<Option<TestStage>> = const {
            RefCell::new(None)
        };
    }

    let stage = SHARED_STAGE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(stage) = slot.as_ref() {
            return stage.clone();
        }
        let win = gtk::Window::new();
        win.set_default_size(1240, 800);
        let h_paned = gtk::Paned::new(Orientation::Horizontal);
        let v_paned = gtk::Paned::new(Orientation::Vertical);
        let spacer_right = gtk::Box::new(Orientation::Vertical, 0);
        let spacer_bottom = gtk::Box::new(Orientation::Horizontal, 0);
        h_paned.set_start_child(Some(&v_paned));
        h_paned.set_end_child(Some(&spacer_right));
        h_paned.set_resize_start_child(false);
        h_paned.set_shrink_start_child(true);
        h_paned.set_resize_end_child(true);
        h_paned.set_shrink_end_child(true);
        v_paned.set_end_child(Some(&spacer_bottom));
        v_paned.set_resize_start_child(false);
        v_paned.set_shrink_start_child(true);
        v_paned.set_resize_end_child(true);
        v_paned.set_shrink_end_child(true);
        win.set_child(Some(&h_paned));
        let stage = TestStage {
            window: win,
            h_paned,
            v_paned,
        };
        *slot = Some(stage.clone());
        stage
    });

    GtkWindowExt::set_focus(&stage.window, None::<&Widget>);
    stage.v_paned.set_start_child(None::<&Widget>);
    stage.v_paned.set_start_child(Some(child));
    stage.h_paned.set_position(width);
    stage.v_paned.set_position(height);
    if !stage.window.is_visible() || !stage.window.is_mapped() {
        stage.window.present();
    } else {
        stage.v_paned.queue_resize();
        stage.h_paned.queue_resize();
    }

    let (min_w, _, _, _) = child.measure(Orientation::Horizontal, -1);
    let want_w = width.max(min_w);
    let (min_h, _, _, _) = child.measure(Orientation::Vertical, want_w);
    let want_h = height.max(min_h);
    pump_until(Duration::from_millis(250), || {
        stage.window.is_mapped()
            && child.width() > 0
            && child.height() > 0
            && (child.width() - want_w).abs() <= 2
            && (child.height() - want_h).abs() <= 2
    });
    TestWindowGuard(stage.window, stage.v_paned)
}

#[cfg(test)]
mod test_harness_tests {
    use std::time::{Duration, Instant};

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    #[test]
    fn pump_until_exits_early_when_condition_is_already_met() {
        crate::on_gtk_thread(|| {
            let start = Instant::now();
            assert!(crate::pump_until(Duration::from_secs(2), || true));
            assert!(start.elapsed() < Duration::from_millis(200));
        });
    }

    #[test]
    fn test_window_reuses_window_resizes_and_clears_child_on_drop() {
        crate::on_gtk_thread(|| {
            let a = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let guard_a = crate::test_window(900, 500, &a);
            let root_a = a.root().unwrap();
            assert!((a.width() - 900).abs() <= 2, "w={}", a.width());
            assert!((a.height() - 500).abs() <= 2, "h={}", a.height());
            drop(guard_a);
            assert!(a.parent().is_none());

            let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let _guard_b = crate::test_window(300, 260, &b);
            let root_b = b.root().unwrap();
            assert_eq!(root_a, root_b);
            assert!((b.width() - 300).abs() <= 2, "w={}", b.width());
            assert!((b.height() - 260).abs() <= 2, "h={}", b.height());
        });
    }
}

#[cfg(test)]
mod star_scroll_repro {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    use ttfm::types::{Order, SType};
    use ttfm::SearchOptions;

    use crate::app::Msg;
    use crate::model::db::{Db, PAGE_SIZE};
    use crate::ui::items::Items;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    fn pump(duration: Duration) {
        let ctx = glib::MainContext::default();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            while ctx.iteration(false) {}
            std::thread::sleep(Duration::from_millis(2));
        }
    }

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
                            items_ui
                                .set_items(&loaded.borrow(), has_more.get());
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
}

#[cfg(test)]
mod side_pane_dictionary_search {
    use std::rc::Rc;
    use std::time::Instant;

    use relm4::gtk;
    use ttfm::TagType;

    use crate::app::Msg;
    use crate::model::db::{Db, TagCursor, TagFilter, TAG_PAGE};
    use crate::model::tags::parse_tag;
    use crate::ui::overlay::Panel;
    use crate::ui::side::{Side, SideTab, TagList};
    use crate::ui::Ctx;

    fn collect_tags(
        page_at: impl Fn(TagCursor) -> crate::model::db::Page<ttfm::TypedTag>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let mut cursor = Some(TagCursor::default());
        while let Some(at) = cursor {
            let page = page_at(at);
            assert!(page.entries.len() <= TAG_PAGE);
            out.extend(page.entries.iter().map(|tag| tag.to_string()));
            cursor = page.next;
        }
        out
    }

    fn collect_types(db: &Db, filter: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cursor = Some(TagCursor::default());
        while let Some(at) = cursor {
            let page = db.type_page(filter, at);
            assert!(page.entries.len() <= TAG_PAGE);
            out.extend(page.entries.iter().map(|t| t.to_string()));
            cursor = page.next;
        }
        out
    }

    #[test]
    fn right_pane_search_uses_fast_dictionary_lookup() {
        crate::on_gtk_thread(run_right_pane_search);
    }

    fn run_right_pane_search() {
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db: db.clone(),
            panel: Panel::new(&overlay),
        };
        let side = Side::new(&ctx);
        assert_eq!(side.tab(), SideTab::Tags);

        let setup_started = Instant::now();
        for index in 0..25 {
            let tag = parse_tag(&format!("bulk:n{index:02}")).unwrap();
            assert!(db.create_tag(&tag).unwrap());
        }
        let spaced = parse_tag("project:\"two words\"").unwrap();
        assert!(db.create_tag(&spaced).unwrap());
        assert!(db.create_type(&TagType::from("mood")).unwrap());
        let setup_elapsed = setup_started.elapsed();
        assert!(
            setup_elapsed.as_secs_f64() < 5.0,
            "creating definitions took too long: {setup_elapsed:?}"
        );

        let started = Instant::now();
        side.show_inspector(0, Vec::new(), 1);
        side.load_more(TagList::System);
        side.show_types_tab();
        side.load_more(TagList::User);
        side.load_more(TagList::System);
        side.show_tags_tab();

        let all_user =
            collect_tags(|at| db.user_tag_page(&TagFilter::default(), at));
        assert_eq!(all_user.len(), 30);
        assert!(all_user.contains(&"project:two words".to_string()));

        let filtered_user =
            collect_tags(|at| db.user_tag_page(&TagFilter::new("", "sel"), at));
        assert_eq!(filtered_user, ["project:selector"]);

        let sys_by_type = collect_tags(|at| {
            db.system_tag_page(&TagFilter::new("ext", "to"), at)
        });
        assert_eq!(sys_by_type, ["extension:toml"]);

        let sys_by_label = collect_tags(|at| {
            db.system_tag_page(&TagFilter::new("", "toml"), at)
        });
        assert!(sys_by_label.contains(&"extension:toml".to_string()));

        let all_types = collect_types(&db, "");
        assert!(all_types.contains(&"mood".to_string()));
        assert_eq!(collect_types(&db, "moo"), ["mood"]);

        assert!(db.knows_tag(&spaced));
        assert!(!db.knows_tag(&parse_tag("brandnew:missing").unwrap()));
        assert!(db.knows_type(&TagType::from("mood")));
        assert!(!db.knows_type(&TagType::from("unknown_type")));

        let elapsed = started.elapsed();
        assert!(
            elapsed.as_secs_f64() < 2.0,
            "right pane dictionary search took too long: {elapsed:?}"
        );
    }
}

#[cfg(test)]
mod right_pane_unified_tabs {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::tags::parse_tag;
    use crate::ui::overlay::Panel;
    use crate::ui::side::{Side, SideAddKind, SideTab, TagList};
    use crate::ui::Ctx;

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = vec![root.clone()];
        let mut index = 0;
        while index < found.len() {
            let mut child = found[index].first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                found.push(widget);
            }
            index += 1;
        }
        found
    }

    fn named(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
        descendants(root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == name)
            .unwrap_or_else(|| panic!("widget {name} must exist"))
    }

    fn type_toggle_button(inspector: &gtk::Box) -> gtk::ToggleButton {
        named(inspector, "side-type-toggle")
            .downcast::<gtk::ToggleButton>()
            .expect("side-type-toggle must be ToggleButton")
    }

    fn finder_entries(inspector: &gtk::Box) -> gtk::Entry {
        let entries: Vec<gtk::Entry> = descendants(inspector.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("finder-entry"))
            .filter_map(|w| w.downcast::<gtk::Entry>().ok())
            .collect();
        assert_eq!(entries.len(), 1);
        entries[0].clone()
    }

    fn tag_chips_matching(root: &gtk::Widget, text: &str) -> Vec<gtk::Widget> {
        descendants(root)
            .into_iter()
            .filter(|w| {
                (w.has_css_class("tag-chip")
                    || w.has_css_class("tag-chip-forbidden"))
                    && w.tooltip_text().as_deref() == Some(text)
            })
            .collect()
    }

    fn type_chips_matching(
        root: &gtk::Widget,
        prefix: &str,
    ) -> Vec<gtk::Label> {
        descendants(root)
            .into_iter()
            .filter(|w| w.has_css_class("tag-chip"))
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .filter(|l| l.label().starts_with(prefix))
            .collect()
    }

    async fn collect_msgs(
        rx: relm4::Receiver<Msg>,
        seen: Rc<RefCell<Vec<Msg>>>,
    ) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    #[test]
    fn right_pane_unifies_selected_tags_and_types_with_dashed_frame() {
        crate::on_gtk_thread(run_unified_right_pane);
    }

    fn run_unified_right_pane() {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default()
            .spawn_local(collect_msgs(rx, seen.clone()));
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let side = Side::new(&ctx);

        let type_toggle = type_toggle_button(&side.inspector);
        assert!(!type_toggle.is_active());
        assert_eq!(side.tab(), SideTab::Tags);

        let tags_frame = named(&side.inspector, "selected-tags-frame");
        assert!(tags_frame.has_css_class("selected-tags-frame"));

        side.show_inspector(0, Vec::new(), 1);
        assert!(!tags_frame.is_visible());

        let album = parse_tag("album:holiday").unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let kind = parse_tag("item_kind:file").unwrap();
        let attached =
            vec![(album.clone(), 1), (todo.clone(), 1), (kind.clone(), 1)];
        side.show_inspector(1, attached.clone(), 1);
        assert_eq!(side.tab(), SideTab::Tags);
        assert!(tags_frame.is_visible());
        assert_eq!(tag_chips_matching(&tags_frame, "album:holiday").len(), 1);
        assert_eq!(tag_chips_matching(&tags_frame, "status:todo").len(), 1);
        assert_eq!(tag_chips_matching(&tags_frame, "item_kind:file").len(), 1);
        assert_eq!(
            tag_chips_matching(side.inspector.upcast_ref(), "status:todo")
                .len(),
            1
        );
        assert!(tag_chips_matching(&tags_frame, "project:selector").is_empty());
        assert_eq!(
            tag_chips_matching(side.inspector.upcast_ref(), "project:selector")
                .len(),
            1
        );

        let finder_entry = finder_entries(&side.inspector);
        let add_attach = named(&tags_frame, "side-add-attach")
            .downcast::<gtk::Button>()
            .unwrap();
        let add_tag = named(&side.inspector, "side-add-tag")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!add_tag.is_ancestor(&tags_frame));

        finder_entry.set_text("project:brandnew");
        side.show_inspector(1, attached.clone(), 1);
        assert!(add_attach.is_visible());
        assert!(add_tag.is_visible());
        assert_eq!(add_attach.label().as_deref(), Some("+ (project:brandnew)"));
        assert_eq!(add_tag.label().as_deref(), Some("+ (project:brandnew)"));
        drain(&seen);
        add_attach.emit_clicked();
        add_tag.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::SideAdd(SideAddKind::Attach, t) if t == "project:brandnew"
        )));
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::SideAdd(SideAddKind::CreateTag, t) if t == "project:brandnew"
        )));

        finder_entry.set_text("project:selector");
        side.show_inspector(1, attached.clone(), 1);
        assert!(add_attach.is_visible());
        assert!(!add_tag.is_visible());

        finder_entry.set_text("");
        type_toggle.set_active(true);
        side.show_inspector(1, attached.clone(), 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(tags_frame.is_visible());
        assert_eq!(type_chips_matching(&tags_frame, "album:").len(), 1);
        assert_eq!(type_chips_matching(&tags_frame, "status:").len(), 1);
        assert_eq!(type_chips_matching(&tags_frame, "item_kind:").len(), 1);
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "album:").len(),
            1
        );
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "status:").len(),
            1
        );
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "item_kind:")
                .len(),
            1
        );
        assert!(type_chips_matching(&tags_frame, "project:").is_empty());
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "project:").len(),
            1
        );

        let add_type = named(&side.inspector, "side-add-type")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!add_type.is_ancestor(&tags_frame));
        finder_entry.set_text("brandnewtype");
        side.show_inspector(1, attached, 1);
        assert!(add_type.is_visible());
        assert_eq!(add_type.label().as_deref(), Some("+ (brandnewtype)"));
        drain(&seen);
        add_type.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::SideAdd(SideAddKind::CreateType, t) if t == "brandnewtype"
        )));
        finder_entry.set_text("");

        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert!(!tags_frame.is_visible());
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "item_kind:")
                .len(),
            1
        );
        side.load_more(TagList::User);
        side.load_more(TagList::System);
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "album:").len(),
            1
        );
        assert_eq!(
            type_chips_matching(side.inspector.upcast_ref(), "status:").len(),
            1
        );

        type_toggle.set_active(false);
        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(side.tab(), SideTab::Tags);
        assert_eq!(
            tag_chips_matching(side.inspector.upcast_ref(), "status:todo")
                .len(),
            1
        );
    }
}

#[cfg(test)]
mod query_bar_mode_button {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::query::{QueryBar, STAR_QUERY};
    use crate::ui::bar::Bar;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    #[test]
    fn mode_button_uses_symbolic_icons_outside_left_of_query_bar() {
        crate::on_gtk_thread(run_query_bar_mode_button);
    }

    fn run_query_bar_mode_button() {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        let title = bar
            .header
            .title_widget()
            .and_downcast::<gtk::Box>()
            .unwrap();
        let mode = title.first_child().and_downcast::<gtk::Button>().unwrap();
        assert_eq!(mode.parent().as_ref(), Some(title.upcast_ref()));
        let frame = mode.next_sibling().unwrap();
        assert!(frame.has_css_class("ttql-input-box"));
        assert!(mode.label().is_none());
        assert_eq!(
            mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );

        let mut query = QueryBar::new(STAR_QUERY);
        bar.show(&query, false);
        assert_eq!(
            mode.icon_name().as_deref(),
            Some("input-keyboard-symbolic")
        );

        query.raw_mode = true;
        bar.show(&query, false);
        assert!(mode.label().is_none());
        assert_eq!(mode.icon_name().as_deref(), Some("view-app-grid-symbolic"));

        let theme = gtk::IconTheme::for_display(&mode.display());
        assert!(theme.has_icon("input-keyboard-symbolic"));
        assert!(theme.has_icon("view-app-grid-symbolic"));
    }
}

#[cfg(test)]
mod left_pane_integration {
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use relm4::gtk;
    use relm4::gtk::gdk;
    use relm4::gtk::glib;
    use relm4::gtk::glib::translate::IntoGlib;
    use relm4::gtk::prelude::*;

    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::favorites::{
        FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
        FAVORITES_FILE,
    };
    use crate::model::history::{HistoryStore, HISTORY_FILE};
    use crate::model::identicon::Identicon;
    use crate::model::pane_layout::{PaneArea, PaneSplit};
    use crate::model::query::{QueryBar, STAR_QUERY};
    use crate::model::ui_prefs::UiPrefsStore;
    use crate::test_support::TempHome;
    use crate::ui::bar::Bar;
    use crate::ui::history_scale::HistoryTick;
    use crate::ui::icon_picker::{
        collect_symbolic_icons, picker_parts, picker_parts_for, IconTarget,
    };
    use crate::ui::left_pane::{
        area_menu, favorite_menu, history_menu, home_menu, FavoriteRow,
        HistoryRow, HomeRow, LeftPane,
    };
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    const SAMPLE: &str = r#"home = "status:todo"

[[favorite]]
query = "project:selector"
name = "Selector"
icon = "folder-symbolic"
pin = 2

[[favorite]]
query = "extension:rs"
symbol = "♪"
pin = 1

[[favorite]]
query = "status:done"
"#;

    fn temp_home(tag: &str) -> TempHome {
        TempHome::new(tag)
    }

    fn pump(duration: Duration) {
        let main = glib::MainContext::default();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            while main.iteration(false) {}
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn ctx_with_overlay() -> (Ctx, gtk::Overlay, relm4::Receiver<Msg>) {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        (ctx, overlay, rx)
    }

    fn ctx_with_rx() -> (Ctx, relm4::Receiver<Msg>) {
        let (ctx, _overlay, rx) = ctx_with_overlay();
        (ctx, rx)
    }

    async fn collect(rx: relm4::Receiver<Msg>, seen: Rc<RefCell<Vec<Msg>>>) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn listen(rx: relm4::Receiver<Msg>) -> Rc<RefCell<Vec<Msg>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
        seen
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = vec![root.clone()];
        let mut index = 0;
        while index < found.len() {
            let mut child = found[index].first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                found.push(widget);
            }
            index += 1;
        }
        found
    }

    fn named(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
        descendants(root.upcast_ref())
            .into_iter()
            .find(|widget| widget.widget_name() == name)
            .unwrap_or_else(|| panic!("{name} must exist"))
    }

    fn has_named(root: &impl IsA<gtk::Widget>, name: &str) -> bool {
        descendants(root.upcast_ref())
            .into_iter()
            .any(|widget| widget.widget_name() == name)
    }

    fn children(parent: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = Vec::new();
        let mut child = parent.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            found.push(widget);
        }
        found
    }

    fn row_icon(row: &gtk::Widget) -> gtk::Widget {
        let content = row.first_child().expect("a row has content");
        content.first_child().expect("a row has an icon")
    }

    fn unwrap_icon(mut widget: gtk::Widget) -> gtk::Widget {
        loop {
            if let Some(center) = widget.downcast_ref::<gtk::CenterBox>() {
                widget = center.center_widget().expect("center icon widget");
                continue;
            }
            if let Some(frame) = widget.downcast_ref::<gtk::Box>() {
                widget = frame.first_child().expect("frame child icon");
                continue;
            }
            if let Some(overlay) = widget.downcast_ref::<gtk::Overlay>() {
                widget = overlay.child().expect("overlay base icon");
                continue;
            }
            return widget;
        }
    }

    fn icon_text(row: &gtk::Widget) -> String {
        let icon = unwrap_icon(row_icon(row));
        if let Some(image) = icon.downcast_ref::<gtk::Image>() {
            return image.icon_name().unwrap_or_default().to_string();
        }
        if icon.is::<gtk::DrawingArea>() {
            assert!(icon.has_css_class("identicon"));
            return "auto".to_string();
        }
        let label = icon.downcast::<gtk::Label>().expect("a text icon");
        label.label().to_string()
    }

    fn has_fav_badge(row: &gtk::Widget) -> bool {
        descendants(row)
            .into_iter()
            .any(|w| w.has_css_class("left-pane-fav-corner"))
    }

    fn has_current_frame(row: &gtk::Widget) -> bool {
        descendants(row)
            .into_iter()
            .any(|w| w.has_css_class("left-pane-history-current"))
    }

    fn trigger_long_press(widget: &gtk::Widget) {
        let controllers = widget.observe_controllers();
        let press = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .find_map(|item| item.downcast::<gtk::GestureLongPress>().ok())
            .expect("the row must watch long press");
        press.emit_by_name::<()>("pressed", &[&5.0f64, &5.0f64]);
    }

    fn history_icons(total: usize, active_count: usize) -> Vec<String> {
        let active = active_count.min(total);
        let mut icons = vec!["auto".to_string(); active];
        icons.resize(total, "-".to_string());
        icons
    }

    fn row_icons(area: &gtk::Widget) -> Vec<String> {
        children(area).iter().map(icon_text).collect()
    }

    fn tick_symbol(row: &gtk::Widget) -> &'static str {
        let map = [("history-tick-medium", "━"), ("history-tick-minor", "-")];
        map.iter()
            .find(|(class, _)| row.has_css_class(class))
            .map_or("", |(_, sym)| *sym)
    }

    fn row_ticks(history: &gtk::Widget) -> Vec<&'static str> {
        children(history).iter().map(tick_symbol).collect()
    }

    fn menu_state(menu: &gtk::Box) -> Vec<(String, bool)> {
        let buttons = children(menu.upcast_ref());
        let state = buttons.iter().filter_map(|widget| {
            let button = widget.downcast_ref::<gtk::Button>()?;
            Some((button.label()?.to_string(), button.is_sensitive()))
        });
        state.collect()
    }

    fn leave_focus(entry: &gtk::Entry) {
        let controllers = entry.observe_controllers();
        let focus = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .find_map(|item| item.downcast::<gtk::EventControllerFocus>().ok())
            .expect("the entry must watch its focus");
        focus.emit_by_name::<()>("leave", &[]);
    }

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

    fn history_row(query: &str, registered: bool, pinned: bool) -> HistoryRow {
        HistoryRow {
            age: 0,
            icon: FavoriteIcon::Auto(Identicon::for_query(query)),
            text: query.to_string(),
            query: query.to_string(),
            symbol: None,
            tick: Some(HistoryTick::Medium),
            registered,
            pinned,
            current: true,
            enabled: true,
        }
    }

    fn state(entries: &[(&str, bool)]) -> Vec<(String, bool)> {
        let owned = entries.iter().map(|(label, on)| (label.to_string(), *on));
        owned.collect()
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
                m, Msg::ToggleFavorite(q) if q == "project:selector"
            )),
            "{sent:?}"
        );
        assert!(
            sent.iter().all(|m| !matches!(m, Msg::SelectHistory(_))),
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
        let expected =
            state(&[("現在のクエリを設定", true), ("ホームを空に戻す", false)]);
        assert_eq!(menu_state(&home_menu(&ctx, &home)), expected);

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
            Msg::SetQueryIcon(q, Some(name)) => {
                q == "extension:rs" && name == "user-home-symbolic"
            }
            _ => false,
        };
        assert!(sent.iter().any(chosen), "{sent:?}");

        default_btn.emit_clicked();
        let sent = drain(&seen);
        let unset = |msg: &Msg| match msg {
            Msg::SetQueryIcon(q, None) => q == "extension:rs",
            _ => false,
        };
        assert!(sent.iter().any(unset), "{sent:?}");

        symbol.set_text("★x");
        symbol.emit_activate();
        let sent = drain(&seen);
        let typed = |msg: &Msg| match msg {
            Msg::SetQuerySymbol(q, text) => q == "extension:rs" && text == "★x",
            _ => false,
        };
        assert!(sent.iter().any(typed), "{sent:?}");
    }

    fn toggle_btn(
        root: &impl IsA<gtk::Widget>,
        name: &str,
    ) -> gtk::ToggleButton {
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
        let travel_count =
            emojis::Group::TravelAndPlaces.emojis().count() as u32;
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
            Msg::SetQuerySymbol(q, text) => q == "extension:rs" && text == "🚀",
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
        bar.show(&query, false);
        pane.show(&store, &query);
        let raw = descendants(bar.header.upcast_ref())
            .into_iter()
            .find_map(|widget| widget.downcast::<gtk::Entry>().ok())
            .expect("the query bar has a raw entry");

        raw.set_text("project:sel");
        apply(&mut query, drain(&seen));
        assert_eq!(query.draft, "project:sel");
        assert_eq!(query.committed, STAR_QUERY);
        bar.show(&query, false);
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

    fn emit_scroll(widget: &gtk::Widget, dy: f64) -> bool {
        let controllers = widget.observe_controllers();
        let scroller = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .find_map(|item| item.downcast::<gtk::EventControllerScroll>().ok())
            .expect("the area must listen to scroll");
        scroller.emit_by_name::<bool>("scroll", &[&0.0f64, &dy])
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
        bar.show(&query, false);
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
        assert!(sent.iter().any(|m| matches!(m, Msg::SelectHistory(1))));

        assert!(query.select_history(1).unwrap());
        bar.show(&query, false);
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
        let (ctx, overlay, _rx) = ctx_with_overlay();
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
        emit_click_release(&label);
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
            (first_card.margin_top() as f32)
                >= bounds.y() + bounds.height() - 1.0,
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

    fn press_key(entry: &gtk::Entry, key: gdk::Key) {
        let controllers = entry.observe_controllers();
        let keys = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .find_map(|item| item.downcast::<gtk::EventControllerKey>().ok())
            .expect("the entry must watch keys");
        let code = 0u32;
        let state = gdk::ModifierType::empty();
        keys.emit_by_name::<bool>(
            "key-pressed",
            &[&key.into_glib(), &code, &state],
        );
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
            msgs.iter().any(|m| matches!(m, Msg::RenameFavorite(..)))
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
            matches!(msg, Msg::RenameFavorite(0, text) if text == "Custom Name")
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
        emit_click_release(&label);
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
        scroller.set_can_focus(true);
        scroller.grab_focus();
        pump(Duration::from_millis(30));
        assert!(gtk::prelude::WidgetExt::is_visible(&entry));

        ctx.panel.close();
        pump(Duration::from_millis(50));
        assert!(!gtk::prelude::WidgetExt::is_visible(&entry));
        assert!(label.is_visible());
        let sent = drain(&seen);
        assert!(
            sent.iter()
                .any(|m| matches!(m, Msg::SetHome(t) if t == "status:")),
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
        emit_click_release(label.upcast_ref());
        pump(Duration::from_millis(40));

        store.set_home("extension:rs").unwrap();
        pane.show(&store, &query);
        press_key(&entry, gdk::Key::Escape);
        assert_eq!(label.text(), "extension:rs");
    }

    fn assert_history_state(
        pane: &LeftPane,
        visible_rows: usize,
        top_query: &str,
        current_slot: usize,
        current_query: &str,
        expected_ticks: &[&str],
    ) {
        let history = named(&pane.root, "left-pane-history");
        assert_eq!(row_icons(&history), vec!["auto"; visible_rows]);
        let rows = children(&history);
        assert!(rows.iter().all(|row| row.is_sensitive()));
        assert_eq!(rows[0].tooltip_text().as_deref(), Some(top_query));
        let current = named(&pane.root, "left-pane-current");
        assert_eq!(rows[current_slot], current);
        assert_eq!(current.tooltip_text().as_deref(), Some(current_query));
        assert!(has_current_frame(&current));
        let non_cur = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != current_slot)
            .all(|(_, row)| !has_current_frame(row));
        assert!(non_cur);
        assert!(!has_named(&pane.root, "left-pane-history-pointer"));
        let scale = named(&pane.root, "left-pane-history-scale");
        assert!(!scale.can_target());
        let ticks = row_ticks(&history);
        assert_eq!(&ticks[..expected_ticks.len()], expected_ticks);
    }

    fn wait_for_height(widget: &gtk::Widget) {
        let ok =
            crate::pump_until(Duration::from_secs(2), || widget.height() > 0);
        assert!(ok, "scroller did not allocate height");
        pump(Duration::from_millis(50));
    }

    fn wait_for_width(widget: &gtk::Widget, min: i32) {
        let ok =
            crate::pump_until(Duration::from_secs(2), || widget.width() >= min);
        assert!(ok, "width={} < {min}", widget.width());
        pump(Duration::from_millis(30));
    }

    struct ScopedCss(gtk::CssProvider);

    impl ScopedCss {
        fn load_str(css: &str) -> Self {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(css);
            if let Some(display) = gdk::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            }
            Self(provider)
        }

        fn load() -> Self {
            Self::load_str(crate::ui::style::MOCK_CSS)
        }
    }

    impl Drop for ScopedCss {
        fn drop(&mut self) {
            if let Some(display) = gdk::Display::default() {
                gtk::style_context_remove_provider_for_display(
                    &display, &self.0,
                );
            }
        }
    }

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
            sent.iter().any(
                |m| matches!(m, Msg::ScrollHistory(1, n) if *n == visible_rows)
            ),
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

    fn marker_btn(sep: &gtk::Widget, class: &str) -> Option<gtk::Button> {
        descendants(sep)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|btn| btn.has_css_class(class))
    }

    #[test]
    fn history_separator_arrows_track_scroll_and_unloaded_disk_entries() {
        crate::on_gtk_thread(run_history_separator_arrows);
    }

    fn run_history_separator_arrows() {
        let _css = ScopedCss::load();
        let dir = temp_home("hist-sep-arrows");
        let lines: String =
            (0..25).map(|i| format!("name:q{i:02}\n")).collect();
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
        let foot_upper = marker_btn(&foot, "left-pane-marker-upper")
            .expect("foot upper peak");
        assert!(marker_btn(&foot, "left-pane-marker-lower").is_none());
        assert!(!bottom_lower.is_visible());
        assert!(foot_upper.is_visible());

        foot_upper.emit_clicked();
        let sent = drain(&seen);
        assert!(
            sent.iter().any(
                |m| matches!(m, Msg::ScrollHistory(1, n) if *n == visible_rows)
            ),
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
            Msg::ScrollHistory(-1, n) => *n == visible_rows,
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
        let seed =
            "name:q00\nname:q01\nname:q02\nname:q01\nname:q00\nname:q03\n";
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

    fn click_menu_item(menu: &gtk::Box, label: &str) {
        let button = children(menu.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|btn| btn.label().as_deref() == Some(label))
            .unwrap_or_else(|| panic!("menu item {label} missing"));
        button.emit_clicked();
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
            Msg::SetQuerySymbol(q, raw) => q == query && raw == symbol,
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
            Msg::OpenHistoryIconPicker(q) => q == "status:wip",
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

    fn has_controller<T: IsA<glib::Object>>(w: &gtk::Widget) -> bool {
        let ctrls = w.observe_controllers();
        for index in 0..ctrls.n_items() {
            let item = ctrls.item(index);
            if item.and_downcast::<T>().is_some() {
                return true;
            }
        }
        false
    }

    fn has_drop_target(widget: &gtk::Widget) -> bool {
        has_controller::<gtk::DropTarget>(widget)
    }

    fn has_motion_controller(widget: &gtk::Widget) -> bool {
        has_controller::<gtk::EventControllerMotion>(widget)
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
            assert_eq!(
                gtk::prelude::WidgetExt::is_visible(&btn),
                want,
                "{name}"
            );
        }
    }

    fn has_focus_msg(msgs: &[Msg], area: PaneArea) -> bool {
        msgs.iter().any(
            |msg| matches!(msg, Msg::TogglePaneFocus(found) if *found == area),
        )
    }

    fn take_split_msg(msgs: &[Msg]) -> Option<PaneSplit> {
        for msg in msgs {
            if let Msg::SetLeftPaneSplit(split) = msg {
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
        let focused_menu =
            area_menu(&ctx, PaneArea::History, back, true, false);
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
        items.iter().any(|item| {
            item.0 == label && sensitive.is_none_or(|s| item.1 == s)
        })
    }

    fn has_step_pin_set(msgs: &[Msg], expected: isize) -> bool {
        msgs.iter()
            .any(|m| matches!(m, Msg::StepPinSet(d) if *d == expected))
    }

    fn has_default_pin_icon_msg(msgs: &[Msg]) -> bool {
        msgs.iter()
            .any(|m| matches!(m, Msg::SetPinSetIcon(0, None)))
    }

    fn has_theme_pin_icon_msg(msgs: &[Msg], icon: &str) -> bool {
        msgs.iter()
            .any(|m| matches!(m, Msg::SetPinSetIcon(0, Some(n)) if n == icon))
    }

    fn has_symbol_pin_icon_msg(msgs: &[Msg], sym: &str) -> bool {
        msgs.iter()
            .any(|m| matches!(m, Msg::SetPinSetSymbol(0, s) if s == sym))
    }

    fn has_rename_pin_set_msg(msgs: &[Msg], name: &str) -> bool {
        msgs.iter()
            .any(|m| matches!(m, Msg::RenamePinSet(0, s) if s == name))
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
    fn pin_sets_switch_via_wheel_and_menu_show_edge_arrows_and_filter_favorites(
    ) {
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
        let (content, _filter) =
            picker_parts_for(ctx, &target, Some("🔥"), icons);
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
}

#[cfg(test)]
mod stage_stack_and_tag_selection {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use relm4::gtk;
    use relm4::gtk::prelude::*;
    use relm4::gtk::{gdk, glib};
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, SearchOptions, TagType, TypedTag};

    use crate::app::{
        blocked_by_delete_preview, blocked_by_focus, inspector_targets_for,
        is_click_inside_preview_area, key_action, resolve_focused_items,
        KeyAction, Msg, StageClickOutcome, StageShelf, Staged,
    };
    use crate::assert_replace_mode_icon;
    use crate::drops::{
        should_auto_demote_stage_drop, side_filter_drop_target,
        side_tag_drop_action, staged_payload_id, SideTagAction,
    };
    use crate::model::db::{Db, TagCursor, TagFilter, TAG_PAGE};
    use crate::model::query::{
        analyze_query_chips, remove_or_tag, remove_or_type, QueryBar,
        STAR_QUERY,
    };
    use crate::model::tags::{
        display_name, format_tag_display, item_all_tags, parse_tag,
        virtual_tag_item, virtual_type_item,
    };
    use crate::model::ui_prefs::UiPrefsStore;
    use crate::test_support::TempHome;
    use crate::ui::bar::Bar;
    use crate::ui::dnd::{
        active_drag, can_accept_drop, extract_cut_types, is_drag_blocked,
        is_focus_active, preview_type_tab_hover, set_active_badge,
        set_active_drag, set_focus_active, Origin, Payload, Zone,
    };
    use crate::ui::items::{DeleteBannerIcon, Items};
    use crate::ui::overlay::Panel;
    use crate::ui::side::{ClickMods, Side, SideTab, TagList};
    use crate::ui::style::MOCK_CSS;
    use crate::ui::Ctx;

    fn pump(duration: Duration) {
        let main = glib::MainContext::default();
        let deadline = Instant::now() + duration;
        while Instant::now() < deadline {
            while main.iteration(false) {}
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = vec![root.clone()];
        let mut index = 0;
        while index < found.len() {
            let mut child = found[index].first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                found.push(widget);
            }
            index += 1;
        }
        found
    }

    async fn collect(rx: relm4::Receiver<Msg>, seen: Rc<RefCell<Vec<Msg>>>) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn listen(rx: relm4::Receiver<Msg>) -> Rc<RefCell<Vec<Msg>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
        seen
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn setup() -> (Ctx, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let seen = listen(rx);
        (ctx, overlay, seen)
    }

    fn setup_mutable() -> (Ctx, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let seen = listen(rx);
        (ctx, overlay, seen)
    }

    fn stage_chip_buttons(stage: &gtk::Box) -> Vec<gtk::Button> {
        let scroller = descendants(stage.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "stage-collapsed-scroll")
            .expect("collapsed stage scroller must exist");
        descendants(&scroller)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .collect()
    }

    fn named_widget(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
        descendants(root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == name)
            .unwrap_or_else(|| panic!("widget {name} must exist"))
    }

    fn floating_panel(overlay: &gtk::Overlay) -> gtk::Box {
        descendants(overlay.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("floating-panel"))
            .and_downcast::<gtk::Box>()
            .expect("floating panel must exist")
    }

    fn find_click_for_button(
        widget: &gtk::Widget,
        button: u32,
    ) -> gtk::GestureClick {
        let controllers = widget.observe_controllers();
        (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .filter_map(|obj| obj.downcast::<gtk::GestureClick>().ok())
            .find(|c| c.button() == button)
            .unwrap_or_else(|| {
                panic!("widget must have GestureClick for button {button}")
            })
    }

    fn click_chip(widget: &gtk::Widget) {
        let click = find_click_for_button(widget, gdk::BUTTON_PRIMARY);
        click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
        click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
    }

    fn press_chip(widget: &gtk::Widget) {
        let click = find_click_for_button(widget, gdk::BUTTON_PRIMARY);
        click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
    }

    fn right_click_widget(widget: &gtk::Widget) {
        let click = find_click_for_button(widget, gdk::BUTTON_SECONDARY);
        click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
    }

    fn has_chip_text(widget: &gtk::Widget, text: &str) -> bool {
        widget.tooltip_text().as_deref() == Some(text)
            || widget
                .downcast_ref::<gtk::Label>()
                .is_some_and(|l| l.label() == text)
    }

    fn find_tag_chip(inspector: &gtk::Box, text: &str) -> gtk::Widget {
        descendants(inspector.upcast_ref())
            .into_iter()
            .find(|w| {
                has_chip_text(w, text)
                    && (w.has_css_class("tag-chip")
                        || w.has_css_class("tag-chip-selected"))
            })
            .unwrap_or_else(|| panic!("tag chip {text} must exist"))
    }

    fn visible_label_identicons(root: &gtk::Widget) -> Vec<gtk::DrawingArea> {
        descendants(root)
            .into_iter()
            .filter(|w| w.has_css_class("label-identicon") && w.is_visible())
            .filter_map(|w| w.downcast::<gtk::DrawingArea>().ok())
            .collect()
    }

    fn visible_label_texts(root: &gtk::Widget) -> Vec<String> {
        descendants(root)
            .into_iter()
            .filter(|w| w.is_visible())
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.label().to_string())
            .collect()
    }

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
        shelf.push_explicit(Staged::single_tag(
            parse_tag("album:holiday").unwrap(),
        ));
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
        let expected_or =
            format!("item_id:{} | item_id:{}", f0.id.as_i64(), f1.id.as_i64());

        items_ui.show(
            false,
            false,
            &[f0.clone(), f1.clone()],
            Some(false),
            None,
        );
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
        let labels: Vec<String> = buttons
            .iter()
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(labels.iter().any(|l| l == "↑ 検索"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "開く (Enter)"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "削除"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "仮置きへ固定"), "{labels:?}");
        assert!(!labels.iter().any(|l| l == "& 追加"), "{labels:?}");

        button_with_label(&buttons, &display_name(&f0)).emit_clicked();
        button_with_label(&buttons, "↑ 検索").emit_clicked();
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| {
                matches!(m, Msg::FocusItems(ids) if ids == &[f0.id])
            }),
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
        let mut found_ids: Vec<_> =
            found.results.iter().map(|i| i.id).collect();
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
        assert_eq!(pin_btn.label().as_deref(), Some("仮置き解除"));
        button_with_label(&buttons, "[TAG] project:selector").emit_clicked();
        button_with_label(&buttons, "↑ 検索").emit_clicked();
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
                matches!(m, Msg::ReplaceQueryTags(t) if t == &[tag_a.clone()])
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
                matches!(m, Msg::ReplaceQueryTags(t) if t.is_empty())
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
                matches!(m, Msg::AppendQueryTags(t) if t == &[tag_b.clone()])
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
                matches!(m, Msg::AppendQueryOrTags(t) if t == &[tag_b.clone()])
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
                    Msg::ReplaceQueryTags(t)
                        if t == &[tag_a.clone(), tag_b.clone()]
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
                matches!(m, Msg::ReplaceQueryTags(t) if t == &[tag_a.clone()])
            }),
            "{msgs:?}"
        );
    }

    #[test]
    fn focus_card_omits_tags_and_right_pane_click_selects_single_while_focused()
    {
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
                w.has_css_class("tag-chip")
                    || w.has_css_class("tag-chip-forbidden")
            })
            .collect();
        assert!(focus_tag_chips.is_empty(), "focus card must omit tag chips");
        let focus_labels = visible_label_texts(&focus);
        assert!(focus_labels.iter().any(|t| t == &display_name(&main_rs)));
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
            !msgs.iter().any(|m| matches!(m, Msg::ReplaceQueryTags(_))),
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
            !msgs.iter().any(|m| matches!(m, Msg::ReplaceQueryTags(_))),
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
            !msgs.iter().any(|m| matches!(m, Msg::AppendQueryTags(_))),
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
                Msg::AppendQueryTags(_) | Msg::AppendQueryOrTags(_)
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
        let type_chips: Vec<gtk::Label> =
            descendants(side.inspector.upcast_ref())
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
                Msg::ReplaceQueryTypes(t) if t == &[type_0.clone()]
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
                Msg::ReplaceQueryTags(t) if t == &[tag_a.clone()]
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
        shelf.push_explicit(Staged::single_tag(
            parse_tag("album:holiday").unwrap(),
        ));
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
    fn bottom_pane_uses_box_layout_and_shows_resize_handle_only_when_expanded()
    {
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

    fn item_card_widget(root: &gtk::Box, item: &Item) -> gtk::Widget {
        let target = item.id.to_string();
        descendants(root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("item-card") && w.widget_name() == target)
            .unwrap_or_else(|| panic!("item card for {target} must exist"))
    }

    fn focus_card_buttons(root: &gtk::Box) -> Vec<gtk::Button> {
        let card = descendants(root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .expect("focus card must exist");
        descendants(&card)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .collect()
    }

    fn button_with_label<'a>(
        buttons: &'a [gtk::Button],
        label: &str,
    ) -> &'a gtk::Button {
        buttons
            .iter()
            .find(|b| b.label().as_deref() == Some(label))
            .unwrap_or_else(|| panic!("button '{label}' must exist"))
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
        let labels: Vec<String> = buttons
            .iter()
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(labels.iter().any(|l| l == "↑ 検索"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "& 追加"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "削除"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "仮置きへ固定"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "閉じる (Esc)"), "{labels:?}");
        assert!(!labels.iter().any(|l| l == "開く (Enter)"), "{labels:?}");

        button_with_label(&buttons, "↑ 検索").emit_clicked();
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
        assert_eq!(pin_btn.label().as_deref(), Some("仮置き解除"));

        // Volatile type item gets ↑/& and no delete button.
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
        let labels: Vec<String> = buttons
            .iter()
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(!labels.iter().any(|l| l == "削除"), "{labels:?}");
        button_with_label(&buttons, "↑ 検索").emit_clicked();
        button_with_label(&buttons, "& 追加").emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| { matches!(m, Msg::SetQuery(q) if q == "project:*") }));
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::AppendQuery(op, q) if op == "&" && q == "project:*"
        )));

        // Regular file keeps Open (Enter) and omits ↑/&.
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
        let labels: Vec<String> = buttons
            .iter()
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(labels.iter().any(|l| l == "開く (Enter)"), "{labels:?}");
        assert!(!labels.iter().any(|l| l == "↑ 検索"), "{labels:?}");
        assert!(!labels.iter().any(|l| l == "& 追加"), "{labels:?}");
    }

    fn panel_button_labels(overlay: &gtk::Overlay) -> Vec<String> {
        let panel = floating_panel(overlay);
        descendants(panel.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect()
    }

    fn click_panel_button(overlay: &gtk::Overlay, label: &str) {
        let panel = floating_panel(overlay);
        let btn = descendants(panel.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| b.label().as_deref() == Some(label))
            .unwrap_or_else(|| panic!("panel button '{label}' must exist"));
        btn.emit_clicked();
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
                Msg::ReplaceQueryTypes(types) if types == &[target_type.clone()]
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
                w.has_css_class("tag-chip")
                    && (has_chip_text(w, "project:selector")
                        || has_chip_text(w, "status:todo"))
            })
            .expect("card tag chip must exist");
        let expected_tag = if has_chip_text(&card_tag, "project:selector") {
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
                "クエリ入れ替え (↑)",
                "クエリへ & 追加",
                "下ペインへ仮置き",
                "詳細を表示",
                "アイテムとして表示",
                "コピー",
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
                w.has_css_class("tag-chip")
                    || w.has_css_class("tag-chip-forbidden")
            })
            .collect();
        assert!(
            focus_tags.is_empty(),
            "focus card must not render tag chips"
        );
        let focus_labels = visible_label_texts(&focus);
        assert!(focus_labels.iter().any(|t| t == &display_name(&main_rs)));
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
        let deadline = Instant::now() + Duration::from_millis(1000);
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
    fn stored_type_and_tag_focus_cache_resolves_and_opens_focus_card() {
        crate::on_gtk_thread(run_stored_type_and_tag_focus);
    }

    fn run_stored_type_and_tag_focus() {
        let (ctx, overlay, _seen) = setup_mutable();
        let items_ui = Items::new(&ctx);
        overlay.set_child(Some(&items_ui.root));
        let _win = crate::test_window(900, 600, &overlay);

        let mood = TagType::from("mood");
        assert!(ctx.db.create_type(&mood).unwrap());
        let type_item = ctx.db.find_type_item(&mood).unwrap();
        let beta = parse_tag("project:beta").unwrap();
        assert!(ctx.db.create_tag(&beta).unwrap());
        let tag_item = ctx.db.find_tag_item(&beta).unwrap();

        let file_items = ctx.db.items("item_kind:file").unwrap();
        assert!(!file_items.is_empty());

        // Stored Type item resolves from focus cache and opens focus card.
        let focus_ids = vec![type_item.id];
        let resolved_type = resolve_focused_items(
            &ctx.db,
            &file_items,
            &focus_ids,
            std::slice::from_ref(&type_item),
        );
        assert_eq!(resolved_type, vec![type_item]);
        items_ui.show(false, false, &resolved_type, Some(false), None);
        pump(Duration::from_millis(20));
        let labels: Vec<String> = focus_card_buttons(&items_ui.root)
            .iter()
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(labels.iter().any(|l| l == "↑ 検索"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "& 追加"), "{labels:?}");

        // Stored Tag item resolves from focus cache and opens focus card.
        let focus_tag_ids = vec![tag_item.id];
        let resolved_tag = resolve_focused_items(
            &ctx.db,
            &file_items,
            &focus_tag_ids,
            std::slice::from_ref(&tag_item),
        );
        assert_eq!(resolved_tag, vec![tag_item]);
        items_ui.show(false, false, &resolved_tag, Some(false), None);
        pump(Duration::from_millis(20));
        let labels: Vec<String> = focus_card_buttons(&items_ui.root)
            .iter()
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(labels.iter().any(|l| l == "↑ 検索"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "& 追加"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "削除"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "仮置きへ固定"), "{labels:?}");
    }

    #[test]
    fn query_bar_compacts_same_length_labels_only_when_overflowing() {
        crate::on_gtk_thread(run_query_bar_compacts_when_overflowing);
    }

    fn run_query_bar_compacts_when_overflowing() {
        let (ctx, overlay, _seen) = setup();
        let long_path = "/workspace/selector/mock/module";
        let bar_wide = Bar::new(&ctx);
        let root_wide = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root_wide.append(&bar_wide.header);
        overlay.set_child(Some(&root_wide));
        let _win = crate::test_window(1100, 200, &overlay);

        let single_query = QueryBar::new(&format!("parentdir:{long_path}"));
        bar_wide.show(&single_query, false);
        pump(Duration::from_millis(30));
        assert!(
            visible_label_identicons(bar_wide.header.upcast_ref()).is_empty(),
            "single fitting query block must not compact"
        );
        assert!(
            visible_label_texts(bar_wide.header.upcast_ref())
                .iter()
                .any(|t| t == long_path),
            "single fitting label must stay full text"
        );
        let id_query =
            QueryBar::new("item_id:2305843009213693952 & file_id:987654321");
        bar_wide.show(&id_query, false);
        pump(Duration::from_millis(30));
        let id_icons = visible_label_identicons(bar_wide.header.upcast_ref());
        assert_eq!(id_icons.len(), 2, "item_id and file_id always iconize");
        assert!(id_icons
            .iter()
            .all(|i| i.content_width() == 20 && i.content_height() == 12));
        let id_texts = visible_label_texts(bar_wide.header.upcast_ref());
        assert!(id_texts.iter().any(|t| t == "item_id:"), "{id_texts:?}");
        assert!(id_texts.iter().any(|t| t == "file_id:"), "{id_texts:?}");
        drop(_win);

        let (ctx2, overlay2, _seen2) = setup();
        let bar_narrow = Bar::new(&ctx2);
        let root_narrow = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root_narrow.append(&bar_narrow.header);
        overlay2.set_child(Some(&root_narrow));
        let _win = crate::test_window(700, 200, &overlay2);

        let multi_query = QueryBar::new(
            "status:a & (project:alpha_01 | project:bravo_01 | \
             project:delta_01 | project:gamma_01 | project:omega_01)",
        );
        bar_narrow.show(&multi_query, false);
        pump(Duration::from_millis(30));

        let icons = visible_label_identicons(bar_narrow.header.upcast_ref());
        assert_eq!(icons.len(), 5, "all equal-length project labels compact");
        assert!(icons
            .iter()
            .all(|icon| icon.content_width() == 20
                && icon.content_height() == 12));
        let texts = visible_label_texts(bar_narrow.header.upcast_ref());
        assert!(texts.iter().any(|t| t == "a"), "{texts:?}");
        assert_eq!(texts.iter().filter(|t| *t == "project:").count(), 5);
    }

    #[test]
    fn bottom_pane_compacts_same_length_labels_before_hiding_overflow() {
        crate::on_gtk_thread(run_bottom_pane_label_compaction);
    }

    fn run_bottom_pane_label_compaction() {
        let (ctx, overlay, _seen) = setup();
        let side = Side::new(&ctx);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&side.stage);
        overlay.set_child(Some(&root));
        let _win = crate::test_window(700, 400, &overlay);

        let long_item = "very_long_document_name_for_single_stage_test.pdf";
        let mut single = StageShelf::default();
        single.push_explicit(Staged::single_item(
            ItemId::Stored(50),
            long_item.into(),
        ));
        side.show_stage(&single, false);
        pump(Duration::from_millis(30));
        assert!(
            visible_label_identicons(side.stage.upcast_ref()).is_empty(),
            "single stage item fitting width must not compact"
        );
        assert!(
            visible_label_texts(side.stage.upcast_ref())
                .iter()
                .any(|t| t == long_item),
            "single fitting stage item must display full text"
        );
        drop(_win);

        let (ctx2, overlay2, _seen2) = setup();
        let side2 = Side::new(&ctx2);
        let root2 = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root2.append(&side2.stage);
        overlay2.set_child(Some(&root2));
        let _win = crate::test_window(620, 400, &overlay2);

        let mut shelf = StageShelf::default();
        shelf
            .push_explicit(Staged::single_tag(parse_tag("status:ok").unwrap()));
        shelf.push_explicit(Staged::single_tag(
            parse_tag("project:long_alpha_12").unwrap(),
        ));
        shelf.push_explicit(Staged::single_tag(
            parse_tag("project:long_bravo_12").unwrap(),
        ));
        shelf.push_explicit(Staged::Items(vec![
            (ItemId::Stored(51), "staged_stack_doc.txt".into()),
            (ItemId::Stored(52), "second.txt".into()),
        ]));
        shelf.push_explicit(Staged::single_type(TagType::from(
            "very_long_overflow_type_name",
        )));
        side2.show_stage(&shelf, false);
        pump(Duration::from_millis(30));

        let chips = stage_chip_buttons(&side2.stage);
        assert_eq!(chips.len(), 5);
        assert_eq!(
            visible_label_identicons(chips[1].upcast_ref()).len(),
            1,
            "first equal-length long tag must compact"
        );
        assert_eq!(
            visible_label_identicons(chips[2].upcast_ref()).len(),
            1,
            "second equal-length long tag must compact simultaneously"
        );
        assert!(
            visible_label_identicons(chips[0].upcast_ref()).is_empty(),
            "short tag must stay uncompacted"
        );
        let texts1 = visible_label_texts(chips[1].upcast_ref());
        assert!(texts1.iter().any(|t| t == "project:"), "{texts1:?}");
        assert_eq!(
            chips[1].tooltip_text().as_deref(),
            Some("project:long_alpha_12")
        );
        let texts3 = visible_label_texts(chips[3].upcast_ref());
        assert!(texts3.iter().any(|t| t.contains("(+1)")), "{texts3:?}");
        assert!(!chips[4].is_visible(), "overflow tail still hides cleanly");
    }

    #[test]
    fn right_pane_and_card_compact_overflowing_tags_while_focus_shows_full() {
        crate::on_gtk_thread(run_right_pane_card_and_focus_tags);
    }

    fn run_right_pane_card_and_focus_tags() {
        let long_val =
            "very_long_identifier_that_exceeds_right_pane_width_12345";
        let long_tag = parse_tag(&format!("project:{long_val}")).unwrap();
        let short_tag = parse_tag("status:todo").unwrap();
        let kind_tag = parse_tag("item_kind:file").unwrap();

        let (ctx, overlay, _seen) = setup();
        let side = Side::new(&ctx);
        let mut item =
            Item::new_empty(ItemId::Stored(901), ttfm::ItemKind::File);
        item.tags.push(short_tag.clone(), ttfm::Origin::User);
        item.tags.push(long_tag.clone(), ttfm::Origin::User);
        item.tags.push(kind_tag, ttfm::Origin::Builtin);

        let inspector_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        side.inspector.set_hexpand(true);
        inspector_box.append(&side.inspector);
        overlay.set_child(Some(&inspector_box));
        let _win = crate::test_window(280, 500, &overlay);

        side.show_inspector(
            1,
            vec![(short_tag.clone(), 1), (long_tag.clone(), 1)],
            1,
        );
        pump(Duration::from_millis(30));

        let short_chip = find_tag_chip(&side.inspector, "status:todo");
        let long_text = long_tag.to_string();
        let long_chip = find_tag_chip(&side.inspector, &long_text);
        assert!(visible_label_identicons(&short_chip).is_empty());
        assert_eq!(visible_label_identicons(&long_chip).len(), 1);
        let long_visible = visible_label_texts(&long_chip);
        assert!(long_visible.iter().any(|t| t == "project:"));
        drop(_win);

        // Wide right pane shows full text without identicon.
        let (ctx_w, overlay_w, _) = setup();
        let side_w = Side::new(&ctx_w);
        side_w.inspector.set_hexpand(true);
        overlay_w.set_child(Some(&side_w.inspector));
        let _win = crate::test_window(900, 500, &overlay_w);
        side_w.show_inspector(
            1,
            vec![(short_tag.clone(), 1), (long_tag.clone(), 1)],
            1,
        );
        pump(Duration::from_millis(30));
        let wide_long = find_tag_chip(&side_w.inspector, &long_text);
        assert!(
            visible_label_identicons(&wide_long).is_empty(),
            "wide right pane must show full tag text"
        );
        drop(_win);

        // Center pane card compacts long tag; Focus Card shows full text.
        let (ctx_i, overlay_i, _) = setup();
        let items_ui = Items::new(&ctx_i);
        let items_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        items_box.append(&items_ui.root);
        overlay_i.set_child(Some(&items_box));
        let _win = crate::test_window(900, 600, &overlay_i);

        items_ui.set_items(std::slice::from_ref(&item), false);
        items_ui.show(false, false, &[], None, None);
        pump(Duration::from_millis(30));
        let card = item_card_widget(&items_ui.root, &item);
        let card_short = descendants(&card)
            .into_iter()
            .find(|w| {
                w.has_css_class("tag-chip") && has_chip_text(w, "status:todo")
            })
            .expect("short card tag must exist");
        let card_long = descendants(&card)
            .into_iter()
            .find(|w| {
                w.has_css_class("tag-chip") && has_chip_text(w, &long_text)
            })
            .expect("long card tag must exist");
        assert!(visible_label_identicons(&card_short).is_empty());
        assert_eq!(visible_label_identicons(&card_long).len(), 1);

        items_ui.show(
            false,
            false,
            std::slice::from_ref(&item),
            Some(false),
            None,
        );
        pump(Duration::from_millis(25));
        let focus = descendants(items_ui.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .expect("focus card must exist");
        assert!(descendants(&focus)
            .into_iter()
            .all(|w| !w.has_css_class("tag-chip")
                && !w.has_css_class("tag-chip-forbidden")));
        assert!(!visible_label_texts(&focus).iter().any(|t| t == &long_text));
    }

    #[test]
    fn status_bar_ellipsizes_long_item_id_query_without_expanding_window() {
        crate::on_gtk_thread(run_status_bar_ellipsize_check);
    }

    fn run_status_bar_ellipsize_check() {
        let status = gtk::Label::new(Some("準備完了"));
        crate::app::configure_status_label(&status);
        let ids: Vec<String> = (0..10)
            .map(|n| format!("item_id:{}", 2_305_843_009_213_693_952_i64 + n))
            .collect();
        let note = format!("クエリ実行: {}", ids.join(" | "));
        crate::app::set_status_note(&status, &note);

        assert_eq!(status.ellipsize(), gtk::pango::EllipsizeMode::End);
        assert!(status.hexpands());
        assert_eq!(status.halign(), gtk::Align::Fill);
        assert_eq!(status.xalign(), 0.0);
        assert_eq!(status.tooltip_text().as_deref(), Some(note.as_str()));
        let (min_w, _, _, _) = status.measure(gtk::Orientation::Horizontal, -1);
        assert!(
            min_w < 200,
            "long status min width must stay small: {min_w}"
        );
    }

    #[test]
    fn id_tags_always_iconize_and_tag_copy_writes_clipboard() {
        crate::on_gtk_thread(run_id_tags_and_tag_copy);
    }

    fn run_id_tags_and_tag_copy() {
        let item_tag = parse_tag("item_id:2305843009213693952").unwrap();
        let file_tag = parse_tag("file_id:987654321").unwrap();
        let plain_tag = parse_tag("status:todo").unwrap();
        let item_text = item_tag.to_string();
        let file_text = file_tag.to_string();

        // Wide stage pane iconizes item_id/file_id by default.
        let (ctx, overlay, seen) = setup();
        let side = Side::new(&ctx);
        let items_ui = Items::new(&ctx);
        let bar = Bar::new(&ctx);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        root.append(&items_ui.root);
        root.append(&side.inspector);
        root.append(&side.stage);
        overlay.set_child(Some(&root));
        let _win = crate::test_window(1100, 760, &overlay);

        let mut shelf = StageShelf::default();
        shelf.push_explicit(Staged::single_tag(item_tag.clone()));
        shelf.push_explicit(Staged::single_tag(file_tag.clone()));
        shelf.push_explicit(Staged::single_tag(plain_tag.clone()));
        side.show_stage(&shelf, false);
        pump(Duration::from_millis(30));
        let chips = stage_chip_buttons(&side.stage);
        assert_eq!(visible_label_identicons(chips[0].upcast_ref()).len(), 1);
        assert_eq!(visible_label_identicons(chips[1].upcast_ref()).len(), 1);
        assert!(visible_label_identicons(chips[2].upcast_ref()).is_empty());

        // Bottom-pane Staged::Tags context menu has "コピー".
        right_click_widget(chips[0].upcast_ref());
        pump(Duration::from_millis(20));
        assert_eq!(
            panel_button_labels(&overlay),
            vec!["固定解除", "アイテムとして表示", "コピー"]
        );
        click_panel_button(&overlay, "コピー");
        let msgs = drain(&seen);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::CopyText(t) if t == &item_text)),
            "{msgs:?}"
        );

        // Wide right pane Tag tab defaults item_id/file_id to identicons.
        side.show_inspector(
            1,
            vec![
                (item_tag.clone(), 1),
                (file_tag.clone(), 1),
                (plain_tag.clone(), 1),
            ],
            1,
        );
        pump(Duration::from_millis(30));
        let find_any = |text: &str| {
            descendants(side.inspector.upcast_ref())
                .into_iter()
                .find(|w| {
                    (w.has_css_class("tag-chip")
                        || w.has_css_class("tag-chip-forbidden"))
                        && has_chip_text(w, text)
                })
                .unwrap_or_else(|| panic!("chip {text} must exist"))
        };
        assert_eq!(visible_label_identicons(&find_any(&item_text)).len(), 1);
        assert_eq!(visible_label_identicons(&find_any(&file_text)).len(), 1);
        assert!(visible_label_identicons(&find_any("status:todo")).is_empty());

        // Center card iconizes item_id/file_id, Focus Card keeps full text.
        let mut item =
            Item::new_empty(ItemId::Stored(950), ttfm::ItemKind::File);
        item.tags.push(item_tag.clone(), ttfm::Origin::User);
        item.tags.push(file_tag.clone(), ttfm::Origin::User);
        items_ui.set_items(std::slice::from_ref(&item), false);
        items_ui.show(false, false, &[], None, None);
        pump(Duration::from_millis(30));
        let card = item_card_widget(&items_ui.root, &item);
        assert_eq!(visible_label_identicons(&card).len(), 2);

        items_ui.show(
            false,
            false,
            std::slice::from_ref(&item),
            Some(false),
            None,
        );
        pump(Duration::from_millis(40));
        let focus = descendants(items_ui.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .unwrap();
        assert!(descendants(&focus)
            .into_iter()
            .all(|w| !w.has_css_class("tag-chip")
                && !w.has_css_class("tag-chip-forbidden")));
        let focus_labels = visible_label_texts(&focus);
        assert!(!focus_labels.iter().any(|t| t == &item_text));
        assert!(!focus_labels.iter().any(|t| t == &file_text));
        items_ui.show(false, false, &[], None, None);

        // Query-bar tag block right-click offers "コピー" -> Msg::CopyText.
        bar.show(&QueryBar::new(&file_text), false);
        pump(Duration::from_millis(40));
        let qblock = descendants(bar.header.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("query-block"))
            .expect("query block must exist");
        right_click_widget(&qblock);
        pump(Duration::from_millis(20));
        assert_eq!(panel_button_labels(&overlay), vec!["コピー", "削除"]);
        click_panel_button(&overlay, "コピー");
        let msgs = drain(&seen);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::CopyText(t) if t == &file_text)),
            "{msgs:?}"
        );

        // Ctrl+C shortcut and GTK Display clipboard write roundtrip.
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        let ctrl_shift = ctrl | gdk::ModifierType::SHIFT_MASK;
        assert!(matches!(
            key_action(gdk::Key::c, ctrl, false, false),
            Some(KeyAction::Emit(Msg::CopySelection))
        ));
        assert!(key_action(gdk::Key::c, ctrl_shift, false, false).is_none());
        assert!(key_action(gdk::Key::c, ctrl, true, false).is_none());
        assert!(key_action(gdk::Key::c, ctrl, false, true).is_none());

        let display = gdk::Display::default().unwrap();
        let sample = "status:todo\nproject:selector";
        crate::app::copy_text_to_clipboard(&display, sample);
        pump(Duration::from_millis(20));
        let content = display.clipboard().content().expect("clipboard text");
        let copied: String = content
            .value(String::static_type())
            .expect("string value")
            .get()
            .unwrap();
        assert_eq!(copied, sample);
    }

    #[test]
    fn type_stack_definition_item_actions_and_tab_gestures() {
        crate::on_gtk_thread(run_type_stack_and_tab_gestures);
    }

    fn prepare_drag_value(widget: &gtk::Widget) -> glib::Value {
        let controllers = widget.observe_controllers();
        let source = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .find_map(|obj| obj.downcast::<gtk::DragSource>().ok())
            .expect("widget must have DragSource");
        let provider: gdk::ContentProvider = source
            .emit_by_name::<Option<gdk::ContentProvider>>(
                "prepare",
                &[&4.0f64, &4.0f64],
            )
            .expect("DragSource must prepare ContentProvider");
        let types = provider.formats().types();
        let payload_type = *types
            .iter()
            .find(|t| t.name() == "SelectorPayload")
            .expect("provider must contain SelectorPayload");
        provider
            .value(payload_type)
            .expect("ContentProvider must return SelectorPayload value")
    }

    fn drop_value_on_query_bar(bar: &Bar, value: &glib::Value) {
        use relm4::gtk::glib::translate::ToGlibPtr;

        let target = descendants(bar.header.upcast_ref())
            .into_iter()
            .find_map(|w| {
                let controllers = w.observe_controllers();
                (0..controllers.n_items())
                    .filter_map(|i| controllers.item(i))
                    .find_map(|obj| obj.downcast::<gtk::DropTarget>().ok())
            })
            .expect("Bar must have DropTarget for Zone::Query");
        let gval: *const glib::gobject_ffi::GValue = value.to_glib_none().0;
        let mut accepted: glib::ffi::gboolean = 0;
        unsafe {
            glib::gobject_ffi::g_signal_emit_by_name(
                target.as_ptr().cast(),
                c"drop".as_ptr(),
                gval,
                10.0_f64,
                10.0_f64,
                &mut accepted,
            );
        }
        assert_ne!(accepted, 0);
    }

    fn run_type_stack_and_tab_gestures() {
        let (ctx, overlay, seen) = setup_mutable();
        let bar = Bar::new(&ctx);
        let side = Side::new(&ctx);
        let items_ui = Items::new(&ctx);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
        items_ui.root.set_vexpand(true);
        center.append(&items_ui.root);
        center.append(&side.stage);
        let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
        paned.set_position(820);
        paned.set_start_child(Some(&center));
        paned.set_end_child(Some(&side.inspector));
        paned.set_vexpand(true);
        root.append(&paned);
        overlay.set_child(Some(&root));

        let _win = crate::test_window(1200, 760, &overlay);

        // 1. Right-pane Type tab rubberband selection syncs Type stack & focus.
        let t_proj = TagType::from("project");
        let t_status = TagType::from("status");
        side.show_types_tab();
        pump(Duration::from_millis(40));
        side.simulate_type_rubberband_select(&[
            t_proj.clone(),
            t_status.clone(),
        ]);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTypes(types)
                    if types == &[t_proj.clone(), t_status.clone()]
            )),
            "{msgs:?}"
        );

        let mut shelf = StageShelf::default();
        shelf.sync_selected_types(vec![t_proj.clone(), t_status.clone()]);
        let type_stack_id = shelf.temp()[0].id;
        let t_single = TagType::from("album");
        let single_type_id = shelf
            .push_explicit(Staged::single_type(t_single.clone()))
            .unwrap();
        let tag_a = parse_tag("project:selector").unwrap();
        let tag_b = parse_tag("status:todo").unwrap();
        let tag_stack_id = shelf
            .push_explicit(Staged::Tags(vec![tag_a.clone(), tag_b.clone()]))
            .unwrap();
        side.show_stage(&shelf, false);
        pump(Duration::from_millis(40));

        let chips = stage_chip_buttons(&side.stage);
        assert_eq!(chips.len(), 3);
        assert!(chips[2].has_css_class("stack-chip"));
        assert!(chips[2].has_css_class("stage-temp"));
        assert_eq!(
            descendants(chips[2].upcast_ref())
                .into_iter()
                .filter(|w| w.is::<gtk::DrawingArea>())
                .count(),
            1
        );
        assert!(visible_label_texts(chips[2].upcast_ref())
            .iter()
            .any(|t| t == "project: (+1)"));

        // Right-click menus on staged single/stack Type and Tag stacks.
        right_click_widget(chips[0].upcast_ref());
        pump(Duration::from_millis(20));
        assert_eq!(
            panel_button_labels(&overlay),
            vec!["固定解除", "アイテムとして表示"]
        );
        click_panel_button(&overlay, "アイテムとして表示");
        let msgs = drain(&seen);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::SetQuery(q) if q == "type:album")),
            "{msgs:?}"
        );

        right_click_widget(chips[1].upcast_ref());
        pump(Duration::from_millis(20));
        assert_eq!(
            panel_button_labels(&overlay),
            vec!["固定解除", "アイテムとして表示", "コピー"]
        );
        click_panel_button(&overlay, "アイテムとして表示");
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::SetQuery(q)
                    if q == "tag:\"project:selector\" | tag:\"status:todo\""
            )),
            "{msgs:?}"
        );

        right_click_widget(chips[2].upcast_ref());
        pump(Duration::from_millis(20));
        assert_eq!(
            panel_button_labels(&overlay),
            vec!["固定する", "削除", "アイテムとして表示"]
        );
        click_panel_button(&overlay, "アイテムとして表示");
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::SetQuery(q) if q == "type:project | type:status"
            )),
            "{msgs:?}"
        );
        let _ = (single_type_id, tag_stack_id, type_stack_id);

        // 2. Focus card for Type stack shows actions + "アイテムとして表示".
        let type_items =
            vec![virtual_type_item(&t_proj), virtual_type_item(&t_status)];
        items_ui.show(false, false, &type_items, Some(false), None);
        pump(Duration::from_millis(30));
        let focus = descendants(items_ui.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .unwrap();
        assert!(visible_label_texts(&focus)
            .iter()
            .any(|t| t == "Type スタック (2 件)"));
        let buttons = focus_card_buttons(&items_ui.root);
        button_with_label(&buttons, "↑ 検索").emit_clicked();
        button_with_label(&buttons, "& 追加").emit_clicked();
        button_with_label(&buttons, "アイテムとして表示").emit_clicked();
        let member = descendants(&focus)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| b.label().as_deref() == Some("[TYPE] project"))
            .expect("member Type button must exist");
        member.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(m, Msg::SetQuery(q) if q == "project:* | status:*")
        }));
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::AppendQuery(op, q)
                if op == "&" && q == "project:* | status:*"
        )));
        assert!(msgs.iter().any(|m| {
            matches!(m, Msg::SetQuery(q) if q == "type:project | type:status")
        }));
        assert!(msgs
            .iter()
            .any(|m| { matches!(m, Msg::FocusType(t) if *t == t_proj) }));

        // 3. Center [TYPE] result cell right-click offers "アイテムとして表示".
        assert!(!ctx.db.items("type:project").unwrap().is_empty());
        let mood = TagType::from("mood");
        assert!(ctx.db.create_type(&mood).unwrap());
        let type_cell_item = ctx.db.find_type_item(&mood).unwrap();
        items_ui.set_items(std::slice::from_ref(&type_cell_item), false);
        items_ui.show(false, false, &[], None, None);
        pump(Duration::from_millis(40));
        let type_card = item_card_widget(&items_ui.root, &type_cell_item);
        let type_cell = type_card.parent().unwrap();
        right_click_widget(&type_cell);
        pump(Duration::from_millis(20));
        click_panel_button(&overlay, "アイテムとして表示");
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetQuery(q) if q == "type:mood")));

        // 4. Meta wildcards (tag:* / type:*) appear in System, omit
        // "アイテムとして表示", and drag cleanly to QueryBar.
        let tag_star = parse_tag("tag:*").unwrap();
        let type_star = parse_tag("type:*").unwrap();
        side.show_tags_tab();
        side.apply_finder_filter("tag:*");
        pump(Duration::from_millis(20));
        let tag_star_chip = find_tag_chip(&side.inspector, "tag:*");
        right_click_widget(&tag_star_chip);
        pump(Duration::from_millis(20));
        assert_eq!(
            panel_button_labels(&overlay),
            vec![
                "クエリ入れ替え (↑)",
                "クエリへ & 追加",
                "下ペインへ仮置き",
                "詳細を表示",
                "コピー",
            ]
        );
        ctx.panel.close();

        drain(&seen);
        click_chip(&tag_star_chip);
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ReplaceQueryTags(tags) if tags == &[tag_star.clone()]
        )));

        let tag_drag = prepare_drag_value(&tag_star_chip);
        drop_value_on_query_bar(&bar, &tag_drag);

        side.apply_finder_filter("type:*");
        pump(Duration::from_millis(20));
        let type_star_chip = find_tag_chip(&side.inspector, "type:*");
        right_click_widget(&type_star_chip);
        pump(Duration::from_millis(20));
        assert!(!panel_button_labels(&overlay)
            .iter()
            .any(|l| l == "アイテムとして表示"));
        ctx.panel.close();

        let type_drag = prepare_drag_value(&type_star_chip);
        drop_value_on_query_bar(&bar, &type_drag);
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Library), Zone::Query)
                if *t == tag_star
        )));
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(Payload::Tag(t, Origin::Library), Zone::Query)
                if *t == type_star
        )));
    }

    fn find_motion_controller(
        widget: &gtk::Widget,
    ) -> gtk::EventControllerMotion {
        let ctrls = widget.observe_controllers();
        for index in 0..ctrls.n_items() {
            let item = ctrls.item(index);
            if let Some(motion) =
                item.and_downcast::<gtk::EventControllerMotion>()
            {
                return motion;
            }
        }
        panic!("missing EventControllerMotion");
    }

    #[test]
    fn stage_boost_mutes_hover_until_pointer_moves_or_leaves() {
        crate::on_gtk_thread(run_stage_boost_hover_mute);
    }

    fn run_stage_boost_hover_mute() {
        let (ctx, _overlay, _seen) = setup();
        let side = Side::new(&ctx);
        let _win = crate::test_window(900, 600, &side.stage);

        let mut shelf = StageShelf::default();
        for i in 101..=104 {
            shelf.record_temp(Staged::single_item(
                ItemId::Stored(i),
                format!("f{i}.rs"),
            ));
        }
        let low_id = shelf.temp().last().unwrap().id;
        assert_eq!(shelf.temp().last().unwrap().rank, 7);

        side.show_stage(&shelf, false);
        assert!(side.stage.has_css_class("stage-pane"));
        assert!(!side.stage.has_css_class("stage-hover-muted"));

        let motion = find_motion_controller(side.stage.upcast_ref());
        motion.emit_by_name::<()>("enter", &[&120.0_f64, &16.0_f64]);

        assert_eq!(
            shelf.click_stage(low_id),
            StageClickOutcome::BoostedOnly { new_rank: 13 }
        );
        side.show_stage(&shelf, false);
        assert!(side.stage.has_css_class("stage-hover-muted"));
        let chips = stage_chip_buttons(&side.stage);
        assert!(chips[0].has_css_class("stage-rank-boost"));

        // Synthetic enter and <= 3px jitter keep hover muted.
        motion.emit_by_name::<()>("enter", &[&120.0_f64, &16.0_f64]);
        assert!(side.stage.has_css_class("stage-hover-muted"));
        motion.emit_by_name::<()>("motion", &[&122.0_f64, &17.0_f64]);
        assert!(side.stage.has_css_class("stage-hover-muted"));

        // Real pointer movement (> 3px) clears hover mute.
        motion.emit_by_name::<()>("motion", &[&125.0_f64, &16.0_f64]);
        assert!(!side.stage.has_css_class("stage-hover-muted"));

        // Leaving the stage pane also clears hover mute after a boost.
        assert_eq!(
            shelf.click_stage(low_id),
            StageClickOutcome::BoostedAndOpen { new_rank: 15 }
        );
        side.show_stage(&shelf, false);
        assert!(side.stage.has_css_class("stage-hover-muted"));
        motion.emit_by_name::<()>("leave", &[]);
        assert!(!side.stage.has_css_class("stage-hover-muted"));

        // Cold origin (boost while pointer_pos is None) anchors on enter/motion
        // without unmuting until pointer moves > 3px.
        let second_id = shelf.temp().last().unwrap().id;
        assert_eq!(
            shelf.click_stage(second_id),
            StageClickOutcome::BoostedOnly { new_rank: 13 }
        );
        side.show_stage(&shelf, false);
        assert!(side.stage.has_css_class("stage-hover-muted"));
        motion.emit_by_name::<()>("enter", &[&80.0_f64, &16.0_f64]);
        assert!(side.stage.has_css_class("stage-hover-muted"));
        motion.emit_by_name::<()>("motion", &[&81.0_f64, &16.0_f64]);
        assert!(side.stage.has_css_class("stage-hover-muted"));
        motion.emit_by_name::<()>("motion", &[&85.0_f64, &16.0_f64]);
        assert!(!side.stage.has_css_class("stage-hover-muted"));
    }

    #[test]
    fn focus_dimmer_blocks_background_accepts_drop_and_closes_on_release() {
        crate::on_gtk_thread(run_focus_dimmer_interactions);
    }

    fn run_focus_dimmer_interactions() {
        use relm4::gtk::glib::translate::ToGlibPtr;

        let (ctx, overlay, seen) = setup();
        let items_ui = Items::new(&ctx);
        overlay.set_child(Some(&items_ui.root));
        let _win = crate::test_window(900, 600, &overlay);

        let stack = descendants(items_ui.root.upcast_ref())
            .into_iter()
            .find(|w| w.is::<gtk::Stack>())
            .expect("Items root must contain center gtk::Stack");
        let dimmer = descendants(items_ui.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-dimmer"))
            .expect("Items root must contain .focus-dimmer");
        pump(Duration::from_millis(20));

        // 1. Before focus: center stack accepts targeting and dimmer is hidden.
        assert!(stack.can_target());
        assert!(!dimmer.is_visible());

        // 2. While focused: center stack blocks background targeting, dimmer
        // receives Zone::Center drops, and backdrop closes only on release.
        let main_rs = ctx
            .db
            .items("item_kind:file")
            .unwrap()
            .into_iter()
            .next()
            .expect("seed DB must contain at least one file item");
        items_ui.show(false, false, &[main_rs], Some(false), None);
        pump(Duration::from_millis(30));

        assert!(!stack.can_target());
        assert!(dimmer.is_visible());

        let tag = parse_tag("project:selector").unwrap();
        let provider = crate::ui::dnd::provider(
            Payload::Tag(tag.clone(), Origin::Library),
            &[],
        );
        let payload_type = *provider
            .formats()
            .types()
            .iter()
            .find(|t| t.name() == "SelectorPayload")
            .expect("provider must contain SelectorPayload");
        let value = provider
            .value(payload_type)
            .expect("ContentProvider must return SelectorPayload value");
        let controllers = dimmer.observe_controllers();
        let target = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .find_map(|obj| obj.downcast::<gtk::DropTarget>().ok())
            .expect("focus-dimmer must have DropTarget for Zone::Center");
        let gval: *const glib::gobject_ffi::GValue = value.to_glib_none().0;
        let mut accepted: glib::ffi::gboolean = 0;
        unsafe {
            glib::gobject_ffi::g_signal_emit_by_name(
                target.as_ptr().cast(),
                c"drop".as_ptr(),
                gval,
                10.0_f64,
                10.0_f64,
                &mut accepted,
            );
        }
        assert_ne!(accepted, 0);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::Dropped(Payload::Tag(t, Origin::Library), Zone::Center)
                    if *t == tag
            )),
            "{msgs:?}"
        );

        let click = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .find_map(|obj| obj.downcast::<gtk::GestureClick>().ok())
            .expect("focus-dimmer must have GestureClick");
        click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
        let msgs = drain(&seen);
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::ClickBackground)),
            "pressed alone must not emit ClickBackground: {msgs:?}"
        );
        click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(m, Msg::ClickBackground)),
            "released on backdrop must emit ClickBackground: {msgs:?}"
        );

        // 3. After closing focus: center stack targeting is restored.
        items_ui.show(false, false, &[], None, None);
        pump(Duration::from_millis(20));
        assert!(stack.can_target());
        assert!(!dimmer.is_visible());
    }

    #[test]
    fn right_pane_query_sync_or_and_not_focus_restore_and_non_mutating_gestures(
    ) {
        crate::on_gtk_thread(run_right_pane_query_sync_and_gestures);
    }

    fn run_right_pane_query_sync_and_gestures() {
        let (ctx, overlay, seen) = setup();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);

        side.show_inspector(0, Vec::new(), 1);
        pump(Duration::from_millis(25));

        let tag_a = parse_tag("project:selector").unwrap();
        let tag_b = parse_tag("status:todo").unwrap();
        let chip_a = find_tag_chip(&side.inspector, "project:selector");
        let chip_b = find_tag_chip(&side.inspector, "status:todo");
        let is_selected =
            |w: &gtk::Widget| w.has_css_class("tag-chip-selected");
        let is_and = |w: &gtk::Widget| w.has_css_class("tag-chip-query-and");
        let is_not = |w: &gtk::Widget| w.has_css_class("tag-chip-query-not");

        // 1. Tag tab query role classes: *:* / single / OR / AND / - / :^=.
        side.sync_query_chips(&analyze_query_chips(STAR_QUERY));
        assert!(!is_selected(&chip_a) && !is_and(&chip_a) && !is_not(&chip_a));
        assert!(!is_selected(&chip_b) && !is_and(&chip_b) && !is_not(&chip_b));

        side.sync_query_chips(&analyze_query_chips("project:selector"));
        assert!(is_selected(&chip_a));
        assert!(!is_selected(&chip_b) && !is_and(&chip_b) && !is_not(&chip_b));

        side.sync_query_chips(&analyze_query_chips(
            "project:selector | status:todo",
        ));
        assert!(is_selected(&chip_a) && is_selected(&chip_b));

        side.sync_query_chips(&analyze_query_chips(
            "project:selector & status:todo",
        ));
        assert!(!is_selected(&chip_a) && chip_a.has_css_class("tag-chip"));
        assert!(is_and(&chip_a) && is_and(&chip_b));

        side.sync_query_chips(&analyze_query_chips("status: :^= todo"));
        assert!(!is_selected(&chip_b) && is_not(&chip_b));

        side.sync_query_chips(&analyze_query_chips(
            "project:selector - status:todo",
        ));
        assert!(is_selected(&chip_a) && !is_and(&chip_a) && !is_not(&chip_a));
        assert!(
            !is_selected(&chip_b)
                && chip_b.has_css_class("tag-chip")
                && is_not(&chip_b)
        );
        drain(&seen);

        // 2. Right-click and drag start must NOT emit query changes.
        let is_query_mut = |m: &Msg| {
            matches!(
                m,
                Msg::ReplaceQueryTags(_)
                    | Msg::ReplaceQueryTypes(_)
                    | Msg::SetQuery(_)
                    | Msg::AppendQueryTags(_)
                    | Msg::AppendQuery(_, _)
            )
        };
        right_click_widget(&chip_a);
        pump(Duration::from_millis(20));
        ctx.panel.close();
        let _ = prepare_drag_value(&chip_b);
        pump(Duration::from_millis(20));
        let msgs = drain(&seen);
        assert!(!msgs.iter().any(is_query_mut), "{msgs:?}");

        // 3. Clicking a highlighted NOT chip removes it first; clicking again selects single.
        click_chip(&chip_b);
        pump(Duration::from_millis(20));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryDiffTag(t) if *t == tag_b
            )),
            "{msgs:?}"
        );
        side.sync_query_chips(&analyze_query_chips("project:selector"));
        click_chip(&chip_b);
        pump(Duration::from_millis(20));
        assert!(is_selected(&chip_b) && !is_not(&chip_b));
        assert!(!is_selected(&chip_a));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTags(t) if t == &[tag_b.clone()]
            )),
            "{msgs:?}"
        );

        // 4. Ctrl+rubberband adds OR selection; Ctrl+click deselects 1st.
        side.simulate_rubberband_select(&[tag_a.clone()]);
        drain(&seen);
        side.simulate_rubberband_add(&[tag_b.clone()]);
        pump(Duration::from_millis(20));
        assert!(is_selected(&chip_a) && is_selected(&chip_b));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTags(t)
                    if t == &[tag_a.clone(), tag_b.clone()]
            )),
            "{msgs:?}"
        );

        side.simulate_tag_click(&tag_a, true);
        pump(Duration::from_millis(20));
        assert!(!is_selected(&chip_a) && is_selected(&chip_b));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTags(t) if t == &[tag_b.clone()]
            )),
            "{msgs:?}"
        );

        side.simulate_tag_click(&tag_b, true);
        pump(Duration::from_millis(20));
        assert!(!side.has_tag_selection());
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTags(t) if t.is_empty()
            )),
            "{msgs:?}"
        );

        // Ctrl+click on unselected appends via |; Alt+click appends via &.
        side.simulate_tag_click(&tag_a, true);
        pump(Duration::from_millis(20));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::AppendQueryOrTags(t) if t == &[tag_a.clone()]
            )),
            "{msgs:?}"
        );
        side.simulate_tag_click_mods(
            &tag_b,
            ClickMods {
                alt: true,
                ..Default::default()
            },
        );
        pump(Duration::from_millis(20));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::AppendQueryTags(t) if t == &[tag_b.clone()]
            )),
            "{msgs:?}"
        );

        // 5. Focus isolation restores previous query state on focus exit.
        side.sync_query_chips(&analyze_query_chips(
            "project:selector - status:todo",
        ));
        assert!(is_selected(&chip_a) && is_not(&chip_b));
        drain(&seen);

        side.set_focused(true);
        assert!(!side.has_tag_selection());
        assert!(!is_selected(&chip_a) && !is_not(&chip_b));

        click_chip(&chip_b);
        pump(Duration::from_millis(20));
        assert!(is_selected(&chip_b) && !is_selected(&chip_a));
        let msgs = drain(&seen);
        assert!(!msgs.iter().any(is_query_mut), "{msgs:?}");
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::TagSelectionChanged(t) if t == &[tag_b.clone()]
            )),
            "{msgs:?}"
        );

        side.set_focused(false);
        assert!(
            is_selected(&chip_a) && !is_selected(&chip_b) && is_not(&chip_b)
        );
        let msgs = drain(&seen);
        assert!(!msgs.iter().any(is_query_mut), "{msgs:?}");

        // 6. Type tab query roles.
        side.show_types_tab();
        pump(Duration::from_millis(30));
        let type_chips: Vec<gtk::Label> =
            descendants(side.inspector.upcast_ref())
                .into_iter()
                .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .take(2)
                .collect();
        assert_eq!(type_chips.len(), 2);
        let type_0 = type_chips[0]
            .label()
            .strip_suffix(':')
            .expect("type chip must end with ':'")
            .to_string();
        let type_1 = type_chips[1]
            .label()
            .strip_suffix(':')
            .expect("type chip must end with ':'")
            .to_string();
        let t0_chip: gtk::Widget = type_chips[0].clone().upcast();
        let t1_chip: gtk::Widget = type_chips[1].clone().upcast();

        let or_types_q = format!("{type_0}: | {type_1}:");
        side.sync_query_chips(&analyze_query_chips(&or_types_q));
        assert!(is_selected(&t0_chip) && is_selected(&t1_chip));

        let and_types_q = format!("{type_0}: & {type_1}:");
        side.sync_query_chips(&analyze_query_chips(&and_types_q));
        assert!(!is_selected(&t0_chip) && is_and(&t0_chip));
        assert!(!is_selected(&t1_chip) && is_and(&t1_chip));

        let not_types_q = format!("{type_0}:* - {type_1}:*");
        side.sync_query_chips(&analyze_query_chips(&not_types_q));
        assert!(is_selected(&t0_chip) && !is_not(&t0_chip));
        assert!(!is_selected(&t1_chip) && is_not(&t1_chip));
    }

    #[test]
    fn focus_locks_query_bar_while_keeping_bottom_pane_interactive() {
        crate::on_gtk_thread(run_focus_locks_query_bar);
    }

    fn run_focus_locks_query_bar() {
        let (ctx, overlay, seen) = setup();
        let bar = Bar::new(&ctx);
        let side = Side::new(&ctx);
        let items_ui = Items::new(&ctx);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&bar.header);
        items_ui.root.set_vexpand(true);
        root.append(&items_ui.root);
        root.append(&side.stage);
        overlay.set_child(Some(&root));
        let _win = crate::test_window(1000, 620, &overlay);

        let mut query = QueryBar::new("project:selector");
        query.raw_mode = true;
        bar.show(&query, false);

        let mut shelf = StageShelf::default();
        let stage_id = shelf
            .push_explicit(Staged::single_tag(
                parse_tag("status:todo").unwrap(),
            ))
            .unwrap();
        side.show_stage(&shelf, false);

        let frame = descendants(bar.header.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("ttql-input-box"))
            .expect("query bar frame must exist");
        let mode = frame
            .prev_sibling()
            .expect("mode button must precede frame");
        let view_btn = descendants(bar.header.upcast_ref())
            .into_iter()
            .find(|w| w.tooltip_text().as_deref() == Some("一覧表示切替"))
            .expect("view button must exist");
        let settings_btn = descendants(bar.header.upcast_ref())
            .into_iter()
            .find(|w| w.tooltip_text().as_deref() == Some("メニュー・設定"))
            .expect("settings button must exist");
        let raw = descendants(&frame)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Entry>().ok())
            .expect("raw entry must exist");

        assert!(frame.is_sensitive());
        assert!(mode.is_sensitive());
        assert!(side.stage.is_sensitive());

        raw.grab_focus();
        crate::pump_until(Duration::from_millis(100), || {
            crate::ui::focused_within(&raw)
        });
        assert!(crate::ui::focused_within(&raw));
        ctx.panel
            .open(&frame, 10.0, 10.0, &gtk::Label::new(Some("Cand")));
        assert!(ctx.panel.is_open());

        // Entering focus locks query bar & panel, keeps stage active.
        let item = ctx.db.items("item_kind:file").unwrap()[0].clone();
        bar.set_locked(true);
        bar.show(&query, false);
        items_ui.show(false, false, &[item], Some(false), None);
        pump(Duration::from_millis(20));

        assert!(!frame.is_sensitive());
        assert!(!mode.is_sensitive());
        assert!(!crate::ui::focused_within(&raw));
        assert!(!ctx.panel.is_open());
        assert!(view_btn.is_sensitive());
        assert!(settings_btn.is_sensitive());
        assert!(side.stage.is_sensitive());

        drain(&seen);
        let chips = stage_chip_buttons(&side.stage);
        assert_eq!(chips.len(), 1);
        chips[0].emit_clicked();
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(
                |m| matches!(m, Msg::StagedClicked(id) if *id == stage_id)
            ),
            "{msgs:?}"
        );

        let blocked = [
            Msg::ReplaceBlock(0, "status:todo".into()),
            Msg::DeleteBlock(0),
            Msg::SelectBlock(0, false),
            Msg::WrapBlocks,
            Msg::ToggleRawMode,
            Msg::UpdateDraft("status:".into()),
            Msg::CommitDraft,
            Msg::Dropped(Payload::Query("status:todo".into()), Zone::Query),
        ];
        for msg in &blocked {
            assert!(blocked_by_focus(msg, true), "must block {msg:?}");
        }
        let allowed = [
            Msg::SetQuery("status:todo".into()),
            Msg::AppendQuery("&".into(), "status:todo".into()),
            Msg::SelectHistory(1),
            Msg::UndoQuery,
            Msg::RedoQuery,
            Msg::StagedClicked(stage_id),
            Msg::Dropped(Payload::Query("status:todo".into()), Zone::Center),
            Msg::Dropped(Payload::Query("status:todo".into()), Zone::Stage),
        ];
        for msg in &allowed {
            assert!(!blocked_by_focus(msg, true), "must allow {msg:?}");
        }

        // Leaving focus unlocks query bar frame and mode toggle.
        bar.set_locked(false);
        bar.show(&query, false);
        assert!(frame.is_sensitive());
        assert!(mode.is_sensitive());
    }

    #[test]
    fn system_expander_arrow_is_clickable_and_body_gap_starts_rubberband() {
        crate::on_gtk_thread(run_system_expander_arrow_and_rubberband);
    }

    fn run_system_expander_arrow_and_rubberband() {
        let css = gtk::CssProvider::new();
        css.load_from_string(MOCK_CSS);
        let display = gdk::Display::default();
        if let Some(display) = display.as_ref() {
            gtk::style_context_add_provider_for_display(
                display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let (ctx, overlay, seen) = setup();
        let side = Side::new(&ctx);
        let center = gtk::Box::new(gtk::Orientation::Vertical, 0);
        center.set_hexpand(true);
        let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
        paned.set_position(620);
        paned.set_resize_end_child(false);
        paned.set_shrink_end_child(false);
        paned.set_start_child(Some(&center));
        paned.set_end_child(Some(&side.inspector));
        overlay.set_child(Some(&paned));
        let _win = crate::test_window(960, 620, &overlay);

        side.show_inspector(0, Vec::new(), 1);
        pump(Duration::from_millis(30));

        // 1. Expander arrow (including left edge) clears Paned separator,
        // and "システム" starts expanded by default.
        let exp = named_widget(&side.inspector, "system-tags-expander")
            .downcast::<gtk::Expander>()
            .expect("system expander must exist");
        assert!(exp.is_expanded(), "システム section must expand by default");
        let exp_w = exp.upcast_ref::<gtk::Widget>();
        let arrow = descendants(exp_w)
            .into_iter()
            .find(|w| w.css_name() == "expander")
            .expect("expander arrow widget must exist");
        assert!(arrow.is_mapped() && arrow.width() > 0 && arrow.height() > 0);
        let h = arrow.height() as f32;
        let w = arrow.width() as f32;
        for (ax, ay) in [(1.0_f32, h / 2.0), (w / 2.0, h / 2.0)] {
            let pt = arrow
                .compute_point(&paned, &gtk::graphene::Point::new(ax, ay))
                .expect("arrow point maps to paned");
            let picked = paned
                .pick(pt.x() as f64, pt.y() as f64, gtk::PickFlags::DEFAULT)
                .expect("paned.pick at arrow must hit widget");
            assert_ne!(
                picked.css_name(),
                "separator",
                "arrow point ({ax},{ay}) was swallowed by Paned separator"
            );
            assert!(
                picked == *exp_w || picked.is_ancestor(exp_w),
                "expected expander hit, got {:?}",
                picked.css_name()
            );
        }

        // 2. Default-expanded "システム" lets gap drag select system tags.
        pump(Duration::from_millis(20));

        let sys_box = exp.child().expect("system expander child must exist");
        let sys_flow = descendants(&sys_box)
            .into_iter()
            .find(|w| w.has_css_class("chip-wrap"))
            .expect("system WrapBox must exist");
        let sys_chips: Vec<gtk::Widget> = descendants(&sys_flow)
            .into_iter()
            .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
            .take(2)
            .collect();
        assert!(sys_chips.len() >= 2, "need >= 2 system chips");

        let tags_scroll = descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
            .find(|sc| exp.is_ancestor(sc.upcast_ref::<gtk::Widget>()))
            .expect("tags ScrolledWindow must contain system expander");
        let sc_w = tags_scroll.upcast_ref::<gtk::Widget>();

        // Ensure first 2 system chips are visible inside tags_scroll.
        let flow_pt = sys_flow
            .compute_point(sc_w, &gtk::graphene::Point::zero())
            .unwrap();
        let vadj = tags_scroll.vadjustment();
        if flow_pt.y() + (sys_flow.height() as f32) > sc_w.height() as f32 {
            let target = (vadj.value() + f64::from(flow_pt.y()) - 40.0).clamp(
                vadj.lower(),
                (vadj.upper() - vadj.page_size()).max(0.0),
            );
            vadj.set_value(target);
            pump(Duration::from_millis(20));
        }

        let b0 = sys_chips[0].compute_bounds(sc_w).unwrap();
        let b1 = sys_chips[1].compute_bounds(sc_w).unwrap();
        let flow_b = sys_flow.compute_bounds(sc_w).unwrap();
        let gap_x = (flow_b.x() + flow_b.width() - 2.0) as f64;
        let gap_y = (flow_b.y() + flow_b.height() + 3.0) as f64;
        let end_x = (b0.x().min(b1.x()) + 2.0) as f64;
        let end_y = (b0.y().min(b1.y()) + 2.0) as f64;

        let ctrls = tags_scroll.observe_controllers();
        let drag = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|obj| obj.downcast::<gtk::GestureDrag>().ok())
            .expect("tags_scroll must have GestureDrag");

        drain(&seen);
        drag.emit_by_name::<()>("drag-begin", &[&gap_x, &gap_y]);
        drag.emit_by_name::<()>(
            "drag-update",
            &[&(end_x - gap_x), &(end_y - gap_y)],
        );
        drag.emit_by_name::<()>("drag-end", &[&0.0_f64, &0.0_f64]);
        pump(Duration::from_millis(20));

        assert!(sys_chips[0].has_css_class("tag-chip-selected"));
        assert!(sys_chips[1].has_css_class("tag-chip-selected"));
        let msgs = drain(&seen);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::ReplaceQueryTags(t) if t.len() >= 2)),
            "expected ReplaceQueryTags with >=2 system tags: {msgs:?}"
        );

        if let Some(display) = display.as_ref() {
            gtk::style_context_remove_provider_for_display(display, &css);
        }
    }

    #[test]
    fn selected_frames_and_system_default_expanded_and_collapsible() {
        crate::on_gtk_thread(run_selected_frames_and_system_collapse);
    }

    fn run_selected_frames_and_system_collapse() {
        let (ctx, overlay, _seen) = setup();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);

        side.show_inspector(0, Vec::new(), 1);
        pump(Duration::from_millis(30));

        // 1. System section starts expanded with system chips loaded.
        let sys_exp = named_widget(&side.inspector, "system-tags-expander")
            .downcast::<gtk::Expander>()
            .expect("system expander must exist");
        assert!(sys_exp.is_expanded());
        let sys_box = sys_exp.child().expect("system child must exist");
        let sys_chips: Vec<_> = descendants(&sys_box)
            .into_iter()
            .filter(|w| w.has_css_class("tag-chip"))
            .collect();
        assert!(!sys_chips.is_empty(), "system tags must load on start");
        assert!(sys_chips[0].is_mapped());

        // 2. Focus mode shows expanded selected-tags expander with counts.
        let album = parse_tag("album:holiday").unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let kind = parse_tag("item_kind:file").unwrap();
        let attached = vec![(album, 1), (todo, 1), (kind, 1)];
        side.set_focused(true);
        side.show_inspector(1, attached.clone(), 1);
        pump(Duration::from_millis(30));

        let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
        let tags_exp = named_widget(&tags_frame, "selected-tags-expander")
            .downcast::<gtk::Expander>()
            .expect("selected tags expander must exist");
        assert!(tags_exp.is_expanded());
        let tags_lbl = tags_exp.label().unwrap_or_default();
        assert!(tags_lbl.contains("1 件") && tags_lbl.contains("3"));

        // 3. Collapsing unmaps attached chips, keeps #side-add-attach mapped.
        tags_exp.set_expanded(false);
        pump(Duration::from_millis(20));
        let exp_body = tags_exp.child().unwrap();
        let attached_todo = descendants(&exp_body)
            .into_iter()
            .find(|w| {
                has_chip_text(w, "status:todo") && w.has_css_class("tag-chip")
            })
            .expect("attached status:todo chip must exist");
        assert!(!attached_todo.is_mapped());

        let finder_entry = descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("finder-entry"))
            .filter_map(|w| w.downcast::<gtk::Entry>().ok())
            .next()
            .expect("single finder-entry must exist");
        finder_entry.set_text("project:brandnew");
        side.show_inspector(1, attached.clone(), 1);
        pump(Duration::from_millis(20));
        let add_attach = named_widget(&tags_frame, "side-add-attach");
        assert!(add_attach.is_visible() && add_attach.is_mapped());
        assert!(add_attach.is_ancestor(&tags_frame));
        assert!(!add_attach.is_ancestor(&exp_body));

        // 4. Drag over visible tags skips collapsed attached chips.
        finder_entry.set_text("");
        side.show_inspector(1, attached.clone(), 1);
        pump(Duration::from_millis(20));
        let attached_todo = descendants(&exp_body)
            .into_iter()
            .find(|w| {
                has_chip_text(w, "status:todo") && w.has_css_class("tag-chip")
            })
            .expect("rebuilt attached status:todo chip must exist");
        assert!(!attached_todo.is_mapped());
        let lib_chip = find_tag_chip(&side.inspector, "project:selector");
        let tags_scroll = descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
            .find(|sc| tags_exp.is_ancestor(sc.upcast_ref::<gtk::Widget>()))
            .expect("tags ScrolledWindow must exist");
        let sc_w = tags_scroll.upcast_ref::<gtk::Widget>();
        let lib_b = lib_chip.compute_bounds(sc_w).unwrap();
        let ctrls = tags_scroll.observe_controllers();
        let drag = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|obj| obj.downcast::<gtk::GestureDrag>().ok())
            .expect("tags_scroll must have GestureDrag");
        let start_x = f64::from(sc_w.width() - 20);
        let start_y = f64::from(lib_b.y() + lib_b.height() + 2.0);
        let end_x = 2.0_f64;
        let end_y = 2.0_f64;
        drag.emit_by_name::<()>("drag-begin", &[&start_x, &start_y]);
        drag.emit_by_name::<()>(
            "drag-update",
            &[&(end_x - start_x), &(end_y - start_y)],
        );
        drag.emit_by_name::<()>("drag-end", &[&0.0_f64, &0.0_f64]);
        pump(Duration::from_millis(20));
        assert!(lib_chip.has_css_class("tag-chip-selected"));
        assert!(!attached_todo.has_css_class("tag-chip-selected"));

        // 5. Type mode reuses #selected-tags-expander and keeps heading.
        tags_exp.set_expanded(true);
        side.show_types_tab();
        side.show_inspector(1, attached, 1);
        pump(Duration::from_millis(20));
        assert!(tags_exp.is_expanded());
        let types_lbl = tags_exp.label().unwrap_or_default();
        assert!(types_lbl.contains("1 件") && types_lbl.contains("3"));
        tags_exp.set_expanded(false);
        pump(Duration::from_millis(10));
        assert!(!tags_exp.is_expanded());

        // 6. Exiting focus resets the selected expander to expanded.
        side.set_focused(false);
        assert!(tags_exp.is_expanded());

        // 7. Inspector targets exist only while focused.
        let id1 = ItemId::Stored(10);
        let id2 = ItemId::Stored(20);
        assert!(inspector_targets_for(false, &[id1, id2]).is_empty());
        assert!(inspector_targets_for(true, &[]).is_empty());
        assert_eq!(inspector_targets_for(true, &[id1, id2]), vec![id1, id2]);
    }

    #[test]
    fn right_pane_dnd_between_selected_frame_and_unselected_area() {
        crate::on_gtk_thread(run_right_pane_dnd_selected_unselected);
    }

    fn run_right_pane_dnd_selected_unselected() {
        use relm4::gtk::glib::translate::ToGlibPtr;

        let emit_drop = |widget: &gtk::Widget, payload: Payload| {
            let provider = crate::ui::dnd::provider(payload, &[]);
            let ty = *provider
                .formats()
                .types()
                .iter()
                .find(|t| t.name() == "SelectorPayload")
                .expect("provider must contain SelectorPayload");
            let val = provider.value(ty).expect("provider value");
            let ctrls = widget.observe_controllers();
            let target = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|o| o.downcast::<gtk::DropTarget>().ok())
                .expect("widget must have DropTarget");
            let gval: *const glib::gobject_ffi::GValue = val.to_glib_none().0;
            let mut accepted: glib::ffi::gboolean = 0;
            unsafe {
                glib::gobject_ffi::g_signal_emit_by_name(
                    target.as_ptr().cast(),
                    c"drop".as_ptr(),
                    gval,
                    10.0_f64,
                    10.0_f64,
                    &mut accepted,
                );
            }
            assert_ne!(accepted, 0);
        };

        let (ctx, overlay, seen) = setup();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);

        let todo = parse_tag("status:todo").unwrap();
        let proj = parse_tag("project:selector").unwrap();
        side.set_focused(true);
        side.show_inspector(1, vec![(todo.clone(), 1)], 1);
        pump(Duration::from_millis(30));

        let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
        let tags_exp = named_widget(&tags_frame, "selected-tags-expander")
            .downcast::<gtk::Expander>()
            .expect("selected tags expander must exist");
        let lib_chip = find_tag_chip(&side.inspector, "project:selector");

        // a. Library tag dropped on #selected-tags-frame => SideSelected.
        drain(&seen);
        emit_drop(&tags_frame, Payload::Tag(proj.clone(), Origin::Library));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::Dropped(Payload::Tag(t, Origin::Library), z)
                    if *t == proj && *z == Zone::SideSelected
            )),
            "{msgs:?}"
        );

        // b. Collapsed #selected-tags-frame still emits Zone::SideSelected.
        tags_exp.set_expanded(false);
        pump(Duration::from_millis(15));
        emit_drop(&tags_frame, Payload::Tag(proj.clone(), Origin::Library));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::Dropped(Payload::Tag(t, Origin::Library), z)
                    if *t == proj && *z == Zone::SideSelected
            )),
            "{msgs:?}"
        );

        // c. Expanded attached chip drop emits Chip(_, Origin::Inspector).
        tags_exp.set_expanded(true);
        pump(Duration::from_millis(15));
        let exp_body = tags_exp.child().unwrap();
        let todo_chip = descendants(&exp_body)
            .into_iter()
            .find(|w| {
                has_chip_text(w, "status:todo") && w.has_css_class("tag-chip")
            })
            .expect("attached status:todo chip must exist");
        drain(&seen);
        emit_drop(&todo_chip, Payload::Tag(proj.clone(), Origin::Library));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::Dropped(Payload::Tag(t, Origin::Library), z)
                    if *t == proj
                        && *z == Zone::Chip(todo.clone(), Origin::Inspector)
            )),
            "{msgs:?}"
        );

        // d. Inspector tag dropped on side.inspector => Zone::Side.
        emit_drop(
            side.inspector.upcast_ref(),
            Payload::Tag(todo.clone(), Origin::Inspector),
        );
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::Dropped(Payload::Tag(t, Origin::Inspector), z)
                    if *t == todo && *z == Zone::Side
            )),
            "{msgs:?}"
        );

        // e. Inspector tag dropped on library chip => Chip(_, Library).
        emit_drop(&lib_chip, Payload::Tag(todo.clone(), Origin::Inspector));
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::Dropped(Payload::Tag(t, Origin::Inspector), z)
                    if *t == todo
                        && *z == Zone::Chip(proj.clone(), Origin::Library)
            )),
            "{msgs:?}"
        );

        // Action mapping verification for cross-area vs same-area drops.
        let lib_p = Payload::Tag(proj.clone(), Origin::Library);
        let ins_p = Payload::Tag(todo.clone(), Origin::Inspector);
        assert_eq!(
            side_tag_drop_action(&lib_p, true),
            Some(SideTagAction::Attach(vec![proj.clone()]))
        );
        assert_eq!(
            side_tag_drop_action(&lib_p, false),
            Some(SideTagAction::Ignore)
        );
        assert_eq!(
            side_tag_drop_action(&ins_p, false),
            Some(SideTagAction::Untag(vec![todo]))
        );
        assert_eq!(
            side_tag_drop_action(&ins_p, true),
            Some(SideTagAction::Ignore)
        );
    }

    #[test]
    fn fixed_and_intrinsic_attributes_appear_in_selected_frame_and_system_list()
    {
        crate::on_gtk_thread(run_fixed_intrinsic_attributes);
    }

    fn run_fixed_intrinsic_attributes() {
        use std::path::Path;
        use ttfm::edit::confirm::{
            ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
            ReplaceChoice, TargetConflict,
        };
        use ttfm::edit::{FsMove, QueryType};
        use ttfm::types::Label;

        struct Yes;
        impl ConfirmPrompt for Yes {
            fn ask_confirmation(
                &mut self,
                _: &ConfirmSummary,
            ) -> anyhow::Result<bool> {
                Ok(true)
            }
            fn ask_replace_resolution(
                &mut self,
                _: &ItemId,
                _: &TagType,
                c: &[Label],
            ) -> anyhow::Result<ReplaceChoice> {
                Ok(ReplaceChoice {
                    label: c[0].clone(),
                    for_all: true,
                })
            }
            fn ask_conflict_resolution(
                &mut self,
                _: &ItemId,
                _: &Path,
                _: TargetConflict,
            ) -> anyhow::Result<ConflictChoice> {
                Ok(ConflictChoice::Skip)
            }
            fn ask_hardlink_resolution(
                &mut self,
                _: &ItemId,
                _: &[FsMove],
            ) -> anyhow::Result<HardlinkChoice> {
                Ok(HardlinkChoice::All)
            }
            fn ask_mkdir_confirmation(
                &mut self,
                _: &Path,
            ) -> anyhow::Result<bool> {
                Ok(true)
            }
        }

        let (ctx, overlay, _seen) = setup_mutable();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);

        let item = ctx.db.items("name:main.rs").unwrap()[0].clone();
        let all_tags = item_all_tags(&item);
        let has_type =
            |t: &str| all_tags.iter().any(|tag| tag.tag_type().as_str() == t);
        for req in ["item_id", "item_kind", "origin", "rank", "size", "mtime"] {
            assert!(has_type(req), "missing {req} in {all_tags:?}");
        }
        let mut texts: Vec<String> =
            all_tags.iter().map(|t| t.to_string()).collect();
        texts.sort();
        let mut dedup = texts.clone();
        dedup.dedup();
        assert_eq!(texts.len(), dedup.len(), "duplicate tags in item_all_tags");

        let counts: Vec<(TypedTag, usize)> =
            all_tags.iter().cloned().map(|t| (t, 1)).collect();
        side.set_focused(true);
        side.show_inspector(1, counts, 1);
        pump(Duration::from_millis(30));

        let tags_frame = named_widget(&side.inspector, "selected-tags-frame");
        let chip_by_prefix = |prefix: &str| -> gtk::Widget {
            descendants(&tags_frame)
                .into_iter()
                .find(|w| {
                    (w.has_css_class("tag-chip")
                        || w.has_css_class("tag-chip-forbidden"))
                        && w.tooltip_text()
                            .is_some_and(|t| t.starts_with(prefix))
                })
                .unwrap_or_else(|| panic!("missing chip {prefix}"))
        };

        for prefix in [
            "item_id:",
            "item_kind:",
            "origin:",
            "size:",
            "mtime:",
            "path:",
        ] {
            let chip = chip_by_prefix(prefix);
            assert!(
                chip.has_css_class("tag-chip-forbidden"),
                "{prefix} must have tag-chip-forbidden"
            );
            right_click_widget(&chip);
            pump(Duration::from_millis(15));
            let labels = panel_button_labels(&overlay);
            assert!(
                !labels.contains(&"タグを外す".to_string()),
                "{prefix} menu must omit untag: {labels:?}"
            );
            ctx.panel.close();
        }
        let rank_chip = chip_by_prefix("rank:");
        assert!(rank_chip.has_css_class("tag-chip"));
        assert!(!rank_chip.has_css_class("tag-chip-forbidden"));

        side.show_types_tab();
        side.show_inspector(
            1,
            all_tags.iter().cloned().map(|t| (t, 1)).collect(),
            1,
        );
        pump(Duration::from_millis(20));
        let types_frame = named_widget(&side.inspector, "selected-tags-frame");
        let type_labels = visible_label_texts(&types_frame);
        for req in ["item_id", "item_kind", "origin", "rank", "size", "mtime"] {
            assert!(
                type_labels.iter().any(|l| l.starts_with(req)),
                "missing type {req} in {type_labels:?}"
            );
        }

        let mut sys_texts = Vec::new();
        let mut cursor = Some(TagCursor::default());
        while let Some(at) = cursor {
            let page = ctx.db.system_tag_page(&TagFilter::default(), at);
            sys_texts.extend(page.entries.iter().map(|t| t.to_string()));
            cursor = page.next;
        }
        assert!(sys_texts.contains(&"item_kind:file".to_string()));
        assert!(sys_texts.contains(&"origin:file".to_string()));
        assert!(sys_texts.contains(&"rank:0".to_string()));
        assert!(sys_texts.iter().any(|s| s.starts_with("item_id:")));
        assert!(sys_texts.iter().any(|s| s.starts_with("size:")));
        assert!(sys_texts.iter().any(|s| s.starts_with("mtime:")));

        let mut yes = Yes;
        ctx.db
            .edit("name:main.rs", Some("rank:5"), QueryType::Tag, &mut yes)
            .unwrap();
        let rank_page = ctx
            .db
            .system_tag_page(&TagFilter::new("rank", ""), TagCursor::default());
        let ranks: Vec<String> =
            rank_page.entries.iter().map(|t| t.to_string()).collect();
        assert!(ranks.contains(&"rank:0".to_string()), "{ranks:?}");
        assert!(ranks.contains(&"rank:5".to_string()), "{ranks:?}");
    }

    #[test]
    fn drop_targets_reject_disallowed_payloads_before_drop() {
        crate::on_gtk_thread(run_drop_targets_pre_accept);
    }

    fn run_drop_targets_pre_accept() {
        let (ctx, overlay, _seen) = setup();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);

        side.set_focused(true);
        assert!(is_focus_active());
        side.set_focused(false);
        assert!(!is_focus_active());
        set_focus_active(true);
        assert!(is_focus_active());
        set_focus_active(false);
        assert!(!is_focus_active());

        let todo = parse_tag("status:todo").unwrap();
        let proj = parse_tag("project:selector").unwrap();
        let path_tag = parse_tag("path:/tmp/a").unwrap();
        let item_id_tag = parse_tag("item_id:1").unwrap();
        let size_tag = parse_tag("size:100").unwrap();
        let item_p = Payload::Items(vec![ItemId::Stored(1)]);
        let lib_todo = Payload::Tag(todo.clone(), Origin::Library);
        let ins_todo = Payload::Tag(todo.clone(), Origin::Inspector);
        let ins_path = Payload::Tag(path_tag, Origin::Inspector);
        let ins_id = Payload::Tag(item_id_tag.clone(), Origin::Inspector);
        let lib_size = Payload::Tag(size_tag.clone(), Origin::Library);
        let type_p = Payload::Type(TagType::from("status"), Origin::Library);
        let sys_type_p = Payload::Type(TagType::from("size"), Origin::Library);
        let query_p = Payload::Query("status:todo".into());
        let staged_p = Payload::StagedItems(1, vec![ItemId::Stored(1)]);

        set_active_drag(Some(lib_todo.clone()));
        assert_eq!(active_drag().as_ref(), Some(&lib_todo));

        // Tag-on-tag chip rejects Tag, accepts Items when editable.
        let edit_chip = Zone::Chip(proj, Origin::Inspector);
        let ro_chip = Zone::Chip(size_tag, Origin::Inspector);
        assert!(can_accept_drop(&item_p, &edit_chip, true));
        assert!(can_accept_drop(&staged_p, &edit_chip, false));
        assert!(!can_accept_drop(&lib_todo, &edit_chip, true));
        assert!(!can_accept_drop(&ins_todo, &edit_chip, true));
        assert!(!can_accept_drop(&item_p, &ro_chip, true));

        // Selected frame & unselected area rules.
        assert!(can_accept_drop(&lib_todo, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_todo, &Zone::SideSelected, false));
        assert!(!can_accept_drop(&ins_todo, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&lib_size, &Zone::SideSelected, true));
        assert!(!can_accept_drop(&type_p, &Zone::SideSelected, true));

        assert!(can_accept_drop(&ins_todo, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_todo, &Zone::Side, false));
        assert!(!can_accept_drop(&ins_path, &Zone::Side, true));
        assert!(!can_accept_drop(&ins_id, &Zone::Side, true));
        assert!(!can_accept_drop(&lib_todo, &Zone::Side, true));

        // Trash, Center, Stage, and locked Query.
        assert!(can_accept_drop(&item_p, &Zone::Trash, false));
        assert!(can_accept_drop(&ins_todo, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_path, &Zone::Trash, true));
        assert!(!can_accept_drop(&ins_id, &Zone::Trash, true));
        assert!(can_accept_drop(&lib_todo, &Zone::Trash, false));
        assert!(!can_accept_drop(&lib_size, &Zone::Trash, false));
        assert!(can_accept_drop(&type_p, &Zone::Trash, false));
        assert!(!can_accept_drop(&sys_type_p, &Zone::Trash, false));
        assert!(!can_accept_drop(&query_p, &Zone::Trash, false));

        assert!(can_accept_drop(&lib_todo, &Zone::Center, false));
        assert!(!can_accept_drop(&type_p, &Zone::Center, false));
        assert!(!can_accept_drop(&lib_size, &Zone::Center, false));

        assert!(can_accept_drop(&lib_todo, &Zone::Stage, false));
        assert!(can_accept_drop(&type_p, &Zone::Stage, false));
        assert!(!can_accept_drop(&query_p, &Zone::Stage, false));

        assert!(can_accept_drop(&lib_todo, &Zone::Query, false));
        assert!(!can_accept_drop(&lib_todo, &Zone::Query, true));

        set_active_drag(None);
        assert!(active_drag().is_none());
    }

    #[test]
    fn type_chips_use_colon_and_tab_finder_dnd_filters_with_exact_highlight() {
        crate::on_gtk_thread(run_type_chips_and_tab_finder_dnd);
    }

    fn run_type_chips_and_tab_finder_dnd() {
        use relm4::gtk::glib::translate::ToGlibPtr;

        let emit_drop = |widget: &gtk::Widget, payload: Payload| {
            let provider = crate::ui::dnd::provider(payload, &[]);
            let ty = *provider
                .formats()
                .types()
                .iter()
                .find(|t| t.name() == "SelectorPayload")
                .expect("provider must contain SelectorPayload");
            let val = provider.value(ty).expect("provider value");
            let ctrls = widget.observe_controllers();
            let target = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|o| o.downcast::<gtk::DropTarget>().ok())
                .expect("widget must have DropTarget");
            let gval: *const glib::gobject_ffi::GValue = val.to_glib_none().0;
            let mut accepted: glib::ffi::gboolean = 0;
            unsafe {
                glib::gobject_ffi::g_signal_emit_by_name(
                    target.as_ptr().cast(),
                    c"drop".as_ptr(),
                    gval,
                    4.0_f64,
                    4.0_f64,
                    &mut accepted,
                );
            }
            assert_ne!(accepted, 0);
        };

        let (ctx, overlay, seen) = setup_mutable();
        let todo_extra = parse_tag("status:todo_extra").unwrap();
        assert!(ctx.db.create_tag(&todo_extra).unwrap());
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);

        side.show_inspector(0, Vec::new(), 1);
        pump(Duration::from_millis(25));

        // 1. Type chips render with trailing colon and without strategy hints.
        side.show_types_tab();
        pump(Duration::from_millis(25));
        let type_labels: Vec<gtk::Label> =
            descendants(side.inspector.upcast_ref())
                .into_iter()
                .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .collect();
        assert!(!type_labels.is_empty());
        for lbl in &type_labels {
            let text = lbl.label();
            assert!(text.ends_with(':'), "unexpected type chip label: {text}");
            assert!(!text.contains(" ("), "unexpected strategy suffix: {text}");
        }

        let type_toggle = named_widget(&side.inspector, "side-type-toggle");
        let finder_box = descendants(side.inspector.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("finder-box"))
            .expect("finder box must exist");
        let entries: Vec<gtk::Entry> = descendants(&finder_box)
            .into_iter()
            .filter(|w| w.has_css_class("finder-entry"))
            .filter_map(|w| w.downcast::<gtk::Entry>().ok())
            .collect();
        assert_eq!(entries.len(), 1);
        let finder_entry = &entries[0];

        let name_tag = parse_tag("name:README.md").unwrap();
        let todo = parse_tag("status:todo").unwrap();
        let proj = parse_tag("project:selector").unwrap();
        let done = parse_tag("status:done").unwrap();
        let many_tags = Payload::Tags(
            vec![todo.clone(), proj, done, todo_extra],
            Origin::Library,
        );
        let empty_tags = Payload::Tags(Vec::new(), Origin::Library);
        let name_type = TagType::from("name");
        let many_types = Payload::Types(
            vec![name_type.clone(), TagType::from("status")],
            Origin::Library,
        );
        let items = Payload::Items(vec![ItemId::Stored(1)]);

        // 2. Type toggle & finder pre-accept rules.
        let tag_lib = Payload::Tag(name_tag.clone(), Origin::Library);
        let tag_ins = Payload::Tag(todo.clone(), Origin::Inspector);
        let type_name_p = Payload::Type(name_type, Origin::Library);
        let type_status_p =
            Payload::Type(TagType::from("status"), Origin::Library);
        assert!(can_accept_drop(&tag_lib, &Zone::SideTypeTab, false));
        assert!(can_accept_drop(&tag_ins, &Zone::SideTypeTab, true));
        assert!(can_accept_drop(&many_tags, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&empty_tags, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&type_name_p, &Zone::SideTypeTab, false));
        assert!(!can_accept_drop(&items, &Zone::SideTypeTab, false));

        assert!(can_accept_drop(&tag_lib, &Zone::SideFinder, false));
        assert!(can_accept_drop(&type_name_p, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&many_tags, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&many_types, &Zone::SideFinder, false));
        assert!(!can_accept_drop(&items, &Zone::SideFinder, false));

        let cut_frame = named_widget(&side.inspector, "cut-types-frame");
        assert!(!cut_frame.is_visible());

        // 3. Tag / Tags -> Type toggle adds Type chip(s) without toggling mode
        // or changing Finder.
        side.show_tags_tab();
        pump(Duration::from_millis(20));
        drain(&seen);
        emit_drop(&type_toggle, tag_lib.clone());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(p, Zone::SideTypeTab) if *p == tag_lib
        )));
        let cut_single = extract_cut_types(&tag_lib).unwrap();
        let cut_id_1 = side.add_cut_types(cut_single).unwrap();
        pump(Duration::from_millis(25));
        assert_eq!(side.tab(), SideTab::Tags);
        assert_eq!(finder_entry.text(), "");
        assert!(cut_frame.is_visible());
        let single_cut_lbl = descendants(&cut_frame)
            .into_iter()
            .filter(|w| w.has_css_class("tag-chip"))
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .next()
            .expect("single cut type chip must exist");
        assert_eq!(single_cut_lbl.label(), "name:");

        // Multi-tag drop deduplicates types into a Type stack chip.
        emit_drop(&type_toggle, many_tags.clone());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(p, Zone::SideTypeTab) if *p == many_tags
        )));
        let cut_stack = extract_cut_types(&many_tags).unwrap();
        assert_eq!(
            cut_stack,
            vec![TagType::from("status"), TagType::from("project")]
        );
        let cut_id_2 = side.add_cut_types(cut_stack).unwrap();
        pump(Duration::from_millis(25));
        let stack_chip = descendants(&cut_frame)
            .into_iter()
            .find(|w| w.has_css_class("stack-chip"))
            .expect("cut Type stack chip must exist");
        assert!(
            descendants(&stack_chip)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .any(|l| l.label() == "status: (+1)"),
            "expected 'status: (+1)' inside cut stack chip"
        );
        assert_eq!(
            descendants(&cut_frame)
                .into_iter()
                .filter(|w| w.has_css_class("tag-chip"))
                .count(),
            1
        );

        // Clicking cut chip stages temp types, applies query, and removes it.
        drain(&seen);
        press_chip(single_cut_lbl.upcast_ref());
        click_chip(single_cut_lbl.upcast_ref());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::StageTempTypes(ts) if *ts == [TagType::from("name")]
        )));
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::ReplaceQueryTypes(ts) if *ts == [TagType::from("name")]
        )));
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::RemoveCutType(id) if *id == cut_id_1)));
        assert!(side.remove_cut_type(cut_id_1));
        assert!(cut_frame.is_visible());
        assert!(side.remove_cut_type(cut_id_2));
        assert!(!cut_frame.is_visible());

        // Type mode manual Finder uses 3-tier ranking: Exact, Direct, Indirect.
        side.show_types_tab();
        finder_entry.set_text("name");
        side.show_inspector(0, Vec::new(), 1);
        pump(Duration::from_millis(25));
        let filtered_types: Vec<gtk::Label> =
            descendants(side.inspector.upcast_ref())
                .into_iter()
                .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .collect();
        assert_eq!(filtered_types[0].label(), "name:");
        assert!(filtered_types[0].has_css_class("tag-chip-exact"));
        let filename_chip = filtered_types
            .iter()
            .find(|l| l.label() == "filename:")
            .expect("filename: partial match must appear");
        assert!(!filename_chip.has_css_class("tag-chip-exact"));
        assert!(!filename_chip.has_css_class("tag-chip-indirect"));

        finder_entry.set_text("todo");
        side.show_inspector(0, Vec::new(), 1);
        pump(Duration::from_millis(25));
        let indirect_status = descendants(side.inspector.upcast_ref())
            .into_iter()
            .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .find(|l| l.label() == "status:")
            .expect("status: must appear via status:todo label match");
        assert!(indirect_status.has_css_class("tag-chip-indirect"));
        finder_entry.set_text("");

        // 4. Focused Inspector tag -> Type toggle routes to SideTypeTab.
        side.set_focused(true);
        drain(&seen);
        emit_drop(&type_toggle, tag_ins.clone());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(p, Zone::SideTypeTab) if *p == tag_ins
        )));
        side.set_focused(false);

        // 5. Type -> Finder sets "status:" and stays in current mode.
        side.show_tags_tab();
        drain(&seen);
        emit_drop(&finder_box, type_status_p.clone());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(p, Zone::SideFinder) if *p == type_status_p
        )));
        let query =
            side_filter_drop_target(&type_status_p, &Zone::SideFinder).unwrap();
        side.apply_finder_filter(&query);
        pump(Duration::from_millis(25));
        assert_eq!(side.tab(), SideTab::Tags);
        assert_eq!(finder_entry.text(), "status:");

        // 6. Tag -> Finder sets "status:todo", keeps current mode, and
        // highlights exact matches first.
        side.show_types_tab();
        let todo_p = Payload::Tag(todo.clone(), Origin::Library);
        drain(&seen);
        emit_drop(&finder_box, todo_p.clone());
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::Dropped(p, Zone::SideFinder) if *p == todo_p
        )));
        let query =
            side_filter_drop_target(&todo_p, &Zone::SideFinder).unwrap();
        side.apply_finder_filter(&query);
        pump(Duration::from_millis(25));
        assert_eq!(side.tab(), SideTab::Types);
        assert_eq!(finder_entry.text(), "status:todo");

        side.show_tags_tab();
        pump(Duration::from_millis(25));
        let exact_todo = find_tag_chip(&side.inspector, "status:todo");
        let extra_todo = find_tag_chip(&side.inspector, "status:todo_extra");
        assert!(exact_todo.has_css_class("tag-chip-exact"));
        assert!(!extra_todo.has_css_class("tag-chip-exact"));
        let tag_widgets: Vec<gtk::Widget> =
            descendants(side.inspector.upcast_ref())
                .into_iter()
                .filter(|w| w.is_visible() && w.has_css_class("tag-chip"))
                .collect();
        assert_eq!(
            tag_widgets[0].tooltip_text().as_deref(),
            Some("status:todo")
        );

        // Focused attached tag in #selected-tags-frame also gets exact class.
        side.set_focused(true);
        side.show_inspector(1, vec![(todo, 1)], 2);
        pump(Duration::from_millis(25));
        let frame = named_widget(&side.inspector, "selected-tags-frame");
        let frame_todo = find_tag_chip(&side.inspector, "status:todo");
        assert!(frame_todo.is_ancestor(&frame));
        assert!(frame_todo.has_css_class("tag-chip-exact"));
    }

    #[test]
    fn type_tab_scissors_icon_and_badge_preview_follow_tag_drags() {
        crate::on_gtk_thread(run_type_tab_scissors_and_preview);
    }

    fn run_type_tab_scissors_and_preview() {
        let (ctx, overlay, _seen) = setup();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.inspector));
        let _win = crate::test_window(360, 680, &overlay);
        pump(Duration::from_millis(25));

        let type_toggle = named_widget(&side.inspector, "side-type-toggle");
        let stack = descendants(&type_toggle)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Stack>().ok())
            .expect("type toggle stack must exist");
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
        assert!(!type_toggle.has_css_class("side-type-scissors"));

        let before = type_toggle.compute_bounds(&side.inspector).unwrap();

        let todo = parse_tag("status:todo").unwrap();
        let badge = gtk::Label::new(Some("status:todo"));
        set_active_badge(Some((badge.clone(), "status:todo".into())));
        set_active_drag(Some(Payload::Tag(todo.clone(), Origin::Library)));
        assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
        assert!(type_toggle.has_css_class("side-type-scissors"));
        pump(Duration::from_millis(10));
        let during_single =
            type_toggle.compute_bounds(&side.inspector).unwrap();
        assert!(
            (during_single.x() - before.x()).abs() < 0.5
                && (during_single.width() - before.width()).abs() < 0.5,
            "Type toggle shifted: before={before:?}, during={during_single:?}"
        );

        preview_type_tab_hover(true);
        assert_eq!(badge.label(), "status:");
        preview_type_tab_hover(false);
        assert_eq!(badge.label(), "status:todo");

        // Stacked tag drag also shows scissors without moving toggle.
        let proj = parse_tag("project:selector").unwrap();
        let stack_badge = gtk::Label::new(Some("2 件のタグ"));
        set_active_badge(Some((stack_badge.clone(), "2 件のタグ".into())));
        set_active_drag(Some(Payload::Tags(
            vec![todo.clone(), proj],
            Origin::Library,
        )));
        assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
        assert!(type_toggle.has_css_class("side-type-scissors"));
        pump(Duration::from_millis(10));
        let during_multi = type_toggle.compute_bounds(&side.inspector).unwrap();
        assert!((during_multi.x() - before.x()).abs() < 0.5);
        preview_type_tab_hover(true);
        assert_eq!(stack_badge.label(), "status: (+1)");
        preview_type_tab_hover(false);
        assert_eq!(stack_badge.label(), "2 件のタグ");

        // Same-type tags collapse to single type preview.
        let done = parse_tag("status:done").unwrap();
        set_active_badge(Some((stack_badge.clone(), "2 件のタグ".into())));
        set_active_drag(Some(Payload::Tags(vec![todo, done], Origin::Library)));
        assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
        preview_type_tab_hover(true);
        assert_eq!(stack_badge.label(), "status:");

        set_active_drag(Some(Payload::Type(
            TagType::from("status"),
            Origin::Library,
        )));
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));
        assert!(!type_toggle.has_css_class("side-type-scissors"));

        set_active_drag(Some(Payload::Items(vec![ItemId::Stored(1)])));
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));

        set_active_drag(None);
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-off"));

        let toggle_btn = type_toggle
            .clone()
            .downcast::<gtk::ToggleButton>()
            .expect("side-type-toggle must be ToggleButton");
        toggle_btn.set_active(true);
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-on"));
        set_active_drag(Some(Payload::Tag(
            parse_tag("status:todo").unwrap(),
            Origin::Library,
        )));
        assert_eq!(stack.visible_child_name().as_deref(), Some("scissors"));
        set_active_drag(None);
        assert_eq!(stack.visible_child_name().as_deref(), Some("icon-on"));
    }

    #[test]
    fn stage_pinned_items_auto_demote_on_drop_and_query_apply() {
        crate::on_gtk_thread(run_stage_pinned_auto_demote);
    }

    fn run_stage_pinned_auto_demote() {
        let (ctx, overlay, seen) = setup();
        let side = Side::new(&ctx);
        overlay.set_child(Some(&side.stage));
        let _win = crate::test_window(900, 220, &overlay);

        let mut shelf = StageShelf::default();
        let tag = parse_tag("project:selector").unwrap();
        let pin_id = shelf
            .push_explicit(Staged::single_tag(tag.clone()))
            .unwrap();
        shelf.record_temp(Staged::single_type(TagType::from("status")));
        side.show_stage(&shelf, false);
        pump(Duration::from_millis(25));

        let chips = stage_chip_buttons(&side.stage);
        assert_eq!(chips.len(), 2);

        // Pinned chip "アイテムとして表示" emits SetQuery + DemoteStage.
        right_click_widget(chips[0].upcast_ref());
        pump(Duration::from_millis(20));
        assert_eq!(
            panel_button_labels(&overlay),
            vec!["固定解除", "アイテムとして表示", "コピー"]
        );
        drain(&seen);
        click_panel_button(&overlay, "アイテムとして表示");
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(
            m,
            Msg::SetQuery(q) if q == "tag:\"project:selector\""
        )));
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::DemoteStage(id) if *id == pin_id)));

        // Temp chip "アイテムとして表示" does not emit DemoteStage.
        right_click_widget(chips[1].upcast_ref());
        pump(Duration::from_millis(20));
        drain(&seen);
        click_panel_button(&overlay, "アイテムとして表示");
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetQuery(q) if q == "type:status")));
        assert!(!msgs.iter().any(|m| matches!(m, Msg::DemoteStage(_))));

        // Drop helpers keep Stage/Trash and auto-demote all other zones.
        let p = Payload::Tag(tag.clone(), Origin::Staged(pin_id));
        assert_eq!(staged_payload_id(&p), Some(pin_id));
        assert!(!should_auto_demote_stage_drop(&Zone::Stage));
        assert!(!should_auto_demote_stage_drop(&Zone::Trash));
        assert!(should_auto_demote_stage_drop(&Zone::Query));
        assert!(should_auto_demote_stage_drop(&Zone::Center));
        assert!(should_auto_demote_stage_drop(&Zone::SideTypeTab));
        assert!(shelf.demote_staged(&Staged::single_tag(tag)));
        assert!(!shelf.is_explicit(pin_id));
        assert_eq!(shelf.temp()[0].id, pin_id);
        assert_eq!(shelf.temp()[0].rank, 15);
    }

    #[test]
    fn focus_card_shows_type_properties_only_for_tag_and_type_definitions() {
        crate::on_gtk_thread(run_focus_card_type_properties);
    }

    fn run_focus_card_type_properties() {
        use std::path::Path;
        use ttfm::edit::confirm::{
            ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
            ReplaceChoice, TargetConflict,
        };
        use ttfm::edit::{FsMove, QueryType};
        use ttfm::types::Label;

        struct Yes;
        impl ConfirmPrompt for Yes {
            fn ask_confirmation(
                &mut self,
                _: &ConfirmSummary,
            ) -> anyhow::Result<bool> {
                Ok(true)
            }
            fn ask_replace_resolution(
                &mut self,
                _: &ItemId,
                _: &TagType,
                c: &[Label],
            ) -> anyhow::Result<ReplaceChoice> {
                Ok(ReplaceChoice {
                    label: c[0].clone(),
                    for_all: true,
                })
            }
            fn ask_conflict_resolution(
                &mut self,
                _: &ItemId,
                _: &Path,
                _: TargetConflict,
            ) -> anyhow::Result<ConflictChoice> {
                Ok(ConflictChoice::Skip)
            }
            fn ask_hardlink_resolution(
                &mut self,
                _: &ItemId,
                _: &[FsMove],
            ) -> anyhow::Result<HardlinkChoice> {
                Ok(HardlinkChoice::All)
            }
            fn ask_mkdir_confirmation(
                &mut self,
                _: &Path,
            ) -> anyhow::Result<bool> {
                Ok(true)
            }
        }

        let (ctx, overlay, _seen) = setup_mutable();
        let items_ui = Items::new(&ctx);
        overlay.set_child(Some(&items_ui.root));
        let _win = crate::test_window(900, 600, &overlay);

        let prop_badges = || -> Option<Vec<String>> {
            let props = descendants(items_ui.root.upcast_ref())
                .into_iter()
                .find(|w| w.widget_name() == "focus-type-props")?;
            let labels = descendants(&props)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .map(|l| l.label().to_string())
                .collect();
            Some(labels)
        };

        let size_item = virtual_type_item(&TagType::from("size"));
        items_ui.show(false, false, &[size_item], None, None);
        pump(Duration::from_millis(20));
        assert_eq!(
            prop_badges().as_deref(),
            Some(
                [
                    "戦略: 編集不可".to_string(),
                    "区分: 組み込み".to_string(),
                    "型: integer".to_string(),
                ]
                .as_slice()
            )
        );

        let filename_item = virtual_type_item(&TagType::from("filename"));
        items_ui.show(false, false, &[filename_item], None, None);
        pump(Duration::from_millis(20));
        assert_eq!(
            prop_badges().as_deref(),
            Some(
                [
                    "戦略: Relocate".to_string(),
                    "区分: 組み込み".to_string(),
                    "型: string".to_string(),
                ]
                .as_slice()
            )
        );

        let proj_item = virtual_type_item(&TagType::from("project"));
        items_ui.show(
            false,
            false,
            std::slice::from_ref(&proj_item),
            None,
            None,
        );
        pump(Duration::from_millis(20));
        assert_eq!(
            prop_badges().as_deref(),
            Some(
                [
                    "戦略: Append".to_string(),
                    "区分: ユーザー定義".to_string(),
                    "型: string".to_string(),
                ]
                .as_slice()
            )
        );

        let mut yes = Yes;
        ctx.db
            .edit(
                "type:project",
                Some("strategy:replace"),
                QueryType::Tag,
                &mut yes,
            )
            .unwrap();
        let proj_updated = ctx
            .db
            .find_type_item(&TagType::from("project"))
            .unwrap_or(proj_item);
        items_ui.show(false, false, &[proj_updated], None, None);
        pump(Duration::from_millis(20));
        let updated_badges = prop_badges().unwrap();
        assert!(updated_badges.contains(&"戦略: Replace".to_string()));
        assert!(updated_badges.contains(&"区分: ユーザー定義".to_string()));

        let tag_item = virtual_tag_item(&parse_tag("status:todo").unwrap());
        items_ui.show(false, false, &[tag_item], None, None);
        pump(Duration::from_millis(20));
        let tag_badges = prop_badges().unwrap();
        assert!(tag_badges.contains(&"戦略: Append".to_string()));
        assert!(tag_badges.contains(&"区分: ユーザー定義".to_string()));

        let file_item = ctx.db.items("name:main.rs").unwrap()[0].clone();
        items_ui.show(false, false, &[file_item], None, None);
        pump(Duration::from_millis(20));
        assert_eq!(prop_badges(), None);

        let type_stack = vec![
            virtual_type_item(&TagType::from("project")),
            virtual_type_item(&TagType::from("status")),
        ];
        items_ui.show(false, false, &type_stack, None, None);
        pump(Duration::from_millis(20));
        assert_eq!(prop_badges(), None);
    }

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
        let filter_heading =
            named_widget(&side.inspector, "side-filter-heading")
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
                        && c.propagation_phase()
                            == gtk::PropagationPhase::Capture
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
    fn right_pane_type_mode_reuses_filtered_results_and_paginates_over_twenty()
    {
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

    struct Yes;
    impl ttfm::edit::confirm::ConfirmPrompt for Yes {
        fn ask_confirmation(
            &mut self,
            _: &ttfm::edit::confirm::ConfirmSummary,
        ) -> anyhow::Result<bool> {
            Ok(true)
        }
        fn ask_replace_resolution(
            &mut self,
            _: &ItemId,
            _: &TagType,
            c: &[ttfm::types::Label],
        ) -> anyhow::Result<ttfm::edit::confirm::ReplaceChoice> {
            Ok(ttfm::edit::confirm::ReplaceChoice {
                label: c[0].clone(),
                for_all: true,
            })
        }
        fn ask_conflict_resolution(
            &mut self,
            _: &ItemId,
            _: &std::path::Path,
            _: ttfm::edit::confirm::TargetConflict,
        ) -> anyhow::Result<ttfm::edit::confirm::ConflictChoice> {
            Ok(ttfm::edit::confirm::ConflictChoice::Skip)
        }
        fn ask_hardlink_resolution(
            &mut self,
            _: &ItemId,
            _: &[ttfm::edit::FsMove],
        ) -> anyhow::Result<ttfm::edit::confirm::HardlinkChoice> {
            Ok(ttfm::edit::confirm::HardlinkChoice::All)
        }
        fn ask_mkdir_confirmation(
            &mut self,
            _: &std::path::Path,
        ) -> anyhow::Result<bool> {
            Ok(true)
        }
    }

    fn run_trash_drag_feedback_and_library_deletion() {
        use ttfm::edit::QueryType;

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
            Payload::Tag(
                parse_tag("project:selector").unwrap(),
                Origin::Library,
            ),
            Payload::Type(TagType::from("project"), Origin::Library),
            Payload::StagedItems(1, vec![ItemId::Stored(1)]),
            Payload::Tag(parse_tag("status:todo").unwrap(), Origin::Inspector),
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
            Payload::Tag(parse_tag("path:/tmp/a").unwrap(), Origin::Inspector),
            Payload::Query("status:todo".into()),
            Payload::Favorite(0),
        ];
        for payload in blocked {
            set_active_drag(Some(payload.clone()));
            assert!(
                trash_btn.has_css_class("trash-drop-forbidden"),
                "{payload:?}"
            );
            assert!(
                !trash_btn.has_css_class("trash-drop-ready"),
                "{payload:?}"
            );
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
            .user_tag_page(
                &TagFilter::parse("deltag:alpha"),
                TagCursor::default(),
            )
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
    fn delete_preview_mode_shows_top_bar_locks_right_pane_and_cancels_outside()
    {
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
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(card_labels.iter().any(|l| l == "開く (Enter)"));
        assert!(card_labels.iter().any(|l| l == "閉じる (Esc)"));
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
        assert!(blocked_by_delete_preview(&Msg::DeleteSelected, true));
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

    struct TempCss {
        provider: gtk::CssProvider,
    }

    impl TempCss {
        fn load() -> Self {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(MOCK_CSS);
            if let Some(display) = gdk::Display::default() {
                gtk::style_context_add_provider_for_display(
                    &display,
                    &provider,
                    gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            }
            Self { provider }
        }
    }

    impl Drop for TempCss {
        fn drop(&mut self) {
            if let Some(display) = gdk::Display::default() {
                gtk::style_context_remove_provider_for_display(
                    &display,
                    &self.provider,
                );
            }
        }
    }

    fn run_trash_checkboxes_and_unified_preview() {
        let _css = TempCss::load();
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

        // Normal mode: checkboxes exist in grid overlay top-left, hidden.
        let grid_widget = named_widget(&items.root, "items-grid-view");
        let checkboxes = trash_checkbox_widgets(&grid_widget);
        assert_eq!(checkboxes.len(), 2);
        for cb in &checkboxes {
            assert!(!cb.is_visible());
            assert!(cb.can_target());
            assert_eq!(cb.halign(), gtk::Align::Start);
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
        assert!(
            named_widget(&icon_box, "delete-preview-icon-items").is_visible()
        );
        assert!(
            !named_widget(&icon_box, "delete-preview-icon-tags").is_visible()
        );
        assert!(
            !named_widget(&icon_box, "delete-preview-icon-types").is_visible()
        );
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
            assert!(
                (cx - card_rect.x()).abs() <= 1.5,
                "checkbox center x={cx} vs card left={}",
                card_rect.x()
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
        assert!(
            named_widget(&icon_box, "delete-preview-icon-tags").is_visible()
        );
        assert!(
            !named_widget(&icon_box, "delete-preview-icon-items").is_visible()
        );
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
        assert!(
            named_widget(&icon_box, "delete-preview-icon-types").is_visible()
        );
        assert!(
            !named_widget(&icon_box, "delete-preview-icon-tags").is_visible()
        );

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
                &mut Yes,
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
            parse_tag("project:very_long_name_that_used_to_stretch_grid")
                .unwrap();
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
                    .compute_point(
                        &side.inspector,
                        &gtk::graphene::Point::zero(),
                    )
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
        let type_idx =
            order.iter().position(|n| n == "side-type-toggle").unwrap();
        let mode_idx =
            order.iter().position(|n| n == "side-click-mode").unwrap();
        let func_idx =
            order.iter().position(|n| n == "side-func-mode").unwrap();
        let clear_idx =
            order.iter().position(|n| n == "side-clear-button").unwrap();
        assert_eq!(mode_idx, type_idx + 1);
        assert_eq!(func_idx, mode_idx + 1);
        assert_eq!(clear_idx, func_idx + 1);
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
                Msg::AppendQueryOrTags(t) if t == &[tag_c.clone()]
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
                Msg::RemoveQueryOrTag(t) if *t == tag_c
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
                Msg::ReplaceQueryTags(t) if t == &[tag_d.clone()]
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
                Msg::AppendQueryTags(t) if t == &[tag_a.clone()]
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
                Msg::ReplaceQueryTags(t) if *t == expected_range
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

    fn attached_wrap_counts(frame: &gtk::Widget) -> (usize, usize) {
        let exp = named_widget(frame, "selected-tags-expander")
            .downcast::<gtk::Expander>()
            .unwrap();
        let wrap = exp.child().unwrap();
        let mut total = 0usize;
        let mut visible = 0usize;
        let mut cur = wrap.first_child();
        while let Some(child) = cur {
            total += 1;
            if child.is_visible() {
                visible += 1;
            }
            cur = child.next_sibling();
        }
        (total, visible)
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
        let expected_lbl =
            format!("全て表示 (残り {} 件)", total - vis_collapsed);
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
}

#[cfg(test)]
mod focus_card_preview_integration {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::fs;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;
    use relm4::gtk::{gdk, glib};
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    use crate::app::{
        blocked_by_delete_preview, copy_image_to_clipboard, focus_key_action,
        KeyAction, Msg,
    };
    use crate::model::db::Db;
    use crate::model::preview::{
        fit_image_scale, step_focus_id, FocusNav, FocusPreviewMode,
        PreviewKind, TEXT_INITIAL_BYTES,
    };
    use crate::model::tags::item_path;
    use crate::model::ui_prefs::{
        focus_preview_enabled_in, UiPrefsStore, UI_PREFS_FILE,
    };
    use crate::test_support::TempHome;
    use crate::ui::items::Items;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    fn listen(rx: relm4::Receiver<Msg>) -> Rc<RefCell<Vec<Msg>>> {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                sink.borrow_mut().push(msg);
            }
        });
        seen
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut out = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(node) = stack.pop() {
            out.push(node.clone());
            let mut child = node.first_child();
            while let Some(next) = child {
                stack.push(next.clone());
                child = next.next_sibling();
            }
        }
        out
    }

    fn named(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
        descendants(root.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == name)
            .unwrap_or_else(|| panic!("widget {name} must exist"))
    }

    fn find_named(root: &impl IsA<gtk::Widget>, name: &str) -> bool {
        descendants(root.upcast_ref())
            .into_iter()
            .any(|w| w.widget_name() == name)
    }

    fn mode_button_names(card: &gtk::Widget) -> Vec<String> {
        let box_w = named(card, "focus-preview-modes");
        let mut names = Vec::new();
        let mut cur = box_w.first_child();
        while let Some(child) = cur {
            if let Ok(b) = child.clone().downcast::<gtk::Button>() {
                names.push(b.widget_name().to_string());
            }
            cur = child.next_sibling();
        }
        names
    }

    fn file_item(id: i64, dir: &str, name: &str, is_dir: bool) -> Item {
        let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Parentdir, dir), Origin::Builtin);
        item.tags
            .push(TypedTag::new(SType::Name, name), Origin::Builtin);
        if is_dir {
            item.tags
                .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        }
        item
    }

    fn setup_items() -> (Items, gtk::Overlay, Rc<RefCell<Vec<Msg>>>, Rc<Db>) {
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db: db.clone(),
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        (items, overlay, listen(rx), db)
    }

    #[test]
    fn focus_card_image_and_large_viewer_zoom_end_to_end() {
        crate::on_gtk_thread(|| {
            let (items, overlay, seen, db) = setup_items();
            let _win = crate::test_window(960, 700, &overlay);
            let cat = db.items("name:cat.png").unwrap()[0].clone();
            let sea = db.items("name:sea.jpg").unwrap()[0].clone();
            let cat_path = item_path(&cat).unwrap();

            items.show(false, false, &[cat.clone()], Some(false), None);
            let card = descendants(items.root.upcast_ref())
                .into_iter()
                .find(|w| w.has_css_class("focus-card"))
                .expect("focus card must exist");
            assert!(card.has_css_class("focus-card-medium"));
            assert_eq!(card.size_request(), (560, 440));
            assert_eq!(mode_button_names(&card), vec!["focus-mode-large"]);
            assert!(find_named(&card, "focus-close-btn"));

            let pic = descendants(&card)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Picture>().ok())
                .expect("medium picture");
            assert_eq!(pic.content_fit(), gtk::ContentFit::ScaleDown);
            let frame = descendants(&card)
                .into_iter()
                .find(|w| w.has_css_class("focus-preview-frame"))
                .expect("medium image frame");
            let ctrls = frame.observe_controllers();
            assert!((0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .any(|c| c.is::<gtk::DragSource>()));
            assert!(!find_named(&card, "focus-fallback-icon"));

            let mut modes = BTreeMap::new();
            modes.insert(
                PreviewKind::Image.key().to_string(),
                FocusPreviewMode::Large,
            );
            items.set_focus_preview_modes(&modes);
            items.show(false, false, &[cat.clone()], Some(false), None);
            assert!(card.has_css_class("focus-card-large"));
            assert!(card.has_css_class("focus-card-viewer"));
            assert!(find_named(&card, "focus-image-canvas"));
            assert!(!descendants(&card)
                .into_iter()
                .any(|w| w.is::<gtk::Picture>()));

            assert_eq!(mode_button_names(&card), vec!["focus-mode-medium"]);
            let top_bar = named(&card, "focus-viewer-bar");
            let hud_actions = named(&card, "focus-hud-actions");
            assert!(!top_bar.has_css_class("focus-hud-hidden"));
            assert!(!hud_actions.has_css_class("focus-hud-hidden"));

            let lbl = named(&card, "focus-image-zoom-label")
                .downcast::<gtk::Label>()
                .unwrap();
            assert_eq!(lbl.text(), "自動");
            named(&card, "focus-image-zoom-fit")
                .downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            assert_eq!(lbl.text(), "フィット");
            assert!(fit_image_scale(128.0, 96.0, 960.0, 700.0, true) > 1.0);
            named(&card, "focus-image-zoom-100")
                .downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            assert_eq!(lbl.text(), "100%");
            let zoom_in = named(&card, "focus-image-zoom-in")
                .downcast::<gtk::Button>()
                .unwrap();
            zoom_in.emit_clicked();
            assert_eq!(lbl.text(), "125%");
            for _ in 0..30 {
                zoom_in.emit_clicked();
            }
            assert_eq!(lbl.text(), "6400%");

            items.show(false, false, &[sea], Some(false), None);
            assert!(find_named(&card, "focus-image-canvas"));

            let mut disabled = BTreeMap::new();
            disabled.insert(PreviewKind::Image.key().to_string(), false);
            items.set_focus_preview_enabled(&disabled);
            items.show(false, false, &[cat.clone()], Some(false), None);
            assert!(find_named(&card, "focus-fallback-icon"));
            assert!(!find_named(&card, "focus-preview-modes"));

            items.set_focus_preview_enabled(&BTreeMap::new());
            items.show(false, false, &[cat], Some(false), None);
            named(&card, "focus-mode-medium")
                .downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            named(&card, "focus-close-btn")
                .downcast::<gtk::Button>()
                .unwrap()
                .emit_clicked();
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| {
                matches!(
                    m,
                    Msg::SetFocusPreviewMode(
                        PreviewKind::Image,
                        FocusPreviewMode::Medium
                    )
                )
            }));
            assert!(msgs.iter().any(|m| matches!(m, Msg::ClickBackground)));

            let display = gtk::prelude::WidgetExt::display(&items.root);
            copy_image_to_clipboard(&display, &cat_path).unwrap();
            let content =
                display.clipboard().content().expect("clipboard image");
            let formats = content.formats();
            assert!(formats.contains_type(gdk::Texture::static_type()));
            assert!(formats.contains_type(gdk::FileList::static_type()));
        });
    }

    #[test]
    fn focus_card_text_note_directory_and_fallback_end_to_end() {
        crate::on_gtk_thread(|| {
            let (items, overlay, _seen, db) = setup_items();
            let _win = crate::test_window(960, 700, &overlay);
            let readme = db.items("name:README.md").unwrap()[0].clone();
            items.show(false, false, &[readme], Some(false), None);

            let card = descendants(items.root.upcast_ref())
                .into_iter()
                .find(|w| w.has_css_class("focus-card"))
                .expect("focus card");
            let tv = named(&card, "focus-preview-text")
                .downcast::<gtk::TextView>()
                .unwrap();
            assert!(!tv.is_editable());
            assert!(tv.is_monospace());
            let buf = tv.buffer();
            let text = buf
                .text(&buf.start_iter(), &buf.end_iter(), false)
                .to_string();
            assert!(text.contains("TTFM Selector"));

            let mut note =
                Item::new_empty(ItemId::Stored(9001), ItemKind::Note);
            note.tags
                .push(TypedTag::new(SType::Name, "memo"), Origin::Builtin);
            note.tags.push(
                TypedTag::new(SType::Content, "ライン1\nライン2"),
                Origin::User,
            );
            items.show(false, false, &[note], Some(false), None);
            let note_tv = named(&card, "focus-preview-text")
                .downcast::<gtk::TextView>()
                .unwrap();
            let nbuf = note_tv.buffer();
            let ntext = nbuf
                .text(&nbuf.start_iter(), &nbuf.end_iter(), false)
                .to_string();
            assert!(ntext.contains("ライン1"));
            assert!(ntext.contains("ライン2"));

            let temp = TempHome::new("preview-large-text-and-dir");
            let big_path = temp.join("big.txt");
            let mut big = String::new();
            for line_no in 1..=2500 {
                big.push_str(&format!("line {line_no:04}: payload\n"));
            }
            assert!(big.len() > TEXT_INITIAL_BYTES);
            fs::write(&big_path, &big).unwrap();

            let mut modes = BTreeMap::new();
            modes.insert(
                PreviewKind::Text.key().to_string(),
                FocusPreviewMode::Large,
            );
            items.set_focus_preview_modes(&modes);
            let dir_str = temp.to_string_lossy().to_string();
            let big_item = file_item(9002, &dir_str, "big.txt", false);
            items.show(false, false, &[big_item], Some(false), None);

            assert!(find_named(&card, "focus-text-gutter"));
            let wrap = named(&card, "focus-text-wrap")
                .downcast::<gtk::ToggleButton>()
                .unwrap();
            let large_tv = named(&card, "focus-preview-text")
                .downcast::<gtk::TextView>()
                .unwrap();
            assert_eq!(large_tv.wrap_mode(), gtk::WrapMode::WordChar);
            wrap.set_active(false);
            assert_eq!(large_tv.wrap_mode(), gtk::WrapMode::None);

            let before_len = large_tv.buffer().char_count();
            let more = named(&card, "focus-text-load-more")
                .downcast::<gtk::Button>()
                .unwrap();
            assert!(more.is_visible());
            more.emit_clicked();
            assert!(large_tv.buffer().char_count() > before_len);
            assert!(!more.is_visible());

            fs::create_dir_all(temp.join("sub_folder")).unwrap();
            fs::write(temp.join("alpha.txt"), "hi").unwrap();
            let dir_named = file_item(
                9003,
                &temp.parent().unwrap().to_string_lossy(),
                &temp.file_name().unwrap().to_string_lossy(),
                true,
            );
            items.show(false, false, &[dir_named], Some(false), None);
            let dir_box = named(&card, "focus-preview-dir");
            let mut labels = Vec::new();
            let mut row = dir_box.first_child();
            while let Some(r) = row {
                for w in descendants(&r) {
                    if let Ok(lbl) = w.downcast::<gtk::Label>() {
                        labels.push(lbl.text().to_string());
                    }
                }
                row = r.next_sibling();
            }
            let sub_pos =
                labels.iter().position(|t| t == "sub_folder").unwrap();
            let alpha_pos =
                labels.iter().position(|t| t == "alpha.txt").unwrap();
            assert!(sub_pos < alpha_pos);

            fs::write(temp.join("bin.dat"), [0u8, 159, 146, 150]).unwrap();
            let bin_item = file_item(9004, &dir_str, "bin.dat", false);
            items.show(false, false, &[bin_item], Some(false), None);
            assert!(!find_named(&card, "focus-preview-text"));
            assert!(find_named(&card, "focus-fallback-icon"));
        });
    }

    #[test]
    fn focus_preview_persistence_and_prev_next_navigation() {
        let dir = TempHome::new("focus-preview-prefs");
        let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        store
            .set_focus_preview_mode(PreviewKind::Image, FocusPreviewMode::Large)
            .unwrap();
        store
            .set_focus_preview_mode(PreviewKind::Text, FocusPreviewMode::Medium)
            .unwrap();
        let mut enabled = BTreeMap::new();
        enabled.insert(PreviewKind::Directory.key().to_string(), false);
        store.set_focus_preview_enabled(enabled).unwrap();

        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            reloaded.data.focus_preview_mode(PreviewKind::Image),
            FocusPreviewMode::Large
        );
        assert_eq!(
            reloaded.data.focus_preview_mode(PreviewKind::Text),
            FocusPreviewMode::Medium
        );
        assert!(focus_preview_enabled_in(
            &reloaded.data.focus_preview_enabled,
            PreviewKind::Image
        ));
        assert!(!focus_preview_enabled_in(
            &reloaded.data.focus_preview_enabled,
            PreviewKind::Directory
        ));

        fs::write(
            dir.join(UI_PREFS_FILE),
            "[focus_preview_modes]\nimage = \"icon\"\n",
        )
        .unwrap();
        let legacy = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            legacy.data.focus_preview_mode(PreviewKind::Image),
            FocusPreviewMode::Medium
        );

        let a = file_item(10, "/tmp", "a.txt", false);
        let b = file_item(20, "/tmp", "b.txt", false);
        let c = file_item(30, "/tmp", "c.txt", false);
        let list = vec![a.clone(), b.clone(), c.clone()];
        assert_eq!(
            step_focus_id(&list, std::slice::from_ref(&a), -1, false),
            Some(ItemId::Stored(30))
        );
        assert_eq!(
            step_focus_id(&list, std::slice::from_ref(&c), 1, false),
            Some(ItemId::Stored(10))
        );
        assert_eq!(
            step_focus_id(&list, std::slice::from_ref(&a), -1, true),
            None
        );
        assert_eq!(
            step_focus_id(&list, std::slice::from_ref(&c), 1, true),
            None
        );

        let none = gdk::ModifierType::empty();
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        assert!(matches!(
            focus_key_action(gdk::Key::Left, none, true, false, false, false),
            Some(KeyAction::Emit(Msg::StepFocus(-1)))
        ));
        assert!(matches!(
            focus_key_action(gdk::Key::Right, none, true, false, false, false),
            Some(KeyAction::Emit(Msg::StepFocus(1)))
        ));
        assert!(focus_key_action(
            gdk::Key::Left,
            none,
            false,
            false,
            false,
            false
        )
        .is_none());
        assert!(
            focus_key_action(gdk::Key::c, ctrl, true, true, false, false)
                .is_none()
        );
        assert!(!blocked_by_delete_preview(
            &Msg::SetFocusPreviewMode(
                PreviewKind::Image,
                FocusPreviewMode::Large
            ),
            true
        ));
        assert!(!blocked_by_delete_preview(&Msg::StepFocus(1), true));

        crate::on_gtk_thread(|| {
            let (items, overlay, seen, db) = setup_items();
            let _win = crate::test_window(800, 600, &overlay);
            let cat = db.items("name:cat.png").unwrap()[0].clone();
            items.set_focus_nav(Some(FocusNav {
                index: 59,
                total: 60,
                has_more: true,
            }));
            items.show(
                false,
                false,
                std::slice::from_ref(&cat),
                Some(false),
                None,
            );

            let prev = named(&items.root, "focus-nav-prev")
                .downcast::<gtk::Button>()
                .unwrap();
            let next = named(&items.root, "focus-nav-next")
                .downcast::<gtk::Button>()
                .unwrap();
            let pos_text = || {
                named(&items.root, "focus-nav-pos")
                    .downcast::<gtk::Label>()
                    .unwrap()
                    .text()
                    .to_string()
            };
            let card = descendants(items.root.upcast_ref())
                .into_iter()
                .find(|w| w.has_css_class("focus-card"))
                .expect("focus card");
            assert!(prev.has_css_class("focus-nav-side"));
            assert!(next.has_css_class("focus-nav-side"));
            assert!(!find_named(&card, "focus-nav-prev"));
            assert!(!find_named(&card, "focus-nav-next"));
            assert!(prev.is_sensitive());
            assert!(next.is_sensitive());
            assert_eq!(pos_text(), "60 / 60+");

            items.set_focus_nav(Some(FocusNav {
                index: 0,
                total: 60,
                has_more: true,
            }));
            items.show(
                false,
                false,
                std::slice::from_ref(&cat),
                Some(false),
                None,
            );
            assert!(!prev.is_sensitive());
            assert!(next.is_sensitive());
            assert_eq!(pos_text(), "1 / 60+");

            items.set_focus_nav(Some(FocusNav {
                index: 0,
                total: 3,
                has_more: false,
            }));
            items.show(false, false, &[cat], Some(false), None);
            assert!(prev.is_sensitive());
            assert!(next.is_sensitive());
            assert_eq!(pos_text(), "1 / 3");

            prev.emit_clicked();
            next.emit_clicked();
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(m, Msg::StepFocus(-1))));
            assert!(msgs.iter().any(|m| matches!(m, Msg::StepFocus(1))));
            assert!(!msgs.iter().any(|m| matches!(m, Msg::ClickBackground)));

            assert_eq!(prev.valign(), gtk::Align::Fill);
            assert_eq!(next.valign(), gtk::Align::Fill);
            assert_eq!(prev.margin_top(), 64);
            assert_eq!(prev.margin_bottom(), 64);
            assert_eq!(prev.margin_start(), 0);
            assert_eq!(next.margin_end(), 0);

            let dimmer = descendants(overlay.upcast_ref())
                .into_iter()
                .find(|w| w.has_css_class("focus-dimmer"))
                .expect("focus dimmer");
            let emit_scroll = |w: &gtk::Widget, dy: f64| {
                let c = w.observe_controllers();
                let sc = (0..c.n_items())
                    .filter_map(|i| c.item(i))
                    .find_map(|x| {
                        x.downcast::<gtk::EventControllerScroll>().ok()
                    })
                    .expect("scroll controller");
                sc.emit_by_name::<bool>("scroll", &[&0.0_f64, &dy])
            };
            assert!(emit_scroll(&dimmer, 1.0));
            assert!(emit_scroll(&dimmer, -1.0));
            let wheel_msgs = drain(&seen);
            assert!(wheel_msgs.iter().any(|m| matches!(m, Msg::StepFocus(1))));
            assert!(wheel_msgs.iter().any(|m| matches!(m, Msg::StepFocus(-1))));
            assert!(emit_scroll(&card, 1.0));
            assert!(drain(&seen).is_empty());
        });
    }

    #[test]
    fn focus_card_large_sample_images_and_text_highlight_font_prefs() {
        crate::on_gtk_thread(|| {
            let (items, overlay, seen, db) = setup_items();
            let _win = crate::test_window(960, 700, &overlay);
            let mut modes = BTreeMap::new();
            modes.insert(
                PreviewKind::Image.key().to_string(),
                FocusPreviewMode::Large,
            );
            modes.insert(
                PreviewKind::Text.key().to_string(),
                FocusPreviewMode::Large,
            );
            items.set_focus_preview_modes(&modes);

            let pano = db.items("name:panorama.jpg").unwrap()[0].clone();
            let tower = db.items("name:tower.jpg").unwrap()[0].clone();
            items.show(false, false, &[pano], Some(false), None);
            let card = descendants(items.root.upcast_ref())
                .into_iter()
                .find(|w| w.has_css_class("focus-card"))
                .expect("focus card");
            assert!(find_named(&card, "focus-image-canvas"));
            assert!(fit_image_scale(4000.0, 1200.0, 960.0, 700.0, false) < 1.0);

            items.show(false, false, &[tower], Some(false), None);
            assert!(find_named(&card, "focus-image-canvas"));
            assert!(fit_image_scale(1200.0, 4000.0, 960.0, 700.0, false) < 1.0);

            let rs = db.items("name:main.rs").unwrap()[0].clone();
            items.show(false, false, &[rs], Some(false), None);
            let tv = named(&card, "focus-preview-text")
                .downcast::<gtk::TextView>()
                .unwrap();
            assert!(tv.buffer().tag_table().size() > 1);

            let inc = named(&card, "focus-text-font-inc")
                .downcast::<gtk::Button>()
                .unwrap();
            let reset = named(&card, "focus-text-font-reset")
                .downcast::<gtk::Button>()
                .unwrap();
            inc.emit_clicked();
            inc.emit_clicked();
            assert_eq!(reset.label().as_deref(), Some("15px"));
            let msgs = drain(&seen);
            assert!(msgs
                .iter()
                .any(|m| matches!(m, Msg::SetFocusTextFontSize(15))));

            let toml = db.items("name:Cargo.toml").unwrap()[0].clone();
            items.set_focus_text_font_size(15);
            items.show(false, false, &[toml], Some(false), None);
            let toml_tv = named(&card, "focus-preview-text")
                .downcast::<gtk::TextView>()
                .unwrap();
            assert!(toml_tv.buffer().tag_table().size() > 1);
            let reloaded_reset = named(&card, "focus-text-font-reset")
                .downcast::<gtk::Button>()
                .unwrap();
            assert_eq!(reloaded_reset.label().as_deref(), Some("15px"));

            let dir = TempHome::new("focus-text-font-prefs-e2e");
            let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
            prefs.set_focus_text_font_size(15).unwrap();
            let loaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
            assert_eq!(loaded.data.focus_text_font_size, 15);
        });
    }
}

#[cfg(test)]
mod click_mode_and_func_integration {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    use ttfm::TagType;

    use crate::app::Msg;
    use crate::assert_replace_mode_icon;
    use crate::model::db::Db;
    use crate::model::query::{
        analyze_query_chips, apply_func_to_block, blocks, join_diff, join_nest,
        remove_and_tag, remove_diff_tag, remove_diff_type, remove_func_tag,
        remove_func_type, remove_nest_type, remove_or_tag, ChipQueryRole,
        QueryBar, QueryFunc, STAR_QUERY,
    };
    use crate::model::tags::parse_tag;
    use crate::model::ui_prefs::{ClickMode, ClickModePrefs, UiPrefsStore};
    use crate::test_support::TempHome;
    use crate::ui::bar::Bar;
    use crate::ui::dnd::{can_accept_drop, Payload, Zone};
    use crate::ui::overlay::Panel;
    use crate::ui::side::{ClickMods, Side, SideTab};
    use crate::ui::Ctx;

    fn pump(duration: Duration) {
        let main = glib::MainContext::default();
        let deadline = std::time::Instant::now() + duration;
        while std::time::Instant::now() < deadline {
            while main.iteration(false) {}
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    async fn collect(rx: relm4::Receiver<Msg>, seen: Rc<RefCell<Vec<Msg>>>) {
        while let Some(msg) = rx.recv().await {
            seen.borrow_mut().push(msg);
        }
    }

    fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        seen.take()
    }

    fn named(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
        let mut stack = vec![root.upcast_ref::<gtk::Widget>().clone()];
        while let Some(w) = stack.pop() {
            if w.widget_name() == name {
                return w;
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                stack.push(c);
            }
        }
        panic!("widget {name} not found");
    }

    fn find_chip_by_label(
        root: &impl IsA<gtk::Widget>,
        text: &str,
    ) -> gtk::Widget {
        let mut stack = vec![root.upcast_ref::<gtk::Widget>().clone()];
        while let Some(w) = stack.pop() {
            let is_chip = w.has_css_class("tag-chip")
                || w.has_css_class("tag-chip-selected");
            let matches_label = w.tooltip_text().as_deref() == Some(text)
                || w.downcast_ref::<gtk::Label>()
                    .is_some_and(|l| l.label() == text)
                || w.downcast_ref::<gtk::Button>()
                    .and_then(|b| b.label())
                    .is_some_and(|l| l == text);
            if is_chip && matches_label {
                return w;
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                stack.push(c);
            }
        }
        panic!("chip {text} not found");
    }

    #[test]
    fn click_mode_prefs_persist_and_reload() {
        let dir = TempHome::new("click-mode-prefs-e2e");
        let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(
            store.data.click_mode,
            ClickModePrefs {
                cycle: vec![ClickMode::Replace, ClickMode::Or, ClickMode::And],
                ctrl: ClickMode::Or,
                alt: ClickMode::And,
            }
        );

        let custom = ClickModePrefs {
            cycle: vec![ClickMode::Replace, ClickMode::Diff, ClickMode::Nest],
            ctrl: ClickMode::Diff,
            alt: ClickMode::Nest,
        };
        store.set_click_mode(custom.clone()).unwrap();

        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded.data.click_mode, custom);
    }

    #[test]
    fn right_pane_click_modes_diff_and_nest_work_end_to_end() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

            let side = Side::new(&ctx);
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.apply_click_mode_prefs(ClickModePrefs {
                cycle: vec![
                    ClickMode::Replace,
                    ClickMode::Diff,
                    ClickMode::Nest,
                ],
                ctrl: ClickMode::Diff,
                alt: ClickMode::Nest,
            });
            side.show_inspector(0, Vec::new(), 1);
            pump(Duration::from_millis(30));

            let mode_btn = named(&side.inspector, "side-click-mode")
                .downcast::<gtk::Button>()
                .unwrap();
            assert_replace_mode_icon(&mode_btn);

            let tag = parse_tag("status:todo").unwrap();
            side.simulate_tag_click_mods(
                &tag,
                ClickMods {
                    ctrl: true,
                    ..Default::default()
                },
            );
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::AppendQueryDiffTags(t) if t == &[tag.clone()]
            )));

            mode_btn.emit_clicked();
            assert_eq!(mode_btn.label().as_deref(), Some("-"));
            mode_btn.emit_clicked();
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);

            let proj = TagType::from("project");
            drain(&seen);
            side.simulate_type_click_mods(&proj, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::PrependQueryNestTypes(t) if t == &[proj.clone()]
            )));

            assert_eq!(join_diff("project:", "status:"), "project: -: status:");
            assert_eq!(
                join_diff("project:", "status:todo"),
                "project: - status:todo"
            );
            assert_eq!(
                join_nest("sum(size:)", "project:"),
                "project: &: sum(size:)"
            );
            assert_eq!(
                join_nest("project: &: sum(size:)", "extension:"),
                "project: &: extension: &: sum(size:)"
            );
        });
    }

    #[test]
    fn type_mode_auto_syncs_and_resets_on_manual_turn_off() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            let (tx, _rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let side = Side::new(&ctx);
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.apply_click_mode_prefs(ClickModePrefs {
                cycle: vec![ClickMode::Replace, ClickMode::Nest],
                ctrl: ClickMode::Or,
                alt: ClickMode::Nest,
            });
            side.show_inspector(0, Vec::new(), 1);
            pump(Duration::from_millis(20));

            let type_toggle = named(&side.inspector, "side-type-toggle")
                .downcast::<gtk::ToggleButton>()
                .unwrap();
            let mode_btn = named(&side.inspector, "side-click-mode")
                .downcast::<gtk::Button>()
                .unwrap();
            let func_btn = named(&side.inspector, "side-func-mode")
                .downcast::<gtk::Button>()
                .unwrap();

            assert_eq!(side.tab(), SideTab::Tags);
            mode_btn.emit_clicked();
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);
            assert!(type_toggle.is_active());

            mode_btn.emit_clicked();
            assert_replace_mode_icon(&mode_btn);
            assert_eq!(side.tab(), SideTab::Tags);

            mode_btn.emit_clicked();
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));
            assert_eq!(side.tab(), SideTab::Types);
            type_toggle.set_active(false);
            assert_eq!(side.tab(), SideTab::Tags);
            assert_replace_mode_icon(&mode_btn);

            // Id -> n (count) -> sum (auto Types) -> avg -> ... -> Id (restores)
            func_btn.emit_clicked();
            assert_eq!(func_btn.label().as_deref(), Some("n"));
            assert_eq!(side.tab(), SideTab::Tags);
            func_btn.emit_clicked();
            assert_eq!(func_btn.label().as_deref(), Some("Σ"));
            assert_eq!(side.tab(), SideTab::Types);

            type_toggle.set_active(false);
            assert_eq!(side.tab(), SideTab::Tags);
            assert_eq!(func_btn.label().as_deref(), Some("id"));

            // Manual Types ON is remembered across sum -> id.
            type_toggle.set_active(true);
            assert_eq!(side.tab(), SideTab::Types);
            func_btn.emit_clicked();
            func_btn.emit_clicked();
            assert_eq!(func_btn.label().as_deref(), Some("Σ"));
            for _ in 0..6 {
                func_btn.emit_clicked();
            }
            assert_eq!(func_btn.label().as_deref(), Some("id"));
            assert_eq!(side.tab(), SideTab::Types);
        });
    }

    #[test]
    fn func_mode_oneshot_and_query_block_wrap_work() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

            let side = Side::new(&ctx);
            let _bar = Bar::new(&ctx);
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.show_inspector(0, Vec::new(), 1);
            pump(Duration::from_millis(30));

            let func_btn = named(&side.inspector, "side-func-mode")
                .downcast::<gtk::Button>()
                .unwrap();
            assert_eq!(func_btn.label().as_deref(), Some("id"));

            // Select Sum (index 2: Id -> count -> Σ)
            func_btn.emit_clicked();
            func_btn.emit_clicked();
            assert_eq!(func_btn.label().as_deref(), Some("Σ"));
            assert_eq!(side.tab(), SideTab::Types);

            let size = TagType::from("size");
            drain(&seen);
            side.simulate_type_click_mods(&size, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::ApplyFuncQuery {
                    mode: ClickMode::Replace,
                    operands
                } if operands == &["sum(size:)".to_string()]
            )));
            // Oneshot resets back to Id and restores manual Tags tab.
            assert_eq!(func_btn.label().as_deref(), Some("id"));
            assert_eq!(side.tab(), SideTab::Tags);

            assert!(can_accept_drop(
                &Payload::Func(QueryFunc::Avg),
                &Zone::QueryBlock(0),
                false
            ));
            assert!(!can_accept_drop(
                &Payload::Func(QueryFunc::Avg),
                &Zone::Query,
                false
            ));
            assert_eq!(
                apply_func_to_block(&blocks("(A:B | A:C)"), 0, QueryFunc::Avg)
                    .as_deref(),
                Some("avg(A:B | A:C)")
            );
            assert_eq!(
                apply_func_to_block(&blocks("sum(A:B)"), 0, QueryFunc::Avg)
                    .as_deref(),
                Some("avg(sum(A:B))")
            );
        });
    }

    #[test]
    fn click_deselect_works_for_and_diff_and_nest() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

            let side = Side::new(&ctx);
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.apply_click_mode_prefs(ClickModePrefs {
                cycle: vec![
                    ClickMode::Replace,
                    ClickMode::And,
                    ClickMode::Diff,
                    ClickMode::Nest,
                ],
                ctrl: ClickMode::Or,
                alt: ClickMode::And,
            });
            side.show_inspector(0, Vec::new(), 1);
            pump(Duration::from_millis(20));

            let todo = parse_tag("status:todo").unwrap();
            let done = parse_tag("status:done").unwrap();
            let proj = TagType::from("project");
            let ext = TagType::from("extension");
            let status_ty = TagType::from("status");

            // Nest role visual and click deselect
            let nest_query = "project: &: extension: &: sum(size:)";
            let nest_states = analyze_query_chips(nest_query);
            assert_eq!(nest_states.type_role(&proj), Some(ChipQueryRole::Nest));
            assert_eq!(nest_states.type_role(&ext), Some(ChipQueryRole::Nest));
            side.show_types_tab();
            side.show_inspector(0, Vec::new(), 1);
            side.sync_query_chips(&nest_states);
            let proj_chip = find_chip_by_label(&side.inspector, "project:");
            assert!(proj_chip.has_css_class("tag-chip-query-nest"));

            let mode_btn = named(&side.inspector, "side-click-mode")
                .downcast::<gtk::Button>()
                .unwrap();
            // Replace -> And -> Diff -> Nest
            mode_btn.emit_clicked();
            mode_btn.emit_clicked();
            mode_btn.emit_clicked();
            assert_eq!(mode_btn.label().as_deref(), Some("&:"));

            drain(&seen);
            side.simulate_type_click_mods(&ext, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryNestType(t) if *t == ext
            )));
            assert_eq!(
                remove_nest_type(nest_query, &ext),
                "project: &: sum(size:)"
            );
            assert_eq!(
                remove_nest_type("project: &: status:todo", &proj),
                "status:todo"
            );

            // And mode click deselect (And role and sole Or role)
            side.show_tags_tab();
            assert_replace_mode_icon(&mode_btn);
            mode_btn.emit_clicked(); // Replace -> And
            assert_eq!(mode_btn.label().as_deref(), Some("&"));
            side.sync_query_chips(&analyze_query_chips(
                "status:todo & status:done",
            ));
            drain(&seen);
            side.simulate_tag_click_mods(&todo, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryAndTag(t) if *t == todo
            )));
            assert_eq!(
                remove_and_tag("status:todo & status:done", &todo),
                "status:done"
            );

            side.sync_query_chips(&analyze_query_chips("status:todo"));
            drain(&seen);
            side.simulate_tag_click_mods(&todo, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceQueryTags(t) if t.is_empty()
            )));
            assert_eq!(remove_or_tag("status:todo", &todo), STAR_QUERY);

            // Diff mode click deselect (Tag and Type)
            mode_btn.emit_clicked(); // And -> Diff
            assert_eq!(mode_btn.label().as_deref(), Some("-"));
            side.sync_query_chips(&analyze_query_chips(
                "status:todo - status:done",
            ));
            drain(&seen);
            side.simulate_tag_click_mods(&done, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryDiffTag(t) if *t == done
            )));
            assert_eq!(
                remove_diff_tag("status:todo - status:done", &done),
                "status:todo"
            );

            side.sync_query_chips(&analyze_query_chips("project: -: status:"));
            side.show_types_tab();
            drain(&seen);
            side.simulate_type_click_mods(&status_ty, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryDiffType(t) if *t == status_ty
            )));
            assert_eq!(
                remove_diff_type("project: -: status:", &status_ty),
                "project:"
            );
        });
    }

    #[test]
    fn func_chips_sync_query_highlights_and_click_deselect() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let ctx = Ctx {
                tx,
                db,
                panel: Panel::new(&overlay),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

            let side = Side::new(&ctx);
            overlay.set_child(Some(&side.inspector));
            let _win = crate::test_window(420, 620, &overlay);
            side.show_inspector(0, Vec::new(), 1);
            pump(Duration::from_millis(20));

            let func_btn = named(&side.inspector, "side-func-mode")
                .downcast::<gtk::Button>()
                .unwrap();
            let todo = parse_tag("status:todo").unwrap();
            let done = parse_tag("status:done").unwrap();
            let size = TagType::from("size");

            let mixed_q = "status:todo | count(status:done)";
            side.sync_query_chips(&analyze_query_chips(mixed_q));
            let todo_chip = find_chip_by_label(&side.inspector, "status:todo");
            let done_chip = find_chip_by_label(&side.inspector, "status:done");
            assert!(todo_chip.has_css_class("tag-chip-selected"));
            assert!(!done_chip.has_css_class("tag-chip-selected"));

            func_btn.emit_clicked(); // Id -> n (Count)
            assert_eq!(func_btn.label().as_deref(), Some("n"));
            let n_todo = find_chip_by_label(&side.inspector, "n(status:todo)");
            let n_done = find_chip_by_label(&side.inspector, "n(status:done)");
            assert!(!n_todo.has_css_class("tag-chip-selected"));
            assert!(n_done.has_css_class("tag-chip-selected"));

            drain(&seen);
            side.simulate_tag_click_mods(&done, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryFuncTag {
                    role: ChipQueryRole::Or,
                    func: QueryFunc::Count,
                    tag,
                } if *tag == done
            )));
            assert_eq!(func_btn.label().as_deref(), Some("id"));
            assert_eq!(
                remove_func_tag(
                    "status:todo | count(status:todo)",
                    ChipQueryRole::Or,
                    QueryFunc::Count,
                    &todo,
                ),
                "status:todo"
            );

            // Id click on same-name bare tag removes bare tag, not count(...)
            let both_q = "status:todo | count(status:todo)";
            side.sync_query_chips(&analyze_query_chips(both_q));
            drain(&seen);
            side.simulate_tag_click_mods(&todo, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryOrTag(t) if *t == todo
            )));
            assert_eq!(remove_or_tag(both_q, &todo), "count(status:todo)");

            // Func on Types: project: &: sum(size:) with Sum selected
            side.apply_finder_filter("size");
            side.show_types_tab();
            side.show_inspector(0, Vec::new(), 1);
            let sum_q = "project: &: sum(size:)";
            side.sync_query_chips(&analyze_query_chips(sum_q));
            func_btn.emit_clicked(); // -> Count
            func_btn.emit_clicked(); // -> Sum
            assert_eq!(func_btn.label().as_deref(), Some("Σ"));
            let sum_size = find_chip_by_label(&side.inspector, "Σ(size:)");
            assert!(sum_size.has_css_class("tag-chip-selected"));

            drain(&seen);
            side.simulate_type_click_mods(&size, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryFuncType {
                    role: ChipQueryRole::Or,
                    func: QueryFunc::Sum,
                    tag_type,
                } if *tag_type == size
            )));
            assert_eq!(
                remove_func_type(
                    sum_q,
                    ChipQueryRole::Or,
                    QueryFunc::Sum,
                    &size,
                ),
                "project:"
            );

            // Replace mode still deselects highlighted & chips (func & id)
            side.apply_finder_filter("");
            side.show_tags_tab();
            side.show_inspector(0, Vec::new(), 1);
            let mode_btn = named(&side.inspector, "side-click-mode")
                .downcast::<gtk::Button>()
                .unwrap();
            assert_replace_mode_icon(&mode_btn);
            let holiday = parse_tag("album:holiday").unwrap();
            let and_func_q = "project:selector & count(album:holiday)";
            side.sync_query_chips(&analyze_query_chips(and_func_q));
            func_btn.emit_clicked(); // -> Count
            drain(&seen);
            side.simulate_tag_click_mods(&holiday, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryFuncTag {
                    role: ChipQueryRole::And,
                    func: QueryFunc::Count,
                    tag,
                } if *tag == holiday
            )));
            assert_eq!(
                remove_func_tag(
                    and_func_q,
                    ChipQueryRole::And,
                    QueryFunc::Count,
                    &holiday,
                ),
                "project:selector"
            );

            side.sync_query_chips(&analyze_query_chips(
                "project:selector & status:todo",
            ));
            drain(&seen);
            side.simulate_tag_click_mods(&todo, ClickMods::default());
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::RemoveQueryAndTag(t) if *t == todo
            )));
        });
    }

    #[test]
    fn query_bar_func_block_uses_symbol_and_menus_show_full_names() {
        crate::on_gtk_thread(|| {
            let db = Rc::new(Db::with_samples().unwrap());
            let (tx, rx) = relm4::channel::<Msg>();
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let ctx = Ctx {
                tx,
                db,
                panel: panel.clone(),
            };
            let seen = Rc::new(RefCell::new(Vec::new()));
            glib::MainContext::default().spawn_local(collect(rx, seen.clone()));

            let bar = Bar::new(&ctx);
            overlay.set_child(Some(&bar.header));
            let _win = crate::test_window(640, 120, &overlay);

            let mut qbar = QueryBar::new(STAR_QUERY);
            assert!(qbar.submit("sum(size:)").unwrap());
            bar.show(&qbar, false);
            pump(Duration::from_millis(20));

            let mut stack = vec![bar.header.clone().upcast::<gtk::Widget>()];
            let mut func_root = None;
            while let Some(w) = stack.pop() {
                if w.has_css_class("func-chip") {
                    func_root = Some(w);
                    break;
                }
                let mut child = w.first_child();
                while let Some(c) = child {
                    child = c.next_sibling();
                    stack.push(c);
                }
            }
            let func_root = func_root.expect("func-chip must exist in bar");
            assert!(func_root
                .tooltip_text()
                .is_some_and(|t| t.contains("sum(")));
            let func_btn = func_root
                .first_child()
                .and_downcast::<gtk::Button>()
                .expect("func-chip part button");
            let func_lbl = func_btn
                .child()
                .and_downcast::<gtk::Label>()
                .expect("func-chip part label");
            assert_eq!(func_lbl.label(), "Σ(");

            func_btn.emit_clicked();
            assert!(panel.is_open());

            let mut buttons = Vec::new();
            let mut widget_buttons = Vec::new();
            let mut pstack = vec![overlay.clone().upcast::<gtk::Widget>()];
            while let Some(w) = pstack.pop() {
                if let Ok(btn) = w.clone().downcast::<gtk::Button>() {
                    if let Some(lbl) = btn.label() {
                        buttons.push((lbl.to_string(), btn.clone()));
                    } else {
                        widget_buttons.push(btn);
                    }
                }
                let mut child = w.first_child();
                while let Some(c) = child {
                    child = c.next_sibling();
                    pstack.push(c);
                }
            }
            for expected in [
                "n (count)",
                "Σ (sum)",
                "μ (avg)",
                "q (Eval)",
                "() (括弧)",
                "✖ 削除",
            ] {
                assert!(
                    buttons.iter().any(|(l, _)| l == expected),
                    "missing {expected} in {buttons:?}"
                );
            }
            for (icon_name, rotated, text) in [
                ("func-max-icon", true, "(max)"),
                ("func-min-icon", false, "(min)"),
            ] {
                let found = widget_buttons.iter().any(|b| {
                    let parts = crate::widget_descendants(b.upcast_ref());
                    let has_icon = parts.iter().any(|w| {
                        w.is::<gtk::Image>()
                            && w.widget_name() == icon_name
                            && w.has_css_class("icon-rotate-max") == rotated
                    });
                    let has_lbl = parts.iter().any(|w| {
                        w.downcast_ref::<gtk::Label>()
                            .is_some_and(|l| l.label() == text)
                    });
                    has_icon && has_lbl
                });
                assert!(found, "missing {icon_name} {text}");
            }
            let sum_btn = buttons
                .iter()
                .find(|(l, _)| l == "Σ (sum)")
                .map(|(_, b)| b)
                .unwrap();
            assert!(sum_btn.has_css_class("tag-chip-selected"));

            let avg_btn = buttons
                .iter()
                .find(|(l, _)| l == "μ (avg)")
                .map(|(_, b)| b)
                .unwrap();
            drain(&seen);
            avg_btn.emit_clicked();
            let msgs = drain(&seen);
            assert!(msgs.iter().any(|m| matches!(
                m,
                Msg::ReplaceBlock(0, tok) if tok == "avg("
            )));
        });
    }
}
