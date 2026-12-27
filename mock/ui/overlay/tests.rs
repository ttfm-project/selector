use relm4::gtk;
use relm4::gtk::prelude::*;

use super::Panel;

fn run_suspend_and_open_above() {
    let overlay = gtk::Overlay::new();
    let panel = Panel::new(&overlay);
    let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let anchor = gtk::Button::with_label("Stack");
    anchor.set_valign(gtk::Align::End);
    anchor.set_vexpand(true);
    base.append(&anchor);
    overlay.set_child(Some(&base));

    let _win = crate::test_window(600, 400, &overlay);

    assert!(panel.toggle_above(&anchor, &gtk::Label::new(Some("Balloon"))));
    assert!(panel.is_open());

    panel.suspend_for_drag();
    assert!(!panel.backdrop.is_visible());
    assert_eq!(panel.card.opacity(), 0.0);
    assert!(!panel.card.can_target());

    panel.close_inside(&base);
    assert!(panel.is_open(), "suspended drag panel must stay alive");

    panel.finish_drag();
    assert!(!panel.is_open());
    assert_eq!(panel.card.opacity(), 1.0);
    assert!(panel.card.can_target());
}

#[test]
fn suspend_preserves_drag_source_and_toggle_above_opens_balloon() {
    crate::on_gtk_thread(run_suspend_and_open_above);
}

#[test]
fn cancel_inline_or_close_allows_callback_to_clear_inline_cancel() {
    use std::cell::Cell;
    use std::rc::Rc;

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);
        let called = Rc::new(Cell::new(false));
        let (p_cb, c_cb) = (panel.clone(), called.clone());
        panel.set_inline_cancel(Some(Rc::new(move || {
            c_cb.set(true);
            p_cb.set_inline_cancel(None);
        })));
        assert!(panel.cancel_inline_or_close());
        assert!(called.get());
        assert!(!panel.cancel_inline_or_close());
    });
}

#[test]
fn modal_set_primary_sensitive_tracks_active_primary_button() {
    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = super::Modal::new(&overlay, &header);
        let primary = gtk::Button::with_label("コピー");
        modal.primary_btn.replace(Some(primary.clone()));

        modal.set_primary_sensitive(false);
        assert!(!primary.is_sensitive());
        modal.submit(0);
        assert!(modal.answer.get().is_none());

        modal.set_primary_sensitive(true);
        assert!(primary.is_sensitive());
        modal.submit(0);
        assert_eq!(modal.answer.get(), Some(Some(0)));
    });
}

#[test]
fn modal_blocks_bar_controls_but_keeps_header_close_targetable() {
    use std::time::Duration;

    use relm4::gtk::glib;

    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::bar::Bar;
    use crate::ui::Ctx;

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
        overlay.set_child(Some(&base));
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&ctx);
        let modal = super::Modal::new(&overlay, &bar.controls);
        let _win = crate::test_window(900, 600, &overlay);
        let body = gtk::Label::new(Some("body"));

        let (modal_cb, controls_cb, header_cb) =
            (modal.clone(), bar.controls.clone(), bar.header.clone());
        let seen_targets =
            std::rc::Rc::new(std::cell::Cell::new((true, false)));
        let seen_cb = seen_targets.clone();
        glib::timeout_add_local_once(Duration::from_millis(20), move || {
            seen_cb.set((controls_cb.can_target(), header_cb.can_target()));
            modal_cb.cancel();
        });
        let answer = modal.ask_inline_actions(
            "タグのコピー",
            &body,
            "コピー",
            "キャンセル",
            false,
            true,
        );
        assert!(answer.is_none());
        assert_eq!(seen_targets.get(), (false, true));
        assert!(bar.controls.can_target());
        assert!(bar.header.can_target());
        assert!(!modal.card.has_css_class("modal-card-subtle"));
    });
}

#[test]
fn modal_backdrop_outside_click_cancels_but_inside_press_drag_does_not() {
    use std::time::Duration;

    use relm4::gtk::gdk;
    use relm4::gtk::glib;

    let click_at = |w: &gtk::Widget, x: f64, y: f64| {
        let c = w.observe_controllers();
        let g = (0..c.n_items())
            .filter_map(|i| c.item(i))
            .find_map(|obj| {
                obj.downcast::<gtk::GestureClick>()
                    .ok()
                    .filter(|gc| gc.button() == gdk::BUTTON_PRIMARY)
            })
            .expect("primary click gesture on modal backdrop");
        g.emit_by_name::<()>("pressed", &[&1_i32, &x, &y]);
        g.emit_by_name::<()>("released", &[&1_i32, &x, &y]);
    };
    let drag_from_to = |w: &gtk::Widget, sx: f64, sy: f64, ex: f64, ey: f64| {
        let c = w.observe_controllers();
        let g = (0..c.n_items())
            .filter_map(|i| c.item(i))
            .find_map(|obj| {
                obj.downcast::<gtk::GestureClick>()
                    .ok()
                    .filter(|gc| gc.button() == gdk::BUTTON_PRIMARY)
            })
            .expect("primary click gesture on modal backdrop");
        g.emit_by_name::<()>("pressed", &[&1_i32, &sx, &sy]);
        g.emit_by_name::<()>("released", &[&1_i32, &ex, &ey]);
    };

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
        overlay.set_child(Some(&base));
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = super::Modal::new(&overlay, &header);
        let _win = crate::test_window(900, 600, &overlay);
        let body = gtk::Label::new(Some("body"));

        let (modal_cb, bd_cb, card_cb) =
            (modal.clone(), modal.backdrop.clone(), modal.card.clone());
        let canceled_on_drag = std::rc::Rc::new(std::cell::Cell::new(true));
        let drag_flag = canceled_on_drag.clone();
        glib::timeout_add_local_once(Duration::from_millis(20), move || {
            let b = card_cb.compute_bounds(&bd_cb).unwrap();
            let cx = f64::from(b.x() + b.width() * 0.5);
            let cy = f64::from(b.y() + b.height() * 0.5);
            drag_from_to(bd_cb.upcast_ref(), cx, cy, 4.0, 4.0);
            drag_flag.set(modal_cb.answer.get().is_some());
            click_at(bd_cb.upcast_ref(), 4.0, 4.0);
        });
        let answer = modal.run_custom_card(&body, true, None::<&gtk::Widget>);
        assert!(answer.is_none());
        assert!(!canceled_on_drag.get());
    });
}

#[test]
fn modal_bare_card_cancels_on_gap_and_backdrop_but_not_on_standalone_card() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use relm4::gtk::gdk;
    use relm4::gtk::glib;

    let click_at = |w: &gtk::Widget, x: f64, y: f64| {
        let c = w.observe_controllers();
        let g = (0..c.n_items())
            .filter_map(|i| c.item(i))
            .find_map(|obj| {
                obj.downcast::<gtk::GestureClick>()
                    .ok()
                    .filter(|gc| gc.button() == gdk::BUTTON_PRIMARY)
            })
            .expect("primary click gesture on modal backdrop");
        g.emit_by_name::<()>("pressed", &[&1_i32, &x, &y]);
        g.emit_by_name::<()>("released", &[&1_i32, &x, &y]);
    };

    crate::on_gtk_thread(move || {
        let overlay = gtk::Overlay::new();
        let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
        overlay.set_child(Some(&base));
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let modal = super::Modal::new(&overlay, &header);
        let _win = crate::test_window(960, 680, &overlay);

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 32);
        row.set_halign(gtk::Align::Center);
        let left = gtk::Button::with_label("Left");
        left.add_css_class("dir-drop-standalone-card");
        left.set_size_request(240, 200);
        let right = gtk::Button::with_label("Right");
        right.add_css_class("dir-drop-standalone-card");
        right.set_size_request(240, 200);
        row.append(&left);
        row.append(&right);

        modal.set_bare_card(true);
        let (m_cb, bd_cb, l_cb, r_cb) = (
            modal.clone(),
            modal.backdrop.clone(),
            left.clone(),
            right.clone(),
        );
        let card_canceled = Rc::new(Cell::new(true));
        let gap_canceled = Rc::new(Cell::new(false));
        let cc = card_canceled.clone();
        let gc = gap_canceled.clone();
        glib::timeout_add_local_once(Duration::from_millis(25), move || {
            let lb = l_cb.compute_bounds(&bd_cb).unwrap();
            let rb = r_cb.compute_bounds(&bd_cb).unwrap();
            click_at(
                bd_cb.upcast_ref(),
                f64::from(lb.x() + lb.width() * 0.5),
                f64::from(lb.y() + lb.height() * 0.5),
            );
            click_at(
                bd_cb.upcast_ref(),
                f64::from(rb.x() + rb.width() * 0.5),
                f64::from(rb.y() + rb.height() * 0.5),
            );
            cc.set(m_cb.answer.get().is_some());

            let gap_x = f64::from((lb.x() + lb.width() + rb.x()) * 0.5);
            let gap_y = f64::from(lb.y() + lb.height() * 0.5);
            click_at(bd_cb.upcast_ref(), gap_x, gap_y);
            gc.set(m_cb.answer.get().is_some());
        });
        let answer = modal.run_custom_card(&row, true, None::<&gtk::Widget>);
        assert!(answer.is_none());
        assert!(!card_canceled.get());
        assert!(gap_canceled.get());
        assert!(!modal.card.has_css_class("modal-card-bare"));
        assert_eq!(modal.card.size_request(), (480, -1));
    });
}
