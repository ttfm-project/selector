use relm4::gtk;
use relm4::gtk::prelude::*;
use ttfm::types::SType;
use ttfm::{TagType, TypedTag};

use super::dnd::Origin;
use super::overlay::Panel;
use super::tag_menus::{build_tag_menu_with_mode, build_type_menu};
use super::{
    build_tag_menu, build_tag_menu_readonly, build_type_menu_readonly,
};
use crate::app::Msg;
use crate::domain::tags::parse_tag;

#[test]
fn build_tag_menu_omits_show_as_item_for_meta_wildcards() {
    crate::on_gtk_thread(|| {
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let panel = Panel::new(&overlay);

        let labels = |menu: &gtk::Box| -> Vec<String> {
            let mut out = Vec::new();
            let mut child = menu.first_child();
            while let Some(w) = child {
                if let Some(btn) = w.downcast_ref::<gtk::Button>() {
                    out.push(btn.label().unwrap_or_default().to_string());
                }
                child = w.next_sibling();
            }
            out
        };

        let tag_all = TypedTag::new(SType::TypedTag, "*");
        let type_all = TypedTag::new(SType::Type, "*");
        let regular = parse_tag("status:todo").unwrap();

        assert!(!labels(&build_tag_menu(
            &panel,
            &tx,
            tag_all,
            Origin::Library,
            false
        ))
        .iter()
        .any(|l| l == "アイテムとして表示"));
        assert!(!labels(&build_tag_menu(
            &panel,
            &tx,
            type_all,
            Origin::Library,
            false
        ))
        .iter()
        .any(|l| l == "アイテムとして表示"));
        let reg_labels = labels(&build_tag_menu(
            &panel,
            &tx,
            regular,
            Origin::Library,
            false,
        ));
        assert_eq!(reg_labels.first().map(String::as_str), Some("タグを編集"));
        assert!(reg_labels.iter().any(|l| l == "アイテムとして表示"));

        let ro_tag = labels(&build_tag_menu_readonly(
            &panel,
            &tx,
            parse_tag("project:a").unwrap(),
        ));
        assert_eq!(ro_tag, vec!["フォーカス", "コピー"]);

        let ro_type = labels(&build_type_menu_readonly(
            &panel,
            &tx,
            TagType::from("project"),
        ));
        assert_eq!(ro_type, vec!["フォーカス"]);

        let lbl_only = labels(&build_tag_menu_with_mode(
            &panel,
            &tx,
            parse_tag("project:a").unwrap(),
            Origin::Library,
            false,
            true,
        ));
        assert_eq!(lbl_only.first().map(String::as_str), Some("Labelを編集"));

        let custom_type =
            labels(&build_type_menu(&panel, &tx, TagType::from("project")));
        assert_eq!(custom_type.first().map(String::as_str), Some("Typeを編集"));
        let sys_type = labels(&build_type_menu(
            &panel,
            &tx,
            TagType::Base(SType::Parentdir),
        ));
        assert!(!sys_type.iter().any(|l| l == "Typeを編集"));

        let fid_chip = super::identicon::CompactTagChip::new_wrapping(
            "file_id",
            None,
            "deadbeef01",
            None,
            "deadbeef01",
            "file_id:deadbeef01",
            "tag-chip",
        );
        fid_chip.apply_max_width(800);
        assert!(
            fid_chip.compact_box.is_visible(),
            "file_id label must remain iconized even without prefix"
        );
        assert!(!fid_chip.full_widget().is_visible());

        let long_chip = super::identicon::CompactTagChip::new_wrapping(
            "parentdir",
            None,
            "/very/long/path/that/should/wrap/instead/of/iconizing",
            None,
            "/very/long/path/that/should/wrap/instead/of/iconizing",
            "parentdir:/very/long/path/that/should/wrap/instead/of/iconizing",
            "tag-chip",
        );
        long_chip.apply_max_width(80);
        assert!(
            !long_chip.compact_box.is_visible(),
            "non-file_id wrapping chip must not auto-iconize on overflow"
        );
        assert!(long_chip.full_widget().is_visible());
    });
}

#[test]
fn bundled_adwaita_theme_and_fixed_arrow_icons_are_available() {
    let theme_dir = super::bundled_icon_theme_dir().join("Adwaita");
    assert!(theme_dir.join("index.theme").is_file());
    assert!(theme_dir.join("COPYING").is_file());

    let expected = [
        "actions/action-unavailable-symbolic.svg",
        "actions/document-edit-symbolic.svg",
        "actions/document-open-recent-symbolic.svg",
        "actions/document-open-symbolic.svg",
        "actions/document-save-symbolic.svg",
        "actions/edit-clear-symbolic.svg",
        "actions/edit-cut-symbolic.svg",
        "actions/edit-redo-symbolic.svg",
        "actions/edit-undo-symbolic.svg",
        "actions/go-down-symbolic.svg",
        "actions/go-next-symbolic.svg",
        "actions/go-previous-symbolic.svg",
        "actions/go-up-symbolic.svg",
        "actions/list-add-symbolic.svg",
        "actions/object-select-symbolic.svg",
        "actions/system-search-symbolic.svg",
        "actions/view-app-grid-symbolic.svg",
        "actions/view-fullscreen-symbolic.svg",
        "actions/view-grid-symbolic.svg",
        "actions/view-list-symbolic.svg",
        "actions/view-pin-symbolic.svg",
        "actions/view-restore-symbolic.svg",
        "categories/preferences-system-symbolic.svg",
        "devices/input-keyboard-symbolic.svg",
        "emotes/emote-love-symbolic.svg",
        "legacy/emblem-system-symbolic.svg",
        "legacy/text-editor-symbolic.svg",
        "mimetypes/application-x-addon-symbolic.svg",
        "mimetypes/text-x-generic-symbolic.svg",
        "mimetypes/ttfm-item-symbolic.svg",
        "mimetypes/typedtag-symbolic.svg",
        "mimetypes/typedtag-type-symbolic.svg",
        "places/folder-documents-symbolic.svg",
        "places/folder-download-symbolic.svg",
        "places/folder-pictures-symbolic.svg",
        "places/folder-symbolic.svg",
        "places/user-home-symbolic.svg",
        "places/user-trash-symbolic.svg",
        "status/avatar-default-symbolic.svg",
        "status/dialog-warning-symbolic.svg",
        "status/starred-symbolic.svg",
        "status/system-lock-screen-symbolic.svg",
        "ui/radio-checked-symbolic.svg",
        "ui/radio-symbolic.svg",
        "ui/window-close-symbolic.svg",
        "ui/window-maximize-symbolic.svg",
        "ui/window-minimize-symbolic.svg",
        "ui/window-restore-symbolic.svg",
    ];
    for rel in expected {
        assert!(
            theme_dir.join("symbolic").join(rel).is_file(),
            "missing bundled SVG: {rel}"
        );
    }

    crate::on_gtk_thread(|| {
        use relm4::gtk::gdk;

        super::install_default_icon_theme();
        let display = gdk::Display::default().unwrap();
        let theme = gtk::IconTheme::for_display(&display);
        assert_eq!(theme.theme_name().as_str(), "Adwaita");
        for name in [
            "folder-download-symbolic",
            "folder-pictures-symbolic",
            "go-up-symbolic",
            "user-home-symbolic",
            "view-pin-symbolic",
            "object-select-symbolic",
            "text-x-generic-symbolic",
            "ttfm-item-symbolic",
            "typedtag-symbolic",
            "typedtag-type-symbolic",
            "avatar-default-symbolic",
            "emblem-system-symbolic",
            "application-x-addon-symbolic",
            "text-editor-symbolic",
            "view-fullscreen-symbolic",
            "view-restore-symbolic",
            "emote-love-symbolic",
        ] {
            assert!(theme.has_icon(name), "missing theme icon: {name}");
        }

        let replace = super::replace_arrow_icon(14);
        assert_eq!(replace.widget_name(), "click-replace-icon");
        assert!(replace.has_css_class("icon-rotate-replace"));
        let file_icon = replace
            .gicon()
            .and_downcast::<relm4::gtk::gio::FileIcon>()
            .expect("replace icon must use FileIcon");
        let base = file_icon
            .file()
            .basename()
            .and_then(|p| p.to_str().map(str::to_owned));
        assert_eq!(base.as_deref(), Some("arrow-symbolic.svg"));

        let up = super::arrow_up_icon(15);
        assert_eq!(up.widget_name(), "arrow-up-icon");
        assert!(!up.has_css_class("icon-rotate-down"));
        assert!(!up.has_css_class("icon-rotate-replace"));
        let up_base = up
            .gicon()
            .and_downcast::<relm4::gtk::gio::FileIcon>()
            .and_then(|f| f.file().basename())
            .and_then(|p| p.to_str().map(str::to_owned));
        assert_eq!(up_base.as_deref(), Some("arrow-symbolic.svg"));

        let down = super::arrow_down_icon(15);
        assert_eq!(down.widget_name(), "arrow-down-icon");
        assert!(down.has_css_class("icon-rotate-down"));
        let down_base = down
            .gicon()
            .and_downcast::<relm4::gtk::gio::FileIcon>()
            .and_then(|f| f.file().basename())
            .and_then(|p| p.to_str().map(str::to_owned));
        assert_eq!(down_base.as_deref(), Some("arrow-symbolic.svg"));

        let min = super::func_min_icon(14);
        assert_eq!(min.widget_name(), "func-min-icon");
        assert!(!min.has_css_class("icon-rotate-max"));
        assert!(min.gicon().is_some());

        let max = super::func_max_icon(14);
        assert_eq!(max.widget_name(), "func-max-icon");
        assert!(max.has_css_class("icon-rotate-max"));
        assert!(max.gicon().is_some());
    });
}

#[test]
fn dice_symbolic_svg_has_single_evenodd_fill_path() {
    let svg_path = super::icons::resource_icon_root().join("dice-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path).unwrap();
    assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
    assert!(svg.contains("fill-rule=\"evenodd\""), "{svg}");
    for bad in ["stroke=", "fill=\"none\"", "<rect", "<circle"] {
        assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
    }
}

#[test]
fn ttfm_item_symbolic_svg_has_single_baked_path() {
    let svg_path = super::bundled_icon_theme_dir()
        .join("Adwaita/symbolic/mimetypes/ttfm-item-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path).unwrap();
    assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
    for bad in ["transform=", "stroke=", "fill=\"none\"", "<rect", "<circle"] {
        assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
    }
}

#[test]
fn arrow_symbolic_svg_has_single_baked_arrow_path() {
    let svg_path =
        super::icons::resource_icon_root().join("arrow-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path).unwrap();
    assert_eq!(svg.matches("<path ").count(), 1, "{svg}");
    for bad in ["transform=", "stroke=", "fill=\"none\"", "<rect", "<circle"] {
        assert!(!svg.contains(bad), "unexpected {bad} in {svg}");
    }
    crate::on_gtk_thread(move || {
        use relm4::gtk::gio;

        let paintable = gtk::IconPaintable::for_file(
            &gio::File::for_path(&svg_path),
            16,
            1,
        );
        assert!(paintable.file().is_some());
    });
}

mod overlay_tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use crate::kit::overlay::Panel;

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
    fn toggle_align_end_aligns_panel_right_edge_to_anchor() {
        crate::on_gtk_thread(|| {
            let overlay = gtk::Overlay::new();
            let panel = Panel::new(&overlay);
            let base = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let anchor = gtk::Button::with_label("Col");
            anchor.set_halign(gtk::Align::End);
            anchor.set_valign(gtk::Align::Start);
            anchor.set_margin_end(20);
            anchor.set_hexpand(true);
            anchor.set_size_request(32, 24);
            base.append(&anchor);
            overlay.set_child(Some(&base));

            let _win = crate::test_window(600, 400, &overlay);
            assert!(crate::pump_until(
                std::time::Duration::from_secs(2),
                || { overlay.width() > 0 && anchor.width() > 0 }
            ));
            let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
            body.set_size_request(200, 120);
            assert!(panel.toggle_align_end(&anchor, &body));
            assert!(panel.is_open());
            assert!(crate::pump_until(
                std::time::Duration::from_secs(2),
                || panel.card.width() > 0
            ));

            let card_bounds = panel.card.compute_bounds(&overlay).unwrap();
            let anchor_right = anchor
                .compute_point(
                    &overlay,
                    &gtk::graphene::Point::new(anchor.width() as f32, 0.0),
                )
                .unwrap()
                .x();
            let card_right = card_bounds.x() + card_bounds.width();
            assert!(
                (card_right - anchor_right).abs() <= 1.0,
                "card={card_bounds:?} anchor_right={anchor_right}"
            );
            assert!(
                card_bounds.x() < anchor_right - 100.0,
                "panel must extend leftward: card={card_bounds:?} anchor_right={anchor_right}"
            );
            assert!(!panel.toggle_align_end(&anchor, &gtk::Label::new(None)));
            assert!(!panel.is_open());
        });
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
            let modal = crate::kit::overlay::Modal::new(&overlay, &header);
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
    fn modal_set_card_width_updates_and_resets_width() {
        crate::on_gtk_thread(|| {
            let overlay = gtk::Overlay::new();
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let modal = crate::kit::overlay::Modal::new(&overlay, &header);

            assert_eq!(modal.card.size_request(), (480, -1));
            modal.set_card_width(640);
            assert_eq!(modal.card.size_request(), (640, -1));

            let weak = modal.downgrade();
            weak.set_card_width(700);
            assert_eq!(modal.card.size_request(), (700, -1));

            modal.set_bare_card(true);
            modal.set_card_width(600);
            assert_eq!(modal.card.size_request(), (-1, -1));

            modal.set_bare_card(false);
            assert_eq!(modal.card.size_request(), (480, -1));
        });
    }

    #[test]
    fn modal_blocks_bar_controls_but_keeps_header_close_targetable() {
        use std::time::Duration;

        use relm4::gtk::glib;

        use crate::app::Msg;
        use crate::domain::QueryCompleter;
        use crate::kit::UiShell;
        use crate::query_bar::Bar;

        struct DummyCompleter;
        impl QueryCompleter for DummyCompleter {
            fn panel_candidates(&self, _: &str) -> Vec<String> {
                Vec::new()
            }
            fn operand_candidates(&self, _: &str) -> Vec<String> {
                Vec::new()
            }
        }

        crate::on_gtk_thread(move || {
            let overlay = gtk::Overlay::new();
            let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
            overlay.set_child(Some(&base));
            let (tx, _rx) = relm4::channel::<Msg>();
            let shell = UiShell {
                tx,
                panel: Panel::new(&overlay),
            };
            let bar = Bar::new(&shell, std::rc::Rc::new(DummyCompleter));
            let modal =
                crate::kit::overlay::Modal::new(&overlay, &bar.controls);
            let _win = crate::test_window(900, 600, &overlay);
            let body = gtk::Label::new(Some("body"));

            let (modal_cb, controls_cb, header_cb) =
                (modal.clone(), bar.controls.clone(), bar.header.clone());
            let seen_targets =
                std::rc::Rc::new(std::cell::Cell::new((true, false)));
            let seen_cb = seen_targets.clone();
            glib::timeout_add_local_once(
                Duration::from_millis(20),
                move || {
                    seen_cb.set((
                        controls_cb.can_target(),
                        header_cb.can_target(),
                    ));
                    modal_cb.cancel();
                },
            );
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

    fn wait_for_modal_layout(
        bd: &gtk::Box,
        targets: &[gtk::Widget],
        modal: &crate::kit::overlay::Modal,
        run: impl FnOnce() + 'static,
    ) {
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;
        use std::time::{Duration, Instant};

        use relm4::gtk::glib;

        let deadline = Instant::now() + Duration::from_secs(2);
        let bd = bd.clone();
        let targets = targets.to_vec();
        let modal = modal.clone();
        let run = Rc::new(RefCell::new(Some(run)));
        let done = Rc::new(Cell::new(false));
        glib::timeout_add_local(Duration::from_millis(10), move || {
            if done.get() {
                return glib::ControlFlow::Break;
            }
            let ready = bd.is_mapped()
                && bd.width() > 0
                && bd.height() > 0
                && targets.iter().all(|w| {
                    w.compute_bounds(&bd)
                        .is_some_and(|b| b.width() > 0.0 && b.height() > 0.0)
                });
            if ready {
                done.set(true);
                if let Some(f) = run.borrow_mut().take() {
                    f();
                }
                return glib::ControlFlow::Break;
            }
            if Instant::now() >= deadline {
                done.set(true);
                modal.cancel();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    #[test]
    fn modal_backdrop_outside_click_cancels_but_inside_press_drag_does_not() {
        use relm4::gtk::gdk;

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
        let drag_from_to =
            |w: &gtk::Widget, sx: f64, sy: f64, ex: f64, ey: f64| {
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
            let modal = crate::kit::overlay::Modal::new(&overlay, &header);
            let _win = crate::test_window(900, 600, &overlay);
            let body = gtk::Label::new(Some("body"));

            let (modal_cb, bd_cb, card_cb) =
                (modal.clone(), modal.backdrop.clone(), modal.card.clone());
            let canceled_on_drag = std::rc::Rc::new(std::cell::Cell::new(true));
            let ran = std::rc::Rc::new(std::cell::Cell::new(false));
            let drag_flag = canceled_on_drag.clone();
            let ran_flag = ran.clone();
            let targets = [card_cb.clone().upcast::<gtk::Widget>()];
            wait_for_modal_layout(
                &modal.backdrop,
                &targets,
                &modal,
                move || {
                    let b = card_cb.compute_bounds(&bd_cb).unwrap();
                    let cx = f64::from(b.x() + b.width() * 0.5);
                    let cy = f64::from(b.y() + b.height() * 0.5);
                    drag_from_to(bd_cb.upcast_ref(), cx, cy, 4.0, 4.0);
                    drag_flag.set(modal_cb.answer.get().is_some());
                    click_at(bd_cb.upcast_ref(), 4.0, 4.0);
                    ran_flag.set(true);
                    if modal_cb.answer.get().is_none() {
                        modal_cb.cancel();
                    }
                },
            );
            let answer =
                modal.run_custom_card(&body, true, None::<&gtk::Widget>);
            assert!(ran.get(), "modal layout did not allocate in time");
            assert!(answer.is_none());
            assert!(!canceled_on_drag.get());
        });
    }

    #[test]
    fn modal_bare_card_cancels_on_gap_and_backdrop_but_not_on_standalone_card()
    {
        use std::cell::Cell;
        use std::rc::Rc;

        use relm4::gtk::gdk;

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
            let modal = crate::kit::overlay::Modal::new(&overlay, &header);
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
            let ran = Rc::new(Cell::new(false));
            let cc = card_canceled.clone();
            let gc = gap_canceled.clone();
            let ran_flag = ran.clone();
            let targets = [
                left.clone().upcast::<gtk::Widget>(),
                right.clone().upcast::<gtk::Widget>(),
            ];
            wait_for_modal_layout(
                &modal.backdrop,
                &targets,
                &modal,
                move || {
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
                    ran_flag.set(true);
                    if m_cb.answer.get().is_none() {
                        m_cb.cancel();
                    }
                },
            );
            let answer =
                modal.run_custom_card(&row, true, None::<&gtk::Widget>);
            assert!(ran.get(), "modal layout did not allocate in time");
            assert!(answer.is_none());
            assert!(!card_canceled.get());
            assert!(gap_canceled.get());
            assert!(!modal.card.has_css_class("modal-card-bare"));
            assert_eq!(modal.card.size_request(), (480, -1));
        });
    }
}

mod identicon_tests {
    use relm4::gtk;
    use relm4::gtk::prelude::*;
    use relm4::gtk::{cairo, gdk};

    use crate::domain::identicon::{
        Identicon, LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
    };
    use crate::kit::identicon::{
        favorite_icon_widget, identicon_texture, item_card_tab_content,
        item_id_badge_content, label_identicon_widget, paint_identicon,
        paint_label_identicon, symbol_font_px, CompactTagChip, IDENTICON_SIZE,
        LABEL_ICON_CELL, LABEL_ICON_HEIGHT, LABEL_ICON_WIDTH,
    };
    use crate::navigation::favorites::FavoriteIcon;

    fn render_pixels(
        w: i32,
        h: i32,
        draw: impl FnOnce(&cairo::Context),
    ) -> Vec<u8> {
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        draw(&cr);
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    fn pixel_argb(
        data: &[u8],
        width: usize,
        px: usize,
        py: usize,
    ) -> (u8, u8, u8, u8) {
        let off = (py * width + px) * 4;
        let val = u32::from_ne_bytes([
            data[off],
            data[off + 1],
            data[off + 2],
            data[off + 3],
        ]);
        (
            (val >> 24) as u8,
            (val >> 16) as u8,
            (val >> 8) as u8,
            val as u8,
        )
    }

    fn cell_argb(
        data: &[u8],
        width: usize,
        cell: usize,
        row: usize,
        col: usize,
    ) -> (u8, u8, u8, u8) {
        let px = col * cell + cell / 2;
        let py = row * cell + cell / 2;
        pixel_argb(data, width, px, py)
    }

    fn assert_rgb_close(actual: (u8, u8, u8, u8), expected: (u8, u8, u8)) {
        assert_eq!(actual.0, 255);
        assert!((i16::from(actual.1) - i16::from(expected.0)).abs() <= 1);
        assert!((i16::from(actual.2) - i16::from(expected.1)).abs() <= 1);
        assert!((i16::from(actual.3) - i16::from(expected.2)).abs() <= 1);
    }

    fn assert_cell_pair(
        filled: bool,
        c1: (u8, u8, u8, u8),
        c2: (u8, u8, u8, u8),
    ) {
        if filled {
            assert_rgb_close(c1, (51, 102, 153));
            assert_rgb_close(c2, (230, 204, 179));
            assert_ne!(c1, c2);
        } else {
            assert_eq!(c1, (0, 0, 0, 0));
            assert_eq!(c2, (0, 0, 0, 0));
        }
    }

    #[test]
    fn paint_identicon_uses_foreground_color_on_transparent_background() {
        let icon = Identicon::for_query("status:todo");
        let fg1 = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
        let fg2 = gdk::RGBA::new(0.9, 0.8, 0.7, 1.0);
        let px1 = render_pixels(IDENTICON_SIZE, IDENTICON_SIZE, |cr| {
            paint_identicon(cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg1, icon)
        });
        let px2 = render_pixels(IDENTICON_SIZE, IDENTICON_SIZE, |cr| {
            paint_identicon(cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg2, icon)
        });
        let cell = IDENTICON_SIZE as usize / GRID;
        for row in 0..GRID {
            for col in 0..GRID {
                let c1 =
                    cell_argb(&px1, IDENTICON_SIZE as usize, cell, row, col);
                let c2 =
                    cell_argb(&px2, IDENTICON_SIZE as usize, cell, row, col);
                assert_cell_pair(icon.cells[row][col], c1, c2);
            }
        }
    }

    #[test]
    fn paint_label_identicon_draws_3x5_foreground_on_transparent() {
        let icon = LabelIdenticon::for_text("2305843009213693952");
        let fg1 = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
        let fg2 = gdk::RGBA::new(0.9, 0.8, 0.7, 1.0);
        let (w, h) = (LABEL_ICON_WIDTH, LABEL_ICON_HEIGHT);
        let px1 = render_pixels(w, h, |cr| {
            paint_label_identicon(cr, (w, h), fg1, icon)
        });
        let px2 = render_pixels(w, h, |cr| {
            paint_label_identicon(cr, (w, h), fg2, icon)
        });
        let cell = LABEL_ICON_CELL as usize;
        for row in 0..LABEL_ICON_ROWS {
            for col in 0..LABEL_ICON_COLS {
                let c1 = cell_argb(&px1, w as usize, cell, row, col);
                let c2 = cell_argb(&px2, w as usize, cell, row, col);
                assert_cell_pair(icon.cells[row][col], c1, c2);
            }
        }
        let bottom_y = h as usize - 1;
        for px in 0..w as usize {
            let c1 = pixel_argb(&px1, w as usize, px, bottom_y);
            let c2 = pixel_argb(&px2, w as usize, px, bottom_y);
            assert_cell_pair(true, c1, c2);
        }
    }

    fn run_compact_tag_chip_unit() {
        let icon = label_identicon_widget("long_label_value");
        assert!(icon.has_css_class("label-identicon"));
        assert!(icon.has_css_class("identicon"));
        assert_eq!(icon.content_width(), LABEL_ICON_WIDTH);
        assert_eq!(icon.content_height(), LABEL_ICON_HEIGHT);

        let chip = CompactTagChip::new(
            Some("parentdir:"),
            "/very/long/directory/path/for/chip/test",
            None,
            "parentdir:/very/long/directory/path/for/chip/test",
            "parentdir:/very/long/directory/path/for/chip/test",
            "tag-chip",
        );
        assert!(chip.full_widget().is_visible());
        assert!(!chip.compact_box.is_visible());
        assert!(chip.slot.compact_width < chip.slot.full_width);

        chip.apply_max_width(chip.slot.full_width + 20);
        assert!(chip.full_widget().is_visible());
        assert!(!chip.compact_box.is_visible());

        chip.apply_max_width(chip.slot.full_width - 10);
        assert!(!chip.full_widget().is_visible());
        assert!(chip.compact_box.is_visible());

        let file_id_chip = CompactTagChip::new(
            Some("file_id:"),
            "12345",
            None,
            "file_id:12345",
            "file_id:12345",
            "tag-chip",
        );
        assert!(file_id_chip.slot.always_compact);
        assert!(!file_id_chip.full_widget().is_visible());
        assert!(file_id_chip.compact_box.is_visible());
        file_id_chip.apply_max_width(1000);
        assert!(!file_id_chip.full_widget().is_visible());
        assert!(file_id_chip.compact_box.is_visible());

        let wild_file_id = CompactTagChip::new(
            Some("file_id:"),
            "*",
            None,
            "file_id:*",
            "file_id:*",
            "tag-chip",
        );
        assert!(!wild_file_id.slot.always_compact);
        assert!(wild_file_id.full_widget().is_visible());
        assert!(!wild_file_id.compact_box.is_visible());

        let find_widgets = |root: &gtk::Widget| -> Vec<gtk::Widget> {
            let mut found = vec![root.clone()];
            let mut idx = 0;
            while idx < found.len() {
                let mut child = found[idx].first_child();
                while let Some(w) = child {
                    child = w.next_sibling();
                    found.push(w);
                }
                idx += 1;
            }
            found
        };

        for (prefix, label, expected_icon, expected_num) in [
            ("item_id:", "File(1)", "text-x-generic-symbolic", "1"),
            ("item_id:", "User(2)", "avatar-default-symbolic", "2"),
            ("item_id:", "Sys(3)", "emblem-system-symbolic", "3"),
            ("item_id:", "Plg(4)", "application-x-addon-symbolic", "4"),
            ("filelink:", "File(5)", "text-x-generic-symbolic", "5"),
        ] {
            let full = format!("{prefix}{label}");
            let id_chip = CompactTagChip::new(
                Some(prefix),
                label,
                None,
                &full,
                &full,
                "tag-chip",
            );
            assert!(!id_chip.slot.always_compact);
            assert!(id_chip.full_widget().is_visible());
            assert!(!id_chip.compact_box.is_visible());

            let all = find_widgets(id_chip.full_widget());
            let img = all
                .iter()
                .filter(|w| w.has_css_class("origin-id-icon"))
                .find_map(|w| w.downcast_ref::<gtk::Image>())
                .expect("origin-id-icon must exist");
            assert_eq!(img.icon_name().as_deref(), Some(expected_icon));
            let labels: Vec<String> = all
                .iter()
                .filter(|w| w.is_visible())
                .filter_map(|w| w.downcast_ref::<gtk::Label>())
                .map(|l| l.label().to_string())
                .collect();
            assert!(labels.contains(&expected_num.to_string()), "{labels:?}");

            if prefix == "item_id:" && label == "File(1)" {
                let wrapped = format!("n({full})");
                id_chip.set_display(&wrapped, &wrapped);
                let after = find_widgets(id_chip.full_widget());
                assert!(after
                    .iter()
                    .any(|w| w.has_css_class("origin-id-icon")));
                let texts: Vec<String> = after
                    .iter()
                    .filter(|w| w.is_visible())
                    .filter_map(|w| w.downcast_ref::<gtk::Label>())
                    .map(|l| l.label().to_string())
                    .collect();
                assert!(texts.contains(&"n(item_id:".to_string()), "{texts:?}");
                assert!(texts.contains(&")".to_string()), "{texts:?}");
                assert!(texts.contains(&"1".to_string()), "{texts:?}");
            }
        }

        for wild in ["*", "File(*)"] {
            let full = format!("item_id:{wild}");
            let wild_chip = CompactTagChip::new(
                Some("item_id:"),
                wild,
                None,
                &full,
                &full,
                "tag-chip",
            );
            assert!(!wild_chip.slot.always_compact);
            assert!(wild_chip.full_widget().is_visible());
            assert!(!wild_chip.compact_box.is_visible());
            let has_origin_icon = find_widgets(wild_chip.full_widget())
                .into_iter()
                .any(|w| w.has_css_class("origin-id-icon"));
            assert!(!has_origin_icon, "{wild} must stay plain text");
        }
    }

    #[test]
    fn compact_tag_chip_switches_between_full_and_identicon_by_width() {
        crate::on_gtk_thread(run_compact_tag_chip_unit);
    }

    #[test]
    fn favorite_icon_widget_renders_theme_symbol_and_auto_variants() {
        crate::on_gtk_thread(|| {
            let theme = favorite_icon_widget(
                &FavoriteIcon::Theme("starred-symbolic".into()),
                16,
            );
            let img = theme.downcast::<gtk::Image>().unwrap();
            assert_eq!(img.pixel_size(), 16);

            let sym =
                favorite_icon_widget(&FavoriteIcon::Symbol("★".into()), 16);
            let lbl = sym.downcast::<gtk::Label>().unwrap();
            assert_eq!(lbl.label(), "★");
            assert_eq!(lbl.size_request(), (16, 16));

            let auto = favorite_icon_widget(
                &FavoriteIcon::Auto(Identicon::for_query("status:todo")),
                16,
            );
            let area = auto.downcast::<gtk::DrawingArea>().unwrap();
            assert_eq!(area.content_width(), 16);
        });
    }

    #[test]
    fn identicon_texture_paints_cells_and_transparent_background() {
        let icon = Identicon::for_query("status:todo");
        let fg = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
        let tex = identicon_texture(icon, 15, fg);
        assert_eq!(tex.width(), 15);
        assert_eq!(tex.height(), 15);
        let mut buf = vec![0_u8; 15 * 15 * 4];
        tex.download(&mut buf, 15 * 4);
        for row in 0..GRID {
            for col in 0..GRID {
                let px = col * 3 + 1;
                let py = row * 3 + 1;
                let off = (py * 15 + px) * 4;
                let actual =
                    [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
                if icon.cells[row][col] {
                    // Texture::download writes native ARGB32 (BGRA on LE).
                    assert_eq!(actual, [153, 102, 51, 255]);
                } else {
                    assert_eq!(actual, [0, 0, 0, 0]);
                }
            }
        }
    }

    #[test]
    fn symbol_font_px_scales_with_icon_size_and_applies_pango_attr() {
        assert_eq!(symbol_font_px(16), 12);
        assert_eq!(symbol_font_px(24), 19);
        assert_eq!(symbol_font_px(32), 25);
        assert_eq!(symbol_font_px(40), 32);
        assert_eq!(symbol_font_px(64), 51);

        crate::on_gtk_thread(|| {
            let size_of = |px: i32| -> (i32, bool) {
                let w = favorite_icon_widget(
                    &FavoriteIcon::Symbol("🔥".into()),
                    px,
                );
                let lbl = w.downcast::<gtk::Label>().unwrap();
                let attrs = lbl.attributes().expect("symbol must set attrs");
                let iter = attrs.iterator();
                iter.attrs()
                    .into_iter()
                    .find_map(|attr| {
                        let sz = attr.downcast_ref::<gtk::pango::AttrSize>()?;
                        Some((sz.size(), sz.absolute()))
                    })
                    .expect("symbol label must carry AttrSize")
            };

            let (small_sz, small_abs) = size_of(16);
            let (large_sz, large_abs) = size_of(40);
            assert!(small_abs && large_abs);
            assert_eq!(small_sz, 12 * gtk::pango::SCALE);
            assert_eq!(large_sz, 32 * gtk::pango::SCALE);
            assert!(large_sz > small_sz);
        });
    }

    #[test]
    fn item_id_badge_content_overrides_icons_and_styles_origin_offset() {
        use ttfm::types::{ItemId, SType};
        use ttfm::{Item, ItemKind, Origin, TypedTag};

        crate::on_gtk_thread(|| {
            let mk = |origin: Origin, off: i64, kind: ItemKind| {
                Item::new_empty(ItemId::Stored(origin.block_lo() + off), kind)
            };
            let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
            let vol_w = item_id_badge_content(&vol, false, 15);
            assert!(vol_w.has_css_class("origin-id-volatile"));
            let vol_img =
                vol_w.first_child().and_downcast::<gtk::Image>().unwrap();
            assert!(vol_img.gicon().is_some());
            assert_eq!(vol_img.pixel_size(), 15);
            let vol_num =
                vol_img.next_sibling().and_downcast::<gtk::Label>().unwrap();
            assert_eq!(vol_num.text(), "~");
            assert!(vol_num.has_css_class("origin-id-num"));
            assert!(vol_num.next_sibling().is_none());

            let vol_stack_w = item_id_badge_content(&vol, true, 15);
            assert!(vol_stack_w.has_css_class("origin-id-volatile"));
            let vol_ell = vol_stack_w
                .first_child()
                .unwrap()
                .next_sibling()
                .unwrap()
                .next_sibling()
                .and_downcast::<gtk::Label>()
                .unwrap();
            assert!(vol_ell.has_css_class("origin-id-ellipsis"));
            assert_eq!(vol_ell.text(), "...");

            let mut vol_search_tag =
                Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
            vol_search_tag
                .tags
                .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
            let vst_w = item_id_badge_content(&vol_search_tag, false, 15);
            assert!(vst_w.has_css_class("origin-id-volatile"));
            let vst_img =
                vst_w.first_child().and_downcast::<gtk::Image>().unwrap();
            assert!(vst_img.gicon().is_some());

            let mut vol_search_type =
                Item::new_empty(ItemId::Volatile(2), ItemKind::Volatile);
            vol_search_type
                .tags
                .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);
            let vsy_w = item_id_badge_content(&vol_search_type, false, 15);
            assert!(vsy_w.has_css_class("origin-id-volatile"));
            let vsy_img =
                vsy_w.first_child().and_downcast::<gtk::Image>().unwrap();
            assert!(vsy_img.gicon().is_some());

            let vol_plain =
                Item::new_empty(ItemId::Volatile(3), ItemKind::Volatile);
            let vp_w = item_id_badge_content(&vol_plain, false, 15);
            assert!(vp_w.has_css_class("origin-id-volatile"));
            let vp_img =
                vp_w.first_child().and_downcast::<gtk::Image>().unwrap();
            assert_eq!(
                vp_img.icon_name().as_deref(),
                Some("text-x-generic-symbolic")
            );

            let mut dir = mk(Origin::File, 1, ItemKind::File);
            dir.tags
                .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
            let dir_w = item_id_badge_content(&dir, false, 12);
            assert!(!dir_w.has_css_class("origin-id-volatile"));
            let dir_img =
                dir_w.first_child().and_downcast::<gtk::Image>().unwrap();
            assert_eq!(dir_img.icon_name().as_deref(), Some("folder-symbolic"));
            assert_eq!(dir_img.pixel_size(), 12);

            let tag = mk(Origin::User, 3, ItemKind::Tag);
            let tag_w = item_id_badge_content(&tag, true, 13);
            let tag_img =
                tag_w.first_child().and_downcast::<gtk::Image>().unwrap();
            assert!(tag_img.gicon().is_some());
            let tag_num =
                tag_img.next_sibling().and_downcast::<gtk::Label>().unwrap();
            assert_eq!(tag_num.text(), "3");
            assert!(tag_num.has_css_class("origin-id-num"));
            assert!(tag_num.has_css_class("origin-id-num-user"));
            let ell =
                tag_num.next_sibling().and_downcast::<gtk::Label>().unwrap();
            assert!(ell.has_css_class("origin-id-ellipsis"));
            assert_eq!(ell.text(), "...");

            let ty = mk(Origin::Plugin, 4, ItemKind::Type);
            let ty_w = item_id_badge_content(&ty, false, 12);
            let ty_num = ty_w
                .first_child()
                .unwrap()
                .next_sibling()
                .and_downcast::<gtk::Label>()
                .unwrap();
            assert!(ty_num.has_css_class("origin-id-num-plugin"));
            assert!(ty_num.next_sibling().is_none());

            let sys = mk(Origin::Builtin, 5, ItemKind::Item);
            let sys_w = item_id_badge_content(&sys, false, 12);
            let sys_num = sys_w
                .first_child()
                .unwrap()
                .next_sibling()
                .and_downcast::<gtk::Label>()
                .unwrap();
            assert!(sys_num.has_css_class("origin-id-num-builtin"));
        });
    }

    #[test]
    fn item_card_tab_content_renders_icon_only_without_numeric_offset() {
        use ttfm::types::{ItemId, SType};
        use ttfm::{Item, ItemKind, Origin, TypedTag};

        crate::on_gtk_thread(|| {
            let mk = |origin: Origin, off: i64, kind: ItemKind| {
                Item::new_empty(ItemId::Stored(origin.block_lo() + off), kind)
            };
            let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
            let vol_row = item_card_tab_content(&vol, 14);
            assert!(vol_row.has_css_class("origin-id-volatile"));
            let vol_img = vol_row
                .first_child()
                .and_downcast::<gtk::Image>()
                .expect("volatile tab must have icon");
            assert!(vol_img.gicon().is_some());
            assert_eq!(vol_img.pixel_size(), 14);
            assert!(vol_img.next_sibling().is_none());

            let mut dir = mk(Origin::File, 1, ItemKind::File);
            dir.tags
                .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
            let file = mk(Origin::File, 2, ItemKind::File);
            let user = mk(Origin::User, 3, ItemKind::Item);
            let tag = mk(Origin::User, 4, ItemKind::Tag);
            let ty = mk(Origin::User, 5, ItemKind::Type);

            for (item, px, expected_theme) in [
                (&dir, 14, Some("folder-symbolic")),
                (&file, 12, Some("text-x-generic-symbolic")),
                (&user, 14, Some("avatar-default-symbolic")),
                (&tag, 14, None),
                (&ty, 14, None),
            ] {
                let row = item_card_tab_content(item, px);
                assert!(!row.has_css_class("origin-id-volatile"));
                let img = row
                    .first_child()
                    .and_downcast::<gtk::Image>()
                    .expect("first child must be icon");
                assert!(img.has_css_class("origin-id-icon"));
                assert_eq!(img.pixel_size(), px);
                assert_eq!(img.icon_name().as_deref(), expected_theme);
                assert!(
                    img.next_sibling().is_none(),
                    "item card tab must omit numeric label"
                );
            }
        });
    }

    #[test]
    fn always_icon_tag_widget_for_text_iconizes_only_file_id_labels() {
        use crate::kit::identicon::always_icon_tag_widget_for_text;

        crate::on_gtk_thread(|| {
            let row = always_icon_tag_widget_for_text(
                "file_id:deadbeef",
                gtk::Align::Center,
            )
            .expect("file_id label must iconize");
            assert!(row.has_css_class("always-icon-tag-label"));
            let head = row
                .first_child()
                .and_downcast::<gtk::Label>()
                .expect("prefix label");
            assert_eq!(head.text(), "file_id:");
            let icon = head.next_sibling().expect("identicon sibling");
            assert!(icon.has_css_class("label-identicon"));
            assert!(icon.next_sibling().is_none());

            assert!(always_icon_tag_widget_for_text(
                "file_id:*",
                gtk::Align::Center
            )
            .is_none());
            assert!(always_icon_tag_widget_for_text(
                "project:alpha",
                gtk::Align::Center
            )
            .is_none());
        });
    }
}
