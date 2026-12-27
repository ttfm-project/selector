use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::menus::{add_column, move_column, remove_column};
use super::{
    badge_anchor_ratio, chevron_is_hovered, compute_badge_x,
    mini_indicator_center_y, mini_indicator_shape, mini_slider_right_reserve,
    mini_tick_height, slider_long_mark_index, MiniIndicatorShape, ViewMenu,
};
use crate::app::Msg;
use crate::model::db::Db;
use crate::model::view_prefs::CardSize;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

#[test]
fn slider_long_mark_index_points_to_icon_large() {
    assert_eq!(slider_long_mark_index(), CardSize::IconLarge.slider_index());
    assert_eq!(slider_long_mark_index(), 2);
}

#[test]
fn badge_positioning_and_mini_slider_helpers_follow_view_mode() {
    assert!((badge_anchor_ratio(false) - (4.5 / 8.0)).abs() < 1e-6);
    assert!((badge_anchor_ratio(true) - (4.0 / 7.0)).abs() < 1e-6);
    assert!(compute_badge_x(20, 40, 0.5) == 0);
    let grid_x = compute_badge_x(300, 40, badge_anchor_ratio(false));
    let expected_mid = 10.0 + 280.0 * (4.5 / 8.0);
    assert!((f64::from(grid_x) + 20.0 - expected_mid).abs() <= 1.0);
    assert!(mini_slider_right_reserve(true) > mini_slider_right_reserve(false));
    assert_eq!(mini_indicator_shape(false), MiniIndicatorShape::Circle);
    assert_eq!(mini_indicator_shape(true), MiniIndicatorShape::DownTriangle);
    assert!((mini_tick_height(false) - 2.5).abs() < 1e-6);
    assert!((mini_tick_height(true) - 4.0).abs() < 1e-6);
    assert!(mini_indicator_center_y() + 1.9 <= 7.0 - mini_tick_height(false));
}

#[test]
fn view_menu_starts_expanded_and_toggles_collapsed_state_with_msg() {
    use std::cell::RefCell;
    use std::rc::Rc;

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen_c = seen.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                seen_c.borrow_mut().push(msg);
            }
        });
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let menu = ViewMenu::new(&ctx);

        assert!(menu.controls.is_visible());
        assert!(menu.size_badge.is_visible());
        assert!(!menu.size_badge.can_target());
        assert!(!menu.mini_slider.is_visible());
        assert!(!menu.mini_slider.can_target());
        assert_eq!(menu.mini_slider.content_height(), 7);
        assert!(!menu.bar.has_css_class("items-view-menu-collapsed"));
        assert!(menu.toggle_btn.has_css_class("items-view-menu-toggle"));
        assert_eq!(
            menu.size_icon.icon_name().as_deref(),
            Some("user-home-symbolic")
        );
        assert_eq!(menu.size_label.label(), "大");
        let first_ctrl = menu.controls.first_child().unwrap();
        let last_ctrl = menu.controls.last_child().unwrap();
        assert_eq!(first_ctrl.widget_name(), "items-size-slider-overlay");
        assert_eq!(last_ctrl.widget_name(), "items-view-toggle");
        let open_chevron = menu
            .toggle_btn
            .child()
            .and_downcast::<gtk::DrawingArea>()
            .expect("open toggle must use DrawingArea chevron");
        assert_eq!(open_chevron.widget_name(), "items-view-menu-chevron");
        assert_eq!(open_chevron.content_width(), 32);
        assert_eq!(open_chevron.content_height(), 10);

        menu.toggle_btn.emit_clicked();
        assert!(!menu.controls.is_visible());
        assert!(!menu.size_badge.is_visible());
        assert!(menu.mini_slider.is_visible());
        assert!(menu.bar.has_css_class("items-view-menu-collapsed"));
        let chevron = menu
            .toggle_btn
            .child()
            .and_downcast::<gtk::DrawingArea>()
            .expect("collapsed toggle must keep DrawingArea chevron");
        assert_eq!(chevron, open_chevron);
        assert_eq!(chevron.content_width(), 32);
        assert_eq!(chevron.content_height(), 6);
        let ctx_main = glib::MainContext::default();
        while ctx_main.iteration(false) {}
        assert!(matches!(
            seen.take().as_slice(),
            [Msg::SetViewMenuCollapsed(true)]
        ));

        menu.toggle_btn.emit_clicked();
        assert!(menu.controls.is_visible());
        assert!(menu.size_badge.is_visible());
        assert!(!menu.mini_slider.is_visible());
        assert!(!menu.bar.has_css_class("items-view-menu-collapsed"));
        assert_eq!(chevron.content_width(), 32);
        assert_eq!(chevron.content_height(), 10);
        while ctx_main.iteration(false) {}
        assert!(matches!(
            seen.take().as_slice(),
            [Msg::SetViewMenuCollapsed(false)]
        ));

        menu.set_collapsed(true);
        assert!(!menu.controls.is_visible());
        assert!(!menu.size_badge.is_visible());
        while ctx_main.iteration(false) {}
        assert!(seen.take().is_empty());
    });
}

#[test]
fn column_order_helpers_keep_name_first_and_mutate_others() {
    let cols = vec![
        "name".into(),
        "size".into(),
        "status".into(),
        "mtime".into(),
    ];
    assert_eq!(move_column(&cols, 0, 1), cols);
    assert_eq!(move_column(&cols, 1, -1), cols);
    assert_eq!(
        move_column(&cols, 2, -1),
        vec!["name", "status", "size", "mtime"]
    );
    assert_eq!(
        remove_column(&cols, "status"),
        vec!["name", "size", "mtime"]
    );
    assert_eq!(remove_column(&cols, "name"), cols);
    assert_eq!(
        add_column(&cols, "project"),
        vec!["name", "size", "status", "mtime", "project"]
    );
}

#[test]
fn chevron_hover_tracks_whole_bar_only_when_collapsed() {
    assert!(!chevron_is_hovered(false, false, false));
    assert!(!chevron_is_hovered(false, false, true));
    assert!(chevron_is_hovered(false, true, false));
    assert!(chevron_is_hovered(true, false, true));
    assert!(chevron_is_hovered(true, true, false));
    assert!(!chevron_is_hovered(true, false, false));
}

#[test]
fn thumb_font_controls_show_on_thumbnail_sizes_and_emit_steps() {
    use std::cell::RefCell;
    use std::rc::Rc;

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let seen_c = seen.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                seen_c.borrow_mut().push(msg);
            }
        });
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let menu = ViewMenu::new(&ctx);

        assert!(!menu.thumb_font_box.is_visible());
        menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 12);
        assert!(menu.thumb_font_box.is_visible());
        assert!(menu.thumb_font_dec.is_sensitive());
        assert!(menu.thumb_font_inc.is_sensitive());

        menu.thumb_font_inc.emit_clicked();
        menu.thumb_font_dec.emit_clicked();
        menu.thumb_font_dec.emit_clicked();
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        assert!(matches!(
            seen.take().as_slice(),
            [
                Msg::SetThumbTextFontSize(13),
                Msg::SetThumbTextFontSize(12),
                Msg::SetThumbTextFontSize(11),
            ]
        ));

        menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 6);
        assert!(!menu.thumb_font_dec.is_sensitive());
        assert!(menu.thumb_font_inc.is_sensitive());

        menu.sync(false, CardSize::Thumb4, CardSize::IconLarge, &[], 24);
        assert!(menu.thumb_font_dec.is_sensitive());
        assert!(!menu.thumb_font_inc.is_sensitive());

        menu.sync(true, CardSize::Thumb4, CardSize::IconLarge, &[], 12);
        assert!(!menu.thumb_font_box.is_visible());
        menu.sync(true, CardSize::Thumb4, CardSize::Thumb3, &[], 12);
        assert!(menu.thumb_font_box.is_visible());
    });
}
