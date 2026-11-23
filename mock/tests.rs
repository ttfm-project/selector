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
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let window = gtk::Window::new();
        window.set_default_size(1200, 780);
        let ctx = Ctx {
            tx,
            db: db.clone(),
            panel: Panel::new(&overlay),
        };
        let items_ui = Rc::new(Items::new(&ctx));
        overlay.set_child(Some(&items_ui.root));
        window.set_child(Some(&overlay));
        window.present();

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
        items_ui.show(false, false, &[], None);
        pump(Duration::from_millis(150));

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
                            items_ui.show(false, false, &[], None);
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
        window.close();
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
        side.load_more(TagList::Types);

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
mod selected_tab_availability {
    use std::cell::Cell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;

    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::tags::parse_tag;
    use crate::ui::overlay::Panel;
    use crate::ui::side::{Side, SideTab};
    use crate::ui::Ctx;

    fn assert_disabled(button: &gtk::ToggleButton, disabled: bool) {
        assert_eq!(!button.is_sensitive(), disabled);
        let insensitive =
            button.state_flags().contains(gtk::StateFlags::INSENSITIVE);
        assert_eq!(insensitive, disabled);
    }

    async fn count_refreshes(rx: relm4::Receiver<Msg>, count: Rc<Cell<usize>>) {
        while let Some(msg) = rx.recv().await {
            if matches!(msg, Msg::Refresh) {
                count.set(count.get() + 1);
            }
        }
    }

    fn flush_refreshes(refreshes: &Cell<usize>) -> usize {
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        refreshes.replace(0)
    }

    #[test]
    fn selected_tab_is_disabled_until_items_are_selected() {
        crate::on_gtk_thread(run_selected_tab_availability);
    }

    fn run_selected_tab_availability() {
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, rx) = relm4::channel::<Msg>();
        let refreshes = Rc::new(Cell::new(0usize));
        glib::MainContext::default()
            .spawn_local(count_refreshes(rx, refreshes.clone()));
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let side = Side::new(&ctx);
        let switcher = side
            .inspector
            .first_child()
            .unwrap()
            .next_sibling()
            .unwrap();
        let selected_btn = switcher
            .first_child()
            .and_downcast::<gtk::ToggleButton>()
            .unwrap();
        let types_btn = switcher
            .last_child()
            .and_downcast::<gtk::ToggleButton>()
            .unwrap();

        assert_eq!(flush_refreshes(&refreshes), 0);
        assert_disabled(&selected_btn, true);
        assert_eq!(side.tab(), SideTab::Tags);

        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(flush_refreshes(&refreshes), 0);
        assert_disabled(&selected_btn, true);
        assert_eq!(side.tab(), SideTab::Tags);

        let tags = vec![(parse_tag("project:selector").unwrap(), 1)];
        side.show_selected_tab();
        side.show_inspector(1, tags.clone(), 1);
        assert_eq!(flush_refreshes(&refreshes), 0);
        assert_disabled(&selected_btn, false);
        assert_eq!(side.tab(), SideTab::Selected);

        types_btn.emit_clicked();
        assert_eq!(flush_refreshes(&refreshes), 1);
        side.show_inspector(1, tags.clone(), 1);
        assert_eq!(side.tab(), SideTab::Types);
        assert_disabled(&selected_btn, false);

        selected_btn.emit_clicked();
        assert_eq!(flush_refreshes(&refreshes), 1);
        assert_eq!(side.tab(), SideTab::Selected);

        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(flush_refreshes(&refreshes), 0);
        assert_disabled(&selected_btn, true);
        assert_eq!(side.tab(), SideTab::Tags);

        side.show_selected_tab();
        side.show_inspector(1, tags, 1);
        assert_eq!(flush_refreshes(&refreshes), 0);
        types_btn.emit_clicked();
        assert_eq!(flush_refreshes(&refreshes), 1);
        assert_eq!(side.tab(), SideTab::Types);

        side.show_inspector(0, Vec::new(), 1);
        assert_eq!(flush_refreshes(&refreshes), 0);
        assert_disabled(&selected_btn, true);
        assert_eq!(side.tab(), SideTab::Types);
    }
}

#[cfg(test)]
mod query_bar_mode_button {
    use std::rc::Rc;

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
        let db = Rc::new(Db::with_samples().unwrap());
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
        let db = Rc::new(Db::with_samples().unwrap());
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

        let window = gtk::Window::new();
        window.set_default_size(500, 500);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(40));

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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(320, 360);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(60));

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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(600, 480);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(1150));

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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 400);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(40));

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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(1200, 780);
        overlay.set_child(Some(&body));
        window.set_child(Some(&overlay));
        window.present();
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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(500, 500);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(40));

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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 400);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(40));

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
        pump(Duration::from_millis(1150));

        let entry_now = descendants(&favorites)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Entry>().ok());
        assert!(entry_now.is_some());
        assert_eq!(entry_now.unwrap().text(), "Typing");
        assert!(drain(&seen).is_empty());
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 400);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
        pump(Duration::from_millis(40));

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
        window.close();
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
        let deadline = Instant::now() + Duration::from_secs(2);
        while widget.height() <= 0 && Instant::now() < deadline {
            pump(Duration::from_millis(10));
        }
        assert!(widget.height() > 0, "scroller did not allocate height");
        pump(Duration::from_millis(50));
    }

    fn wait_for_width(widget: &gtk::Widget, min: i32) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while widget.width() < min && Instant::now() < deadline {
            pump(Duration::from_millis(10));
        }
        assert!(widget.width() >= min, "width={} < {min}", widget.width());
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

        let window = gtk::Window::new();
        window.set_default_size(400, 680);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 600);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 600);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(600, 480);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(320, 320);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 600);
        overlay.set_child(Some(&body));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(320, 600);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(320, 600);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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

        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 600);
        overlay.set_child(Some(&body));
        window.set_child(Some(&overlay));
        window.present();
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
        window.close();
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

        let window = gtk::Window::new();
        window.set_default_size(400, 480);
        overlay.set_child(Some(&pane.root));
        window.set_child(Some(&overlay));
        window.present();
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
        window.close();
    }

    #[test]
    fn pin_set_inline_rename_and_icon_picker_update_pinned_header() {
        crate::on_gtk_thread(run_pin_set_rename_and_icon);
    }
}
