use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::{insert_pasted_query, mode_icon, Bar};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::query::{QueryBar, STAR_QUERY};
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

fn test_ctx_with_rx() -> (Ctx, relm4::Receiver<Msg>) {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    (ctx, rx)
}

fn test_ctx() -> Ctx {
    test_ctx_with_rx().0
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

fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
    let main = glib::MainContext::default();
    while main.iteration(false) {}
    seen.take()
}

fn run_new_omits_star_handle_and_step_buttons() {
    let ctx = test_ctx();
    let bar = Bar::new(&ctx);
    let widgets = descendants(bar.header.upcast_ref());
    let icons: Vec<String> = widgets
        .iter()
        .filter_map(|widget| widget.downcast_ref::<gtk::Button>())
        .filter_map(|button| button.icon_name())
        .map(String::from)
        .collect();
    assert!(icons.contains(&"emblem-system-symbolic".to_string()));
    let removed = [
        "starred-symbolic",
        "go-previous-symbolic",
        "go-next-symbolic",
        "view-grid-symbolic",
        "view-list-symbolic",
    ];
    for icon in removed {
        assert!(!icons.contains(&icon.to_string()), "{icon}");
    }
    let handle = widgets
        .iter()
        .filter_map(|widget| widget.downcast_ref::<gtk::Label>())
        .any(|label| label.label() == "⠿");
    assert!(!handle);
}

#[test]
fn new_omits_star_handle_and_step_buttons() {
    crate::on_gtk_thread(run_new_omits_star_handle_and_step_buttons);
}

fn leave_focus(entry: &gtk::Entry) {
    let controllers = entry.observe_controllers();
    let focus = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .find_map(|item| item.downcast::<gtk::EventControllerFocus>().ok())
        .expect("the raw entry must watch its focus");
    focus.emit_by_name::<()>("leave", &[]);
}

fn run_raw_entry_tracks_draft_and_commits_on_leave() {
    let (ctx, rx) = test_ctx_with_rx();
    let seen = Rc::new(RefCell::new(Vec::new()));
    glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
    let bar = Bar::new(&ctx);
    bar.show(&QueryBar::new("a:1"));
    assert_eq!(bar.raw.text(), "a:1");
    assert!(drain(&seen).is_empty());

    bar.raw.set_text("a:1 & b");
    let sent = drain(&seen);
    let typed =
        |msg: &Msg| matches!(msg, Msg::UpdateDraft(t) if t == "a:1 & b");
    assert!(sent.iter().any(typed), "{sent:?}");

    leave_focus(&bar.raw);
    let sent = drain(&seen);
    assert!(sent.iter().any(|msg| matches!(msg, Msg::CommitDraft)));
}

#[test]
fn raw_entry_tracks_draft_and_commits_on_focus_leave() {
    crate::on_gtk_thread(run_raw_entry_tracks_draft_and_commits_on_leave);
}

fn run_raw_entry_keeps_draft_and_syncs_external() {
    let ctx = test_ctx();
    let bar = Bar::new(&ctx);
    let mut query = QueryBar::new(STAR_QUERY);
    query.set_draft("project:sel");
    bar.show(&query);
    assert_eq!(bar.raw.text(), "project:sel");

    bar.raw.set_visible(true);
    bar.raw.set_can_focus(true);
    let _win = crate::test_window(600, 120, &bar.header);
    bar.raw.grab_focus();
    bar.raw.set_text("status:todo");
    query.set_draft("status:todo");
    bar.show(&query);
    assert_eq!(bar.raw.text(), "status:todo");

    assert!(query.submit("extension:rs").unwrap());
    bar.show(&query);
    assert_eq!(bar.raw.text(), "extension:rs");
}

#[test]
fn raw_entry_keeps_draft_when_committed_is_star_and_syncs_external_changes() {
    crate::on_gtk_thread(run_raw_entry_keeps_draft_and_syncs_external);
}

#[test]
fn mode_icon_uses_symbolic_names_for_both_modes() {
    assert_eq!(mode_icon(false), "input-keyboard-symbolic");
    assert_eq!(mode_icon(true), "view-app-grid-symbolic");
}

fn run_new_places_mode_left_of_frame() {
    let ctx = test_ctx();
    let bar = Bar::new(&ctx);
    assert_eq!(
        bar.mode.icon_name().as_deref(),
        Some("input-keyboard-symbolic")
    );
    assert_eq!(
        bar.mode.next_sibling().as_ref(),
        Some(bar.frame.upcast_ref())
    );
}

#[test]
fn new_places_mode_icon_button_left_of_frame() {
    crate::on_gtk_thread(run_new_places_mode_left_of_frame);
}

fn run_show_updates_mode_icon() {
    let ctx = test_ctx();
    let bar = Bar::new(&ctx);
    let mut query = QueryBar::new(STAR_QUERY);
    bar.show(&query);
    assert!(bar.mode.label().is_none());
    assert_eq!(
        bar.mode.icon_name().as_deref(),
        Some("input-keyboard-symbolic")
    );

    query.raw_mode = true;
    bar.show(&query);
    assert!(bar.mode.label().is_none());
    assert_eq!(
        bar.mode.icon_name().as_deref(),
        Some("view-app-grid-symbolic")
    );
}

#[test]
fn show_switches_mode_icon_without_text_label() {
    crate::on_gtk_thread(run_show_updates_mode_icon);
}

fn run_raw_keeps_cursor_across_multi_changed() {
    let (ctx, rx) = test_ctx_with_rx();
    let seen = Rc::new(RefCell::new(Vec::new()));
    glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
    let bar = Bar::new(&ctx);
    let mut query = QueryBar::new("abcd");
    bar.show(&query);

    bar.raw.set_visible(true);
    bar.raw.set_can_focus(true);
    let _win = crate::test_window(600, 120, &bar.header);
    bar.raw.grab_focus();
    crate::pump_until(std::time::Duration::from_millis(100), || {
        crate::ui::focused_within(&bar.raw)
    });
    bar.raw.select_region(0, 0);
    bar.raw.set_position(1);
    assert!(crate::ui::focused_within(&bar.raw));

    bar.raw.delete_text(1, 3);
    let mut pos = 1;
    bar.raw.insert_text("X", &mut pos);
    bar.raw.set_position(pos);
    assert_eq!(bar.raw.text(), "aXd");
    assert_eq!(bar.raw.position(), 2);

    for msg in drain(&seen) {
        if let Msg::UpdateDraft(text) = msg {
            query.set_draft(&text);
            bar.show(&query);
        }
    }
    assert_eq!(bar.raw.text(), "aXd");
    assert_eq!(bar.raw.position(), 2);
}

#[test]
fn raw_entry_keeps_cursor_across_multi_changed() {
    crate::on_gtk_thread(run_raw_keeps_cursor_across_multi_changed);
}

fn run_blocks_change_keeps_outside_panel_open() {
    let db = Db::shared_samples();
    let (tx, _rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    let bar = Bar::new(&ctx);
    let outside = gtk::Button::with_label("Row");
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&bar.header);
    root.append(&outside);
    overlay.set_child(Some(&root));

    let _win = crate::test_window(600, 120, &overlay);

    ctx.panel
        .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Menu")));
    assert!(ctx.panel.is_open());
    bar.show(&QueryBar::new(STAR_QUERY));
    assert!(ctx.panel.is_open());
}

#[test]
fn blocks_change_keeps_panel_anchored_outside_frame_open() {
    crate::on_gtk_thread(run_blocks_change_keeps_outside_panel_open);
}

fn run_set_locked_clears_focus_and_closes_bar_panel() {
    let ctx = test_ctx_with_rx().0;
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx: ctx.tx,
        db: ctx.db,
        panel: Panel::new(&overlay),
    };
    let bar = Bar::new(&ctx);
    let outside = gtk::Button::with_label("Row");
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&bar.header);
    root.append(&outside);
    overlay.set_child(Some(&root));
    let _win = crate::test_window(600, 120, &overlay);

    let mut query = QueryBar::new(STAR_QUERY);
    query.raw_mode = true;
    bar.show(&query);
    bar.raw.grab_focus();
    crate::pump_until(std::time::Duration::from_millis(100), || {
        crate::ui::focused_within(&bar.frame)
    });
    assert!(crate::ui::focused_within(&bar.frame));

    ctx.panel
        .open(&bar.frame, 10.0, 10.0, &gtk::Label::new(Some("Cand")));
    assert!(ctx.panel.is_open());

    bar.set_locked(true);
    assert!(!bar.frame.is_sensitive());
    assert!(!bar.mode.is_sensitive());
    assert!(!crate::ui::focused_within(&bar.frame));
    assert!(!ctx.panel.is_open());

    ctx.panel
        .open(&outside, 0.0, 0.0, &gtk::Label::new(Some("Outside")));
    bar.set_locked(true);
    assert!(ctx.panel.is_open());

    bar.set_locked(false);
    assert!(bar.frame.is_sensitive());
    assert!(bar.mode.is_sensitive());
}

#[test]
fn set_locked_disables_frame_and_mode_clears_focus_and_closes_bar_panel() {
    crate::on_gtk_thread(run_set_locked_clears_focus_and_closes_bar_panel);
}

#[test]
fn insert_pasted_query_replaces_selection_and_joins_multiline_tags() {
    crate::on_gtk_thread(|| {
        let entry = gtk::Entry::new();
        entry.set_text("prefix_OLD_suffix");
        entry.select_region(7, 10);
        insert_pasted_query(&entry, "item_id:File(0)\nitem_id:File(1)");
        assert_eq!(
            entry.text(),
            "prefix_item_id:File(0) | item_id:File(1)_suffix"
        );
    });
}

#[test]
fn drop_join_operator_tracks_adder_and_resets_to_and() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        overlay.set_child(Some(&bar.header));
        let _win = crate::test_window(700, 120, &overlay);

        let mut query = QueryBar::new("a:1");
        bar.show(&query);
        assert_eq!(bar.drop_join_operator(), "&");

        let join_btn = descendants(bar.header.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "query-adder-join")
            .and_downcast::<gtk::Button>()
            .expect("query-adder-join must exist");
        join_btn.emit_clicked();
        let choice = descendants(overlay.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| b.label().as_deref() == Some("-"))
            .expect("- join option must exist");
        choice.emit_clicked();
        assert_eq!(bar.drop_join_operator(), "-");

        query.raw_mode = true;
        bar.show(&query);
        assert_eq!(bar.drop_join_operator(), "&");

        query.raw_mode = false;
        bar.show(&query);
        assert_eq!(bar.drop_join_operator(), "-");

        bar.show(&QueryBar::new(STAR_QUERY));
        assert_eq!(bar.drop_join_operator(), "&");

        bar.show(&query);
        bar.reset_join_operator();
        assert_eq!(bar.drop_join_operator(), "&");
        assert_eq!(join_btn.label().as_deref(), Some("&"));
    });
}

#[test]
fn block_view_and_panel_have_no_strong_reference_cycle() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let ctx = Ctx {
            tx,
            db,
            panel: panel.clone(),
        };
        let view = crate::ui::block::block(&ctx, 0, "status:todo");
        overlay.set_child(Some(&view.root));
        let weak_block = view.root.downgrade();
        let weak_panel = panel.downgrade();
        let weak_overlay = overlay.downgrade();
        drop(view);
        drop(ctx);
        drop(panel);
        drop(overlay);
        assert!(
            weak_block.upgrade().is_none(),
            "BlockView must not retain strong reference cycles"
        );
        assert!(
            weak_panel.upgrade().is_none(),
            "Panel must not retain strong reference cycles with BlockView"
        );
        assert!(
            weak_overlay.upgrade().is_none(),
            "Overlay must not be leaked by BlockView or Panel"
        );
    });
}
