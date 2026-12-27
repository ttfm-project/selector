use relm4::gtk::gio;
use relm4::gtk::glib;
use ttfm::types::ItemId;
use ttfm::{Item, ItemKind};

use super::{
    same_prefix_in_store, should_handle_scroller_page, should_page_near_end,
    step_page_check_wait,
};

fn sample_item(id: i64) -> Item {
    Item::new_empty(ItemId::Stored(id), ItemKind::File)
}

#[test]
fn near_end_pages_only_when_enabled_and_within_one_page() {
    assert!(!should_page_near_end(false, 900.0, 100.0, 1000.0));
    assert!(!should_page_near_end(true, 500.0, 0.0, 1000.0));
    assert!(!should_page_near_end(true, 799.0, 100.0, 1000.0));
    assert!(should_page_near_end(true, 800.0, 100.0, 1000.0));
    assert!(should_page_near_end(true, 900.0, 100.0, 1000.0));
}

#[test]
fn same_prefix_in_store_counts_matching_leading_items() {
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let items = [sample_item(1), sample_item(2), sample_item(3)];
    for item in &items[..2] {
        store.append(&glib::BoxedAnyObject::new(item.clone()));
    }
    assert_eq!(same_prefix_in_store(&store, &items), 2);

    let replaced = [sample_item(1), sample_item(9), sample_item(3)];
    assert_eq!(same_prefix_in_store(&store, &replaced), 1);
}

#[test]
fn show_focus_disables_stack_target_and_dimmer_accepts_drops() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);

        assert!(items.stack.can_target());
        let controllers = items.dimmer.observe_controllers();
        let has_drop_target = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .any(|obj| obj.is::<gtk::DropTarget>());
        assert!(has_drop_target);

        let item = sample_item(1);
        items.show(false, false, &[item], Some(false), None);
        assert!(!items.stack.can_target());
        assert!(items.dimmer.is_visible());

        items.show(false, false, &[], None, None);
        assert!(items.stack.can_target());
        assert!(!items.dimmer.is_visible());
    });
}

#[test]
fn show_focus_renders_properties_only_for_single_tag_or_type() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;
        use ttfm::TagType;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::model::tags::{
            parse_tag, virtual_tag_item, virtual_type_item,
        };
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);

        let find_props = || -> Vec<String> {
            let mut cur = items.card.first_child();
            while let Some(child) = cur {
                if child.widget_name() == "focus-type-props" {
                    let mut out = Vec::new();
                    let mut inner = child.first_child();
                    while let Some(badge) = inner {
                        if let Some(lbl) = badge.downcast_ref::<gtk::Label>() {
                            out.push(lbl.label().to_string());
                        }
                        inner = badge.next_sibling();
                    }
                    return out;
                }
                cur = child.next_sibling();
            }
            Vec::new()
        };

        let tag = virtual_tag_item(&parse_tag("status:todo").unwrap());
        items.show(false, false, &[tag], None, None);
        assert_eq!(
            find_props(),
            vec!["戦略: Append", "区分: ユーザー定義", "型: string"]
        );

        let builtin = virtual_type_item(&TagType::from("size"));
        items.show(false, false, &[builtin], None, None);
        assert_eq!(
            find_props(),
            vec!["戦略: 編集不可", "区分: 組み込み", "型: integer"]
        );

        items.show(false, false, &[sample_item(1)], None, None);
        assert!(find_props().is_empty());

        let stack = vec![
            virtual_type_item(&TagType::from("size")),
            virtual_type_item(&TagType::from("name")),
        ];
        items.show(false, false, &stack, None, None);
        assert!(find_props().is_empty());

        let tag_all = ttfm::TypedTag::new(ttfm::types::SType::TypedTag, "*");
        items.show(false, false, &[virtual_tag_item(&tag_all)], None, None);
        assert!(find_props().is_empty());
        let mut has_hint = false;
        let mut cur = items.card.first_child();
        while let Some(child) = cur {
            if child.widget_name() == "focus-meta-hint" {
                has_hint = true;
            }
            cur = child.next_sibling();
        }
        assert!(has_hint);
    });
}

#[test]
fn show_delete_preview_toggles_bar_and_focus_readonly_actions() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::{DeleteBannerIcon, Items};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                sink.borrow_mut().push(msg);
            }
        });
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(640, 480, &overlay);

        let bar = items.preview_bar.clone();
        assert!(!bar.is_visible());
        assert!(bar.margin_start() >= 6);
        assert!(bar.margin_end() >= 8);

        items.show_delete_preview(Some((
            DeleteBannerIcon::Tags,
            "以下のアイテムから work:a を取り除く",
            "対象アイテム: 2 件 / 定義削除: 1 件",
            true,
        )));
        items.show(false, false, &[sample_item(1)], Some(false), None);
        assert!(bar.is_visible());

        let header = bar
            .first_child()
            .and_downcast::<gtk::Box>()
            .expect("preview header row");
        assert_eq!(header.widget_name(), "delete-preview-header");
        let icon = header
            .first_child()
            .and_downcast::<gtk::Box>()
            .expect("target icon box");
        let confirm = icon
            .next_sibling()
            .and_downcast::<gtk::Button>()
            .expect("confirm button");
        let cancel = confirm
            .next_sibling()
            .and_downcast::<gtk::Button>()
            .expect("cancel button");
        let detail = header
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .expect("detail label");
        assert!(detail.wraps());
        assert_eq!(detail.ellipsize(), gtk::pango::EllipsizeMode::None);
        let confirm_lbl = confirm
            .child()
            .and_downcast::<gtk::Label>()
            .expect("confirm inner label");
        assert!(confirm_lbl.wraps());
        assert_eq!(
            visible_preview_icon_name(&icon).as_deref(),
            Some("delete-preview-icon-tags")
        );
        assert!(confirm.has_css_class("destructive-action"));
        assert!(confirm.is_sensitive());
        assert_eq!(detail.text(), "対象アイテム: 2 件 / 定義削除: 1 件");

        items.show_delete_preview(Some((
            DeleteBannerIcon::Items,
            "更新後ラベル",
            "更新後詳細",
            false,
        )));
        assert_eq!(
            visible_preview_icon_name(&icon).as_deref(),
            Some("delete-preview-icon-items")
        );
        assert!(!confirm.is_sensitive());
        assert_eq!(
            confirm.parent().as_ref(),
            Some(header.upcast_ref::<gtk::Widget>())
        );
        assert_eq!(
            cancel.parent().as_ref(),
            Some(header.upcast_ref::<gtk::Widget>())
        );
        assert_eq!(confirm.label().as_deref(), Some("更新後ラベル"));
        assert_eq!(detail.text(), "更新後詳細");

        let card_buttons = || -> Vec<String> {
            let mut names = Vec::new();
            let mut stack = vec![items.card.clone().upcast::<gtk::Widget>()];
            while let Some(w) = stack.pop() {
                if let Some(b) = w.downcast_ref::<gtk::Button>() {
                    if let Some(l) = b.label() {
                        names.push(l.to_string());
                    } else if let Some(lbl) = b.child().and_then(|c| {
                        let mut cur = c.first_child();
                        while let Some(n) = cur {
                            if let Ok(lbl) = n.clone().downcast::<gtk::Label>()
                            {
                                return Some(lbl);
                            }
                            cur = n.next_sibling();
                        }
                        None
                    }) {
                        names.push(lbl.text().to_string());
                    }
                }
                let mut child = w.first_child();
                while let Some(c) = child {
                    stack.push(c.clone());
                    child = c.next_sibling();
                }
            }
            names
        };
        let has_widget_name = |name: &str| {
            crate::widget_descendants(items.root.upcast_ref())
                .into_iter()
                .any(|w| w.widget_name() == name)
        };
        let ro_btns = card_buttons();
        assert!(ro_btns.iter().any(|l| l == "開く"));
        assert!(ro_btns.iter().any(|l| l == "閉じる"));
        assert!(!ro_btns.iter().any(|l| l == "削除"));
        assert!(!ro_btns.iter().any(|l| l == "仮留"));
        assert!(!has_widget_name("focus-more-actions-btn"));

        confirm.emit_clicked();
        cancel.emit_clicked();
        let ctx_main = glib::MainContext::default();
        while ctx_main.iteration(false) {}
        let emitted = seen.borrow().clone();
        assert!(emitted
            .iter()
            .any(|m| matches!(m, Msg::ConfirmDeletePreview)));
        assert!(emitted
            .iter()
            .any(|m| matches!(m, Msg::CancelDeletePreview)));

        items.show_delete_preview(None);
        items.show(false, false, &[sample_item(1)], Some(false), None);
        assert!(!bar.is_visible());
        let rw_btns = card_buttons();
        assert!(!rw_btns.iter().any(|l| l == "削除"));
        assert!(rw_btns.iter().any(|l| l == "仮留"));
        assert!(has_widget_name("focus-more-actions-btn"));
    });
}

#[test]
fn show_focus_applies_preview_modes_nav_and_fallback_classes() {
    crate::on_gtk_thread(|| {
        use std::collections::BTreeMap;
        use std::fs;

        use relm4::gtk;
        use relm4::gtk::prelude::*;
        use ttfm::types::SType;
        use ttfm::{Origin, TypedTag};

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::model::preview::{FocusNav, FocusPreviewMode, PreviewKind};
        use crate::test_support::TempHome;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        let dir = TempHome::new("items-focus-preview");
        fs::write(dir.join("note.txt"), "alpha\nbeta").unwrap();

        let mut item = sample_item(50);
        item.tags.push(
            TypedTag::new(SType::Parentdir, dir.to_string_lossy().to_string()),
            Origin::Builtin,
        );
        item.tags
            .push(TypedTag::new(SType::Filename, "note.txt"), Origin::File);
        item.tags
            .push(TypedTag::new(SType::Name, "note.txt"), Origin::Builtin);

        items.set_focus_nav(Some(FocusNav {
            index: 0,
            total: 2,
            has_more: true,
        }));
        items.show(false, false, std::slice::from_ref(&item), None, None);
        assert!(items.card.has_css_class("focus-card-medium"));
        assert_eq!(items.card.size_request(), (560, 440));
        assert!(!items.card.has_css_class("focus-card-large"));
        assert!(items.nav_prev.is_visible());
        assert!(items.nav_next.is_visible());
        assert_eq!(items.nav_prev.valign(), gtk::Align::Fill);
        assert_eq!(items.nav_next.valign(), gtk::Align::Fill);
        assert_eq!(items.nav_prev.margin_top(), 0);
        assert_eq!(items.nav_prev.margin_bottom(), 0);
        assert_eq!(items.nav_prev.margin_start(), 0);
        assert_eq!(items.nav_next.margin_end(), 0);
        let has_scroll = |w: &gtk::Widget| {
            let c = w.observe_controllers();
            (0..c.n_items())
                .filter_map(|i| c.item(i))
                .any(|x| x.is::<gtk::EventControllerScroll>())
        };
        assert!(has_scroll(items.dimmer.upcast_ref()));
        assert!(has_scroll(items.card.upcast_ref()));
        assert!(!items.nav_prev.is_sensitive());
        assert!(items.nav_next.is_sensitive());

        let mut modes = BTreeMap::new();
        modes.insert(
            PreviewKind::Text.key().to_string(),
            FocusPreviewMode::Large,
        );
        items.set_focus_preview_modes(&modes);
        items.show(false, false, std::slice::from_ref(&item), None, None);
        assert!(items.card.has_css_class("focus-card-large"));

        let mut disabled = BTreeMap::new();
        disabled.insert(PreviewKind::Text.key().to_string(), false);
        items.set_focus_preview_enabled(&disabled);
        items.show(false, false, &[item], None, None);
        assert!(!items.card.has_css_class("focus-card-medium"));
        assert!(!items.card.has_css_class("focus-card-large"));

        items.show(false, false, &[], None, None);
        assert!(!items.nav_prev.is_visible());
        assert!(!items.nav_next.is_visible());
    });
}

fn visible_preview_icon_name(container: &relm4::gtk::Box) -> Option<String> {
    use relm4::gtk::prelude::*;

    let mut child = container.first_child();
    while let Some(w) = child {
        if w.is_visible() {
            return Some(w.widget_name().to_string());
        }
        child = w.next_sibling();
    }
    None
}

fn collect_checkboxes(root: &relm4::gtk::Widget) -> Vec<relm4::gtk::Widget> {
    use relm4::gtk::prelude::*;

    let mut all = vec![root.clone()];
    let mut idx = 0;
    while idx < all.len() {
        let mut child = all[idx].first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            all.push(c);
        }
        idx += 1;
    }
    all.into_iter()
        .filter(|w| w.widget_name() == "trash-checkbox")
        .collect()
}

fn pump_once() {
    let main = glib::MainContext::default();
    while main.iteration(false) {}
}

#[test]
fn trash_checkbox_visible_and_checked_sync_in_grid_and_list() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(640, 480, &overlay);

        let list = [sample_item(1), sample_item(2)];
        items.set_items(&list, false);
        items.show(false, false, &[], None, None);
        pump_once();

        let grid_root: gtk::Widget = items.grid.clone().upcast();
        let cbs = collect_checkboxes(&grid_root);
        assert_eq!(cbs.len(), 2);
        assert!(cbs.iter().all(|c| !c.is_visible()));

        items.toggle_selected(0);
        items.show(false, true, &[], None, None);
        pump_once();
        assert!(items.stack.has_css_class("trash-mode"));
        assert!(!crate::widget_descendants(items.root.upcast_ref())
            .into_iter()
            .any(|w| w.has_css_class("floating-action-pill")));
        let checked: Vec<bool> = collect_checkboxes(&grid_root)
            .into_iter()
            .map(|c| c.has_css_class("trash-checkbox-checked"))
            .collect();
        assert_eq!(checked, vec![true, false]);

        items.select_all();
        items.show(true, true, &[], None, None);
        pump_once();
        let col_root: gtk::Widget = items.column.clone().upcast();
        let col_cbs = collect_checkboxes(&col_root);
        assert_eq!(col_cbs.len(), 2);
        assert!(col_cbs.iter().all(
            |c| c.is_visible() && c.has_css_class("trash-checkbox-checked")
        ));
    });
}

#[test]
fn delete_preview_bar_switches_target_icon_and_confirm_sensitivity() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::{DeleteBannerIcon, Items};
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);

        items.show_delete_preview(Some((
            DeleteBannerIcon::Items,
            "削除",
            "0 件",
            false,
        )));
        assert_eq!(
            visible_preview_icon_name(&items.preview_icon).as_deref(),
            Some("delete-preview-icon-items")
        );
        assert!(!items.preview_confirm.is_sensitive());

        items.show_delete_preview(Some((
            DeleteBannerIcon::Tags,
            "除去",
            "1 件",
            true,
        )));
        assert_eq!(
            visible_preview_icon_name(&items.preview_icon).as_deref(),
            Some("delete-preview-icon-tags")
        );
        assert!(items.preview_confirm.is_sensitive());

        items.show_delete_preview(Some((
            DeleteBannerIcon::Types,
            "除去",
            "1 件",
            true,
        )));
        assert_eq!(
            visible_preview_icon_name(&items.preview_icon).as_deref(),
            Some("delete-preview-icon-types")
        );
        assert_eq!(
            preview_icon_pixel_sizes(&items.preview_icon),
            vec![
                ("delete-preview-icon-items".to_string(), 20),
                ("delete-preview-icon-tags".to_string(), 24),
                ("delete-preview-icon-types".to_string(), 24),
            ]
        );
    });
}

fn preview_icon_pixel_sizes(container: &relm4::gtk::Box) -> Vec<(String, i32)> {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    let mut out = Vec::new();
    let mut child = container.first_child();
    while let Some(w) = child {
        if let Ok(img) = w.clone().downcast::<gtk::Image>() {
            out.push((img.widget_name().to_string(), img.pixel_size()));
        }
        child = w.next_sibling();
    }
    out
}

#[test]
fn typedtag_symbolic_svg_has_baked_rotation() {
    let svg_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("resource/icon/typedtag-symbolic.svg");
    let svg = std::fs::read_to_string(&svg_path)
        .expect("typedtag-symbolic.svg must exist");
    assert!(!svg.contains("transform="), "{svg}");
    assert!(svg.contains("<path"), "{svg}");
}

#[test]
fn trash_mode_rubberband_merges_prior_selection() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(&[sample_item(1), sample_item(2)], false);
        items.toggle_selected(0);
        items.show(false, true, &[], None, None);

        *items.shared.rubberband_base.borrow_mut() =
            Some(items.shared.selection.selection().copy());
        items.shared.selection.select_item(1, true);
        assert_eq!(
            items.selected(),
            vec![ItemId::Stored(1), ItemId::Stored(2)]
        );

        items.shared.rubberband_base.borrow_mut().take();
        items.toggle_selected(0);
        assert_eq!(items.selected(), vec![ItemId::Stored(2)]);
    });
}

#[test]
fn trash_mode_rubberband_survives_gesture_click_stopped() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::gdk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(&[sample_item(1), sample_item(2)], false);
        items.toggle_selected(0);
        items.show(false, true, &[], None, None);

        let ctrls = items.stack.observe_controllers();
        let click = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
            .find(|c| {
                c.button() == gdk::BUTTON_PRIMARY
                    && c.propagation_phase() == gtk::PropagationPhase::Capture
            })
            .expect("stack must have primary capture GestureClick");
        click.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
        click.emit_by_name::<()>("stopped", &[]);

        items.shared.selection.select_item(1, true);
        assert_eq!(
            items.selected(),
            vec![ItemId::Stored(1), ItemId::Stored(2)]
        );

        items.toggle_selected(0);
        assert!(items.shared.rubberband_base.borrow().is_none());
        assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

        items.clear_selection();
        assert!(items.selected().is_empty());
    });
}

#[test]
fn selecting_items_does_not_create_floating_action_pill() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(&[sample_item(1), sample_item(2)], false);
        items.toggle_selected(0);
        items.toggle_selected(1);
        items.show(false, false, &[], None, None);

        let has_pill = crate::widget_descendants(items.root.upcast_ref())
            .into_iter()
            .any(|w| w.has_css_class("floating-action-pill"));
        assert!(!has_pill);
    });
}

#[test]
fn trash_checkbox_does_not_expand_list_row_horizontally() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::make_trash_checkbox;

        let cb = make_trash_checkbox(
            true,
            false,
            gtk::Align::Start,
            gtk::Align::Center,
            false,
        );
        assert!(!cb.compute_expand(gtk::Orientation::Horizontal));
        assert!(!cb.compute_expand(gtk::Orientation::Vertical));
    });
}

#[test]
fn should_merge_trash_rubberband_requires_trash_and_no_modifiers() {
    use relm4::gtk::gdk::ModifierType;

    use super::should_merge_trash_rubberband;

    assert!(should_merge_trash_rubberband(
        true,
        false,
        ModifierType::empty()
    ));
    assert!(!should_merge_trash_rubberband(
        true,
        false,
        ModifierType::CONTROL_MASK
    ));
    assert!(!should_merge_trash_rubberband(
        true,
        false,
        ModifierType::SHIFT_MASK
    ));
    assert!(!should_merge_trash_rubberband(
        true,
        false,
        ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK
    ));
    assert!(!should_merge_trash_rubberband(
        false,
        false,
        ModifierType::empty()
    ));
    assert!(!should_merge_trash_rubberband(
        true,
        true,
        ModifierType::empty()
    ));
}

#[test]
fn shift_deselect_cursor_paints_pointer_and_box_minus() {
    use relm4::gtk::cairo;

    use super::{paint_shift_deselect_cursor, SHIFT_CURSOR_SIZE};

    let size = SHIFT_CURSOR_SIZE;
    let mut surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, size, size).unwrap();
    let cr = cairo::Context::new(&surface).unwrap();
    paint_shift_deselect_cursor(&cr, size).unwrap();
    drop(cr);
    let bytes = surface.data().unwrap().to_vec();
    let alpha_at =
        |x: i32, y: i32| -> u8 { bytes[((y * size + x) * 4 + 3) as usize] };

    let pointer_ink = (12..29)
        .flat_map(|y| (1..13).map(move |x| alpha_at(x, y)))
        .any(|a| a > 0);
    let box_border_ink = (7..18)
        .flat_map(|y| (12..23).map(move |x| alpha_at(x, y)))
        .any(|a| a > 0);
    assert!(pointer_ink);
    assert!(box_border_ink);

    for y in 11..=13 {
        for x in 16..=18 {
            assert_eq!(
                alpha_at(x, y),
                0,
                "box interior must be clear at ({x}, {y})"
            );
        }
    }

    for (cx, cy) in [(12, 7), (22, 7), (12, 17), (22, 17)] {
        assert!(
            alpha_at(cx, cy) > 0,
            "box corner ({cx}, {cy}) must have ink"
        );
    }
    assert!(alpha_at(17, 7) > 0, "top-edge center dash must have ink");
    for x in [14, 15, 19, 20] {
        assert_eq!(
            alpha_at(x, 7),
            0,
            "top edge must have transparent gap at x={x}"
        );
    }

    assert!(alpha_at(27, 4) > 0, "minus bar must be upper-right of box");
    assert_eq!(alpha_at(27, 21), 0, "lower-right area must stay clear");
}

#[test]
fn build_shift_deselect_cursor_has_texture_and_hotspot() {
    crate::on_gtk_thread(|| {
        use super::{
            build_shift_deselect_cursor, SHIFT_CURSOR_HOTSPOT_X,
            SHIFT_CURSOR_HOTSPOT_Y,
        };

        let cursor = build_shift_deselect_cursor();
        assert!(cursor.texture().is_some());
        assert_eq!(cursor.hotspot_x(), SHIFT_CURSOR_HOTSPOT_X);
        assert_eq!(cursor.hotspot_y(), SHIFT_CURSOR_HOTSPOT_Y);
    });
}

#[test]
fn shift_after_key_tracks_shift_press_release_and_mask() {
    use relm4::gtk::gdk::{Key, ModifierType};

    use super::shift_after_key;

    assert!(shift_after_key(Key::Shift_L, ModifierType::empty(), true));
    assert!(shift_after_key(Key::Shift_R, ModifierType::empty(), true));
    assert!(!shift_after_key(
        Key::Shift_R,
        ModifierType::SHIFT_MASK,
        false
    ));
    assert!(shift_after_key(Key::a, ModifierType::SHIFT_MASK, true));
    assert!(!shift_after_key(Key::a, ModifierType::CONTROL_MASK, true));
}

#[test]
fn trash_shift_cursor_tracks_trash_mode_and_shift_state() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::{column_listview, Items};
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        let listview = column_listview(&items.column)
            .expect("columnview must have listview child");
        let targets: [gtk::Widget; 4] = [
            items.stack.clone().upcast(),
            items.grid.clone().upcast(),
            items.column.clone().upcast(),
            listview,
        ];
        let assert_none = || {
            assert!(targets.iter().all(|w| w.cursor().is_none()));
        };
        let assert_active = || {
            assert!(targets
                .iter()
                .all(|w| { w.cursor().and_then(|c| c.texture()).is_some() }));
        };

        assert_none();

        items.show(false, true, &[], None, None);
        assert_none();

        items.shift_cursor.set_shift(true);
        assert_active();

        items.shift_cursor.set_shift(false);
        assert_none();

        items.shift_cursor.set_shift(true);
        assert_active();
        items.show(false, false, &[], None, None);
        assert_none();
    });
}

#[test]
fn item_drag_handles_do_not_set_grab_cursor() {
    crate::on_gtk_thread(|| {
        use relm4::gtk::{self, glib, prelude::*};

        use super::{Items, HANDLE};
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(&[sample_item(1)], false);
        let _win = crate::test_window(600, 400, &items.root);
        let main = glib::MainContext::default();
        for _ in 0..20 {
            main.iteration(false);
        }

        let find_handles = |root: &gtk::Widget| -> Vec<gtk::Widget> {
            crate::widget_descendants(root)
                .into_iter()
                .filter(|w| w.has_css_class(HANDLE))
                .collect()
        };

        let grid_handles = find_handles(items.grid.upcast_ref());
        assert!(!grid_handles.is_empty());
        assert!(grid_handles.iter().all(|w| w.cursor().is_none()));

        items.show(true, false, &[], None, None);
        for _ in 0..20 {
            main.iteration(false);
        }
        let col_handles = find_handles(items.column.upcast_ref());
        assert!(!col_handles.is_empty());
        assert!(col_handles.iter().all(|w| w.cursor().is_none()));
    });
}

#[test]
fn select_all_except_selects_only_non_excluded_items() {
    crate::on_gtk_thread(|| {
        use std::collections::HashSet;

        use relm4::gtk;

        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::items::Items;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(
            &[sample_item(1), sample_item(2), sample_item(3)],
            false,
        );
        let excluded = HashSet::from([ItemId::Stored(2)]);
        items.select_all_except(&excluded);
        assert_eq!(
            items.selected(),
            vec![ItemId::Stored(1), ItemId::Stored(3)]
        );
    });
}

#[test]
fn items_grid_and_list_sizes_preserve_selection_and_update_columns() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::model::view_prefs::CardSize;
        use crate::ui::items::Items;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(&[sample_item(1), sample_item(2)], false);
        items.toggle_selected(1);
        assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

        items.set_grid_size(CardSize::Thumb2);
        assert_eq!(items.grid.min_columns(), 2);
        assert_eq!(items.grid.max_columns(), 2);
        assert_eq!(items.selected(), vec![ItemId::Stored(2)]);

        items.set_list_columns(&["status".into(), "size".into()]);
        let ids: Vec<String> = (0..items.column.columns().n_items())
            .filter_map(|i| items.column.columns().item(i))
            .filter_map(|o| o.downcast::<gtk::ColumnViewColumn>().ok())
            .filter_map(|c| c.id().map(|s| s.to_string()))
            .collect();
        assert_eq!(ids, vec!["name", "status", "size"]);
        assert_eq!(items.selected(), vec![ItemId::Stored(2)]);
    });
}

#[test]
fn ctrl_wheel_helper_steps_grid_and_list_sizes_and_emits_msgs() {
    use std::cell::RefCell;
    use std::rc::Rc;

    crate::on_gtk_thread(|| {
        use relm4::gtk;

        use super::step_card_size_by_wheel;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::model::view_prefs::CardSize;
        use crate::ui::items::Items;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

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
        let items = Items::new(&ctx);
        items.show(false, false, &[], None, None);

        assert!(step_card_size_by_wheel(
            &items.shared,
            &items.stack,
            &items.grid,
            &items.column,
            &items.grid_scroller,
            &items.column_scroller,
            &items.column_page,
            &items.view_menu,
            1
        ));
        assert_eq!(items.shared.grid_size.get(), CardSize::Thumb6);
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        assert!(matches!(
            seen.take().as_slice(),
            [Msg::SetGridCardSize(CardSize::Thumb6)]
        ));

        items.set_grid_size(CardSize::Thumb1);
        assert!(!step_card_size_by_wheel(
            &items.shared,
            &items.stack,
            &items.grid,
            &items.column,
            &items.grid_scroller,
            &items.column_scroller,
            &items.column_page,
            &items.view_menu,
            1
        ));
        assert_eq!(items.shared.grid_size.get(), CardSize::Thumb1);

        items.show(true, false, &[], None, None);
        items.set_list_size(CardSize::Thumb2);
        assert!(!step_card_size_by_wheel(
            &items.shared,
            &items.stack,
            &items.grid,
            &items.column,
            &items.grid_scroller,
            &items.column_scroller,
            &items.column_page,
            &items.view_menu,
            -1
        ));
        assert!(step_card_size_by_wheel(
            &items.shared,
            &items.stack,
            &items.grid,
            &items.column,
            &items.grid_scroller,
            &items.column_scroller,
            &items.column_page,
            &items.view_menu,
            1
        ));
        assert_eq!(items.shared.list_size.get(), CardSize::Thumb3);
        while main.iteration(false) {}
        assert!(matches!(
            seen.take().as_slice(),
            [Msg::SetListCardSize(CardSize::Thumb3)]
        ));
    });
}

#[test]
fn crisp_identicon_sizes_round_to_grid_multiples_and_scale() {
    use super::crisp_identicon_sizes;

    assert_eq!(crisp_identicon_sizes(16, 1), (15, 15));
    assert_eq!(crisp_identicon_sizes(16, 2), (15, 30));
    assert_eq!(crisp_identicon_sizes(24, 2), (20, 40));
    assert_eq!(crisp_identicon_sizes(32, 1), (30, 30));
    assert_eq!(crisp_identicon_sizes(40, 2), (40, 80));
    assert_eq!(crisp_identicon_sizes(0, 0), (5, 5));
    assert_eq!(crisp_identicon_sizes(15, -1), (15, 15));
}

#[test]
fn focus_top_bar_left_margin_clears_inner_id_cutout() {
    use super::focus_overlay::focus_top_bar_left_margin;

    assert_eq!(focus_top_bar_left_margin(0, 18), 0);
    assert_eq!(focus_top_bar_left_margin(60, 18), 46);
    assert_eq!(focus_top_bar_left_margin(60, 14), 50);
    assert_eq!(focus_top_bar_left_margin(10, 18), 0);
}

#[test]
fn select_overflow_indices_drops_lowest_priority_actions_first() {
    use super::focus_overlay::select_overflow_indices;

    // (index, width, priority): 4=primary, 3=pin, 2=append, 1=show_as_item
    let items = [(0, 100, 4), (1, 100, 2), (2, 120, 1), (3, 90, 3)];
    assert!(select_overflow_indices(600, 120, 10, &items).is_empty());
    // Dropping index 2 (120px) leaves 120 + 100+100+90 + 3*10 = 440 <= 450.
    assert_eq!(select_overflow_indices(450, 120, 10, &items), vec![2]);
    // Tighter width drops index 2 (prio 1), then index 1 (prio 2), then 3 (prio 3).
    assert_eq!(select_overflow_indices(340, 120, 10, &items), vec![2, 1]);
    assert_eq!(select_overflow_indices(250, 120, 10, &items), vec![2, 1, 3]);
}

#[test]
fn focus_title_slot_is_homogeneous_stack_and_keeps_card_bounds() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(800, 600, &overlay);

        let mut item = sample_item(77);
        item.tags.push(
            ttfm::TypedTag::new(ttfm::types::SType::Name, "hi"),
            ttfm::Origin::User,
        );
        items.show(false, false, &[item], Some(false), None);
        let main = glib::MainContext::default();
        while main.iteration(false) {}

        let slot = crate::widget_descendants(items.card.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "focus-title-slot")
            .and_then(|w| w.downcast::<gtk::Stack>().ok())
            .expect("focus-title-slot must be a gtk::Stack");
        assert!(slot.is_hhomogeneous());
        assert!(slot.is_vhomogeneous());
        assert_eq!(slot.visible_child_name().as_deref(), Some("label"));

        let before = items.card.compute_bounds(&items.dimmer).unwrap();
        let label = slot.child_by_name("label").unwrap();
        let click = label
            .observe_controllers()
            .into_iter()
            .filter_map(|c| {
                c.ok().and_then(|o| o.downcast::<gtk::GestureClick>().ok())
            })
            .next()
            .expect("label click controller");
        click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
        while main.iteration(false) {}
        assert_eq!(slot.visible_child_name().as_deref(), Some("entry"));
        let during = items.card.compute_bounds(&items.dimmer).unwrap();
        assert_eq!(
            (before.x(), before.y(), before.width(), before.height()),
            (during.x(), during.y(), during.width(), during.height())
        );

        let entry = slot
            .child_by_name("entry")
            .and_then(|w| w.downcast::<gtk::Entry>().ok())
            .unwrap();
        let keys = entry
            .observe_controllers()
            .into_iter()
            .filter_map(|c| {
                c.ok()
                    .and_then(|o| o.downcast::<gtk::EventControllerKey>().ok())
            })
            .next()
            .expect("entry key controller");
        keys.emit_by_name::<bool>(
            "key-pressed",
            &[
                &relm4::gtk::gdk::Key::Escape,
                &0u32,
                &relm4::gtk::gdk::ModifierType::empty(),
            ],
        );
        while main.iteration(false) {}
        assert_eq!(slot.visible_child_name().as_deref(), Some("label"));
        let after = items.card.compute_bounds(&items.dimmer).unwrap();
        assert_eq!(
            (before.x(), before.y(), before.width(), before.height()),
            (after.x(), after.y(), after.width(), after.height())
        );
    });
}

#[test]
fn set_selection_drop_hover_marks_only_selected_bound_cells() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;
        use relm4::gtk::prelude::*;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(800, 600, &overlay);
        items.set_items(
            &[sample_item(1), sample_item(2), sample_item(3)],
            false,
        );
        items.toggle_selected(0);
        items.toggle_selected(1);
        let main = relm4::gtk::glib::MainContext::default();
        while main.iteration(false) {}

        items.shared.set_selection_drop_hover(true);
        let grid_active: Vec<_> =
            crate::widget_descendants(items.grid.upcast_ref())
                .into_iter()
                .filter(|w| w.has_css_class("item-drop-group-active"))
                .collect();
        let col_active: Vec<_> =
            crate::widget_descendants(items.column.upcast_ref())
                .into_iter()
                .filter(|w| w.has_css_class("item-drop-group-active"))
                .collect();
        assert_eq!(grid_active.len(), 2);
        assert_eq!(col_active.len(), 2);

        items.shared.set_selection_drop_hover(false);
        let cleared: Vec<_> =
            crate::widget_descendants(items.root.upcast_ref())
                .into_iter()
                .filter(|w| w.has_css_class("item-drop-group-active"))
                .collect();
        assert!(cleared.is_empty());
    });
}

#[test]
fn select_only_range_to_and_ids_add_follow_explorer_semantics() {
    crate::on_gtk_thread(|| {
        use relm4::gtk;

        use super::Items;
        use crate::app::Msg;
        use crate::model::db::Db;
        use crate::ui::overlay::Panel;
        use crate::ui::Ctx;

        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        let list = [
            sample_item(1),
            sample_item(2),
            sample_item(3),
            sample_item(4),
        ];
        items.set_items(&list, false);

        items.select_only(1);
        assert_eq!(items.selected(), vec![list[1].id]);

        items.select_range_to(3);
        assert_eq!(items.selected(), vec![list[1].id, list[2].id, list[3].id]);

        // Plain new selection replaces prior multi-selection.
        items.select_only(0);
        assert_eq!(items.selected(), vec![list[0].id]);

        // Stage Shift+Click helper adds matching IDs without dropping existing.
        let added = items.select_ids_add(&[list[2].id, list[3].id]);
        assert_eq!(added, 2);
        assert_eq!(items.selected(), vec![list[0].id, list[2].id, list[3].id]);

        items.clear_selection();
        assert!(items.selected().is_empty());
    });
}

#[test]
fn step_page_check_wait_counts_down_and_triggers_once() {
    assert_eq!(step_page_check_wait(0), (0, false));
    assert_eq!(step_page_check_wait(2), (1, false));
    assert_eq!(step_page_check_wait(1), (0, true));
}

#[test]
fn should_handle_scroller_page_matches_active_view_only() {
    assert!(should_handle_scroller_page(false, false));
    assert!(should_handle_scroller_page(true, true));
    assert!(!should_handle_scroller_page(false, true));
    assert!(!should_handle_scroller_page(true, false));
}

#[test]
fn inactive_scroller_does_not_emit_next_page() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::Items;
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                sink.borrow_mut().push(msg);
            }
        });
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.set_items(&[sample_item(1)], true);
        items.show(false, false, &[], None, None);

        let vadj = items.column_scroller.vadjustment();
        vadj.configure(0.0, 0.0, 400.0, 10.0, 100.0, 400.0);
        pump_once();

        let next_pages = seen
            .borrow()
            .iter()
            .filter(|m| matches!(m, Msg::NextPage))
            .count();
        assert_eq!(next_pages, 0);
        assert!(items.shared.can_page.get());
    });
}

#[test]
fn list_view_columns_auto_size_with_trailing_spacer_and_no_cap() {
    use relm4::gtk;
    use relm4::gtk::prelude::*;

    use super::Items;
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(960, 600, &overlay);
        items.set_items(&[sample_item(1)], false);
        items.show(true, false, &[], None, None);
        pump_once();

        let cols = items.column.columns();
        let n_cols = cols.n_items();
        assert!(n_cols >= 2);
        let mut name_fixed = None;
        let mut parentdir_fixed = None;
        for idx in 0..n_cols - 1 {
            let col = cols
                .item(idx)
                .and_downcast::<gtk::ColumnViewColumn>()
                .unwrap();
            assert!(col.id().is_some());
            assert!(!col.expands(), "column {:?} must not expand", col.id());
            assert!(col.is_resizable());
            match col.id().as_deref() {
                Some("name") => name_fixed = Some(col.fixed_width()),
                Some("parentdir") => parentdir_fixed = Some(col.fixed_width()),
                _ => {}
            }
        }
        assert!(
            name_fixed.is_some_and(|w| w > 0),
            "name column must get auto-computed positive width: {name_fixed:?}"
        );
        assert!(
            parentdir_fixed.is_some_and(|w| w > 0),
            "parentdir column must get auto-computed positive width: {parentdir_fixed:?}"
        );

        let spacer = cols
            .item(n_cols - 1)
            .and_downcast::<gtk::ColumnViewColumn>()
            .unwrap();
        assert!(spacer.id().is_none());
        assert!(spacer.expands());
        assert!(!spacer.is_resizable());
        assert!(spacer.sorter().is_none());

        let find_name_label = || {
            crate::widget_descendants(items.column.upcast_ref())
                .into_iter()
                .filter(|w| w.has_css_class("item-row"))
                .find(|w| w.widget_name() == sample_item(1).id.to_string())
                .and_then(|row| {
                    crate::widget_descendants(&row)
                        .into_iter()
                        .find_map(|w| w.downcast::<gtk::Label>().ok())
                })
                .expect("bound name row label must exist")
        };

        items.set_list_size(crate::model::view_prefs::CardSize::IconSmall);
        pump_once();
        let small_lbl = find_name_label();
        assert_eq!(small_lbl.max_width_chars(), -1);
        assert!(!small_lbl.wraps());
        assert_eq!(small_lbl.ellipsize(), gtk::pango::EllipsizeMode::Middle);

        items.set_list_size(crate::model::view_prefs::CardSize::IconMedium);
        pump_once();
        let med_lbl = find_name_label();
        assert!(med_lbl.wraps());
        assert!(med_lbl.lines() >= 2);
    });
}

#[test]
fn non_trash_rubberband_clears_even_after_base_gen_advances_unless_repressed() {
    use relm4::gtk;

    use super::Items;
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        items.shared.non_trash_rubberband.set(true);
        super::input::schedule_rubberband_reset(&items.shared);
        // Simulate refresh() calling clear_rubberband_base() before idle runs.
        items.shared.clear_rubberband_base();
        pump_once();
        assert!(!items.shared.non_trash_rubberband.get());

        // A new press bumps non_trash_rb_gen so a stale idle must not clear it.
        items.shared.non_trash_rubberband.set(true);
        super::input::schedule_rubberband_reset(&items.shared);
        items
            .shared
            .non_trash_rb_gen
            .set(items.shared.non_trash_rb_gen.get().wrapping_add(1));
        pump_once();
        assert!(items.shared.non_trash_rubberband.get());
    });
}
