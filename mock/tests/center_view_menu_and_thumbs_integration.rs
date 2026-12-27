use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TypedTag};

use super::helpers::{
    descendants, drain, has_named, listen, named, pump_layout, pump_once,
};
use crate::app::{LeftPaneMsg, Msg};
use crate::browser::prefs::{
    CardSize, DefaultItemIcon, DefaultItemKind, ItemIconMode, ThumbDisplayMode,
    ThumbItemKind,
};
use crate::browser::Items;
use crate::domain::db::Db;
use crate::domain::prefs::UiPrefsStore;
use crate::kit::overlay::Panel;
use crate::kit::UiShell;
use crate::navigation::favorites::FavoritesStore;
use crate::query_bar::Bar;
use crate::test_support::TempHome;

fn setup_items() -> (Items, gtk::Overlay, Rc<RefCell<Vec<Msg>>>, Rc<Db>) {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let shell = UiShell {
        tx,
        panel: Panel::new(&overlay),
    };
    let items = Items::new(&shell, db.clone());
    overlay.set_child(Some(&items.root));
    (items, overlay, listen(rx), db)
}

fn find_class<'a>(
    root: &impl IsA<gtk::Widget>,
    class: &str,
) -> Vec<gtk::Widget> {
    descendants(root.upcast_ref())
        .into_iter()
        .filter(|w| w.has_css_class(class))
        .collect()
}

fn find_card(root: &impl IsA<gtk::Widget>, id: ItemId) -> gtk::Widget {
    let target = id.to_string();
    descendants(root.upcast_ref())
        .into_iter()
        .find(|w| w.has_css_class("item-card") && w.widget_name() == target)
        .unwrap_or_else(|| panic!("card for {target} must exist"))
}

fn find_scroller(view: &gtk::Widget) -> gtk::ScrolledWindow {
    let mut cur = view.parent();
    while let Some(w) = cur {
        if let Ok(sc) = w.clone().downcast::<gtk::ScrolledWindow>() {
            return sc;
        }
        cur = w.parent();
    }
    panic!("scrolled window ancestor must exist");
}

fn write_solid_png(path: &std::path::Path, w: u32, h: u32) {
    let pb = gtk::gdk_pixbuf::Pixbuf::new(
        gtk::gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        w as i32,
        h as i32,
    )
    .expect("pixbuf must allocate");
    pb.fill(0x3388_ccff);
    pb.savev(path, "png", &[]).expect("png save must succeed");
}

fn file_item(id: i64, dir: &str, name: &str, is_dir: bool) -> Item {
    let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
    item.tags
        .push(TypedTag::new(SType::Parentdir, dir), Origin::Builtin);
    item.tags
        .push(TypedTag::new(SType::Filename, name), Origin::File);
    item.tags
        .push(TypedTag::new(SType::Name, name), Origin::Builtin);
    if is_dir {
        item.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
    }
    item
}

#[test]
fn header_bar_omits_view_toggle_and_center_menu_controls_view_and_sizes() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (tx, rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let shell = UiShell {
            tx,
            panel: Panel::new(&overlay),
        };
        let bar = Bar::new(&shell, db.clone());
        let bar_msgs = listen(rx);
        let _ = &bar_msgs;
        let has_view_icon = descendants(bar.header.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Image>().ok())
            .any(|img| {
                matches!(
                    img.icon_name().as_deref(),
                    Some("view-grid-symbolic" | "view-list-symbolic")
                )
            });
        assert!(!has_view_icon, "header bar must not have view toggle");
        let has_toggle_tip = descendants(bar.header.upcast_ref())
            .into_iter()
            .any(|w| w.tooltip_text().as_deref() == Some("一覧表示切替"));
        assert!(!has_toggle_tip);

        let _css = super::helpers::ScopedCss::load();
        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.show(false, false, &[], None, &[], None);
        pump_layout();

        let menu = named(&items.root, "items-view-menu");
        let badge = named(&items.root, "items-size-badge");
        let toggle = named(&items.root, "items-view-toggle")
            .downcast::<gtk::Button>()
            .unwrap();
        let slider = named(&items.root, "items-size-slider")
            .downcast::<gtk::Scale>()
            .unwrap();
        let icon = named(&items.root, "items-size-icon")
            .downcast::<gtk::Image>()
            .unwrap();
        let label = named(&items.root, "items-size-label")
            .downcast::<gtk::Label>()
            .unwrap();
        assert!(crate::pump_until(Duration::from_secs(2), || {
            (items.root.width() - 900).abs() <= 2
                && badge
                    .compute_bounds(&items.root)
                    .is_some_and(|r| r.width() > 0.0)
        }));
        assert_eq!(icon.icon_name().as_deref(), Some("user-home-symbolic"));
        assert_eq!(label.label(), CardSize::IconLarge.compact_label());
        let menu_bounds_icon = menu.compute_bounds(&items.root).unwrap();
        let badge_bounds = badge.compute_bounds(&items.root).unwrap();
        let slider_rect = slider.compute_bounds(&items.root).unwrap();
        let track_start = slider_rect.x() + 10.0;
        let track_span = (slider_rect.width() - 20.0).max(1.0);
        let grid_mid_x = track_start + track_span * (4.5 / 8.0);
        let badge_mid_x = badge_bounds.x() + badge_bounds.width() * 0.5;
        assert!(
            (grid_mid_x - badge_mid_x).abs() <= 4.0,
            "slider={slider_rect:?} grid_mid={grid_mid_x} badge={badge_bounds:?}"
        );
        assert!(
            badge_bounds.y() >= menu_bounds_icon.y() + 2.0,
            "menu={menu_bounds_icon:?} badge={badge_bounds:?}"
        );
        assert!(
            badge_bounds.y() + badge_bounds.height() <= slider_rect.y() + 21.0,
            "slider={slider_rect:?} badge={badge_bounds:?}"
        );
        let toggle_rect = toggle.compute_bounds(&items.root).unwrap();
        assert!(
            slider_rect.x() + slider_rect.width() <= toggle_rect.x() + 0.5,
            "slider={slider_rect:?} toggle={toggle_rect:?}"
        );

        toggle.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(m, Msg::ToggleView)));

        let adj = slider.adjustment();
        assert_eq!(adj.upper() as usize, 8);
        slider.set_value(8.0);
        pump_once();
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetGridCardSize(CardSize::Thumb1))));
        assert_eq!(
            icon.icon_name().as_deref(),
            Some("folder-pictures-symbolic")
        );
        assert_eq!(label.label(), CardSize::Thumb1.compact_label());
        let menu_bounds_thumb = menu.compute_bounds(&items.root).unwrap();
        assert!(
            (menu_bounds_icon.height() - menu_bounds_thumb.height()).abs()
                <= 0.5,
            "icon={menu_bounds_icon:?} thumb={menu_bounds_thumb:?}"
        );

        items.set_grid_size(CardSize::Thumb2);
        items.set_list_size(CardSize::IconMedium);
        items.show(true, false, &[], None, &[], None);
        pump_layout();
        assert_eq!(slider.adjustment().upper() as usize, 7);
        assert_eq!(slider.value() as usize, 1);
        assert_eq!(icon.icon_name().as_deref(), Some("user-home-symbolic"));
        assert_eq!(label.label(), CardSize::IconMedium.compact_label());
        let slider_list_rect = slider.compute_bounds(&items.root).unwrap();
        let badge_list_rect = badge.compute_bounds(&items.root).unwrap();
        let list_mid_x = slider_list_rect.x()
            + 10.0
            + (slider_list_rect.width() - 20.0).max(1.0) * (4.0 / 7.0);
        let badge_list_mid_x =
            badge_list_rect.x() + badge_list_rect.width() * 0.5;
        assert!(
            (list_mid_x - badge_list_mid_x).abs() <= 4.0,
            "slider={slider_list_rect:?} badge={badge_list_rect:?}"
        );

        slider.set_value(5.0);
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetListCardSize(CardSize::Thumb4))));

        items.show(false, false, &[], None, &[], None);
        pump_layout();
        assert_eq!(slider.adjustment().upper() as usize, 8);
        assert_eq!(slider.value() as usize, 7);
        assert_eq!(
            icon.icon_name().as_deref(),
            Some("folder-pictures-symbolic")
        );
        assert_eq!(label.label(), CardSize::Thumb2.compact_label());
    });
}

#[test]
fn ui_prefs_persists_view_mode_independent_sizes_and_columns() {
    let dir = TempHome::new("prefs-view-menu");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(!store.data.list_view);
    assert!(!store.data.view_menu_collapsed);
    assert_eq!(store.data.grid_card_size, CardSize::IconLarge);
    assert_eq!(store.data.list_card_size, CardSize::IconLarge);
    assert_eq!(store.data.item_icon_mode, ItemIconMode::Default);
    assert_eq!(
        store.data.list_columns,
        vec!["name", "size", "mtime", "parentdir"]
    );

    store.set_list_view(true).unwrap();
    store.set_view_menu_collapsed(true).unwrap();
    store.set_grid_card_size(CardSize::Thumb1).unwrap();
    store.set_list_card_size(CardSize::Thumb3).unwrap();
    store
        .set_item_icon_mode(ItemIconMode::ByType("status".into()))
        .unwrap();
    store
        .set_list_columns(vec![
            "status".into(),
            "name".into(),
            "project".into(),
            "status".into(),
        ])
        .unwrap();

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert!(reloaded.data.list_view);
    assert!(reloaded.data.view_menu_collapsed);
    assert_eq!(reloaded.data.grid_card_size, CardSize::Thumb1);
    assert_eq!(reloaded.data.list_card_size, CardSize::Thumb3);
    assert_eq!(
        reloaded.data.item_icon_mode,
        ItemIconMode::ByType("status".into())
    );
    assert_eq!(
        reloaded.data.list_columns,
        vec!["name", "status", "project"]
    );

    store.set_item_icon_mode(ItemIconMode::Top).unwrap();
    let reloaded_top = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    assert_eq!(reloaded_top.data.item_icon_mode, ItemIconMode::Top);

    store.set_list_card_size(CardSize::Thumb1).unwrap();
    assert_eq!(store.data.list_card_size, CardSize::Thumb2);
}

#[test]
fn view_menu_toggles_manually_at_fixed_right_position_without_overlap() {
    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let (items, ov, seen, db) = setup_items();
        let _win = crate::test_window(600, 340, &ov);
        let mut res = db.items("*:*").unwrap();
        res.truncate(100);
        items.set_items(&res, false);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let menu = named(&items.root, "items-view-menu");
        let controls = named(&items.root, "items-view-menu-controls");
        let badge = named(&items.root, "items-size-badge");
        let mini_slider = named(&items.root, "items-view-menu-mini-slider")
            .downcast::<gtk::DrawingArea>()
            .unwrap();
        let toggle = named(&items.root, "items-view-menu-toggle")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!has_named(&items.root, "items-view-menu-expand"));
        assert!(controls.is_visible());
        assert!(badge.is_visible());
        assert!(!mini_slider.is_visible());
        assert!(!mini_slider.can_target());
        let chevron = toggle
            .child()
            .and_downcast::<gtk::DrawingArea>()
            .expect("open toggle must use DrawingArea chevron");
        assert_eq!(chevron.widget_name(), "items-view-menu-chevron");
        assert_eq!(chevron.content_width(), 32);
        assert_eq!(chevron.content_height(), 10);

        let grid = named(&items.root, "items-grid-view");
        let scroller = find_scroller(&grid);
        let vadj = scroller.vadjustment();
        assert!(
            crate::pump_until(Duration::from_secs(3), || {
                vadj.upper() > vadj.page_size() + 240.0
            }),
            "upper={} page={}",
            vadj.upper(),
            vadj.page_size()
        );
        vadj.set_value(120.0);
        pump_once();
        assert!(controls.is_visible(), "scroll must not auto-collapse bar");

        assert!(
            crate::pump_until(Duration::from_secs(2), || {
                (items.root.width() - 600).abs() <= 2
                    && menu
                        .compute_bounds(&items.root)
                        .is_some_and(|r| r.height() > 30.0)
            }),
            "width={} menu={:?}",
            items.root.width(),
            menu.compute_bounds(&items.root)
        );
        let menu_rect = menu.compute_bounds(&items.root).unwrap();
        let scroller_rect = scroller.compute_bounds(&items.root).unwrap();
        assert!(
            menu_rect.y() + menu_rect.height() <= scroller_rect.y() + 0.5,
            "menu_rect={menu_rect:?} scroller_rect={scroller_rect:?}"
        );
        let open_bounds = toggle.compute_bounds(&items.root).unwrap();
        assert!(open_bounds.width() >= 56.0, "open={open_bounds:?}");

        drain(&seen);
        toggle.emit_clicked();
        assert!(
            crate::pump_until(Duration::from_secs(2), || {
                menu.compute_bounds(&items.root)
                    .is_some_and(|r| r.height() <= 10.0)
            }),
            "open={menu_rect:?} closed={:?}",
            menu.compute_bounds(&items.root)
        );
        assert!(!controls.is_visible());
        assert!(!badge.is_visible());
        assert!(mini_slider.is_visible());
        assert_eq!(mini_slider.content_height(), 7);
        let chevron_after = toggle
            .child()
            .and_downcast::<gtk::DrawingArea>()
            .expect("collapsed toggle must keep same DrawingArea chevron");
        assert_eq!(chevron_after, chevron);
        assert_eq!(chevron_after.content_width(), 32);
        assert_eq!(chevron_after.content_height(), 6);
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetViewMenuCollapsed(true))));

        let closed_bounds = toggle.compute_bounds(&items.root).unwrap();
        assert!(closed_bounds.width() >= 56.0, "closed={closed_bounds:?}");
        assert!(
            (open_bounds.x() - closed_bounds.x()).abs() <= 1.0,
            "open={open_bounds:?} closed={closed_bounds:?}"
        );
        let menu_rect2 = menu.compute_bounds(&items.root).unwrap();
        assert!(
            menu_rect2.height() <= menu_rect.height() * 0.35
                && menu_rect2.height() <= 10.0,
            "open={menu_rect:?} closed={menu_rect2:?}"
        );
        let scroller_rect2 = scroller.compute_bounds(&items.root).unwrap();
        assert!(
            menu_rect2.y() + menu_rect2.height() <= scroller_rect2.y() + 0.5,
            "menu_rect2={menu_rect2:?} scroller_rect2={scroller_rect2:?}"
        );

        toggle.emit_clicked();
        assert!(
            crate::pump_until(Duration::from_secs(2), || {
                menu.compute_bounds(&items.root)
                    .is_some_and(|r| r.height() > 30.0)
            }),
            "re-expanded={:?}",
            menu.compute_bounds(&items.root)
        );
        assert!(controls.is_visible());
        assert!(badge.is_visible());
        assert!(!mini_slider.is_visible());
        assert_eq!(chevron.content_width(), 32);
        assert_eq!(chevron.content_height(), 10);
        let bar_msgs = drain(&seen);
        assert!(bar_msgs
            .iter()
            .any(|m| matches!(m, Msg::SetViewMenuCollapsed(false))));

        // Clicking left side of expanded bar does not collapse it.
        let emit_bar_click = |bar: &gtk::Widget, x: f64, y: f64| {
            let ctrls = bar.observe_controllers();
            let click = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|obj| {
                    let g = obj.downcast::<gtk::GestureClick>().ok()?;
                    (g.button() == gdk::BUTTON_PRIMARY).then_some(g)
                })
                .expect("menu bar must have primary GestureClick");
            click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
            click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
        };
        drain(&seen);
        emit_bar_click(&menu, 8.0, 4.0);
        assert!(controls.is_visible());
        assert!(drain(&seen).is_empty());

        // Collapse again and expand by clicking the left side of the bar.
        toggle.emit_clicked();
        assert!(crate::pump_until(Duration::from_secs(2), || {
            menu.compute_bounds(&items.root)
                .is_some_and(|r| r.height() <= 10.0)
        }));
        drain(&seen);
        emit_bar_click(&menu, 8.0, 3.0);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            menu.compute_bounds(&items.root)
                .is_some_and(|r| r.height() > 30.0)
        }));
        assert!(controls.is_visible());
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetViewMenuCollapsed(false))));
    });
}

#[test]
fn card_tag_icons_follow_size_limits_and_sync_with_favorites() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("card-tag-icons");
        let (items, ov, _, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);

        let mut item = file_item(9001, "/tmp", "tagged.txt", false);
        for (ty, val) in [
            ("status", "todo"),
            ("project", "alpha"),
            ("album", "winter"),
            ("topic", "rust"),
            ("mood", "calm"),
        ] {
            item.tags.push(TypedTag::new(ty, val), Origin::User);
        }
        items.set_items(std::slice::from_ref(&item), false);
        items.set_grid_size(CardSize::IconLarge);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let card = find_card(&items.root, item.id);
        assert!(has_named(&card, "card-tag-divider"));
        let icons = find_class(&card, "card-tag-icon");
        assert_eq!(icons.len(), 4);
        assert!(icons.iter().all(|w| w.cursor().is_none()));
        assert_eq!(icons[0].tooltip_text().as_deref(), Some("status:todo"));
        let identicon_px: Vec<i32> = icons
            .iter()
            .filter_map(|w| w.downcast_ref::<gtk::Image>())
            .filter(|img| img.has_css_class("identicon"))
            .map(gtk::Image::pixel_size)
            .collect();
        assert!(!identicon_px.is_empty());
        assert!(identicon_px.iter().all(|&px| px == 15), "{identicon_px:?}");

        let mut favs = FavoritesStore::load(dir.to_path_buf()).unwrap();
        favs.set_query_symbol("status:todo", "🚀").unwrap();
        items.set_favorites(&favs);
        pump_once();
        let card = find_card(&items.root, item.id);
        let icons = find_class(&card, "card-tag-icon");
        let labels: Vec<String> = descendants(&icons[0])
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.label().to_string())
            .collect();
        assert!(labels.contains(&"🚀".to_string()));

        items.set_grid_size(CardSize::IconMedium);
        pump_once();
        let card = find_card(&items.root, item.id);
        assert_eq!(find_class(&card, "card-tag-icon").len(), 2);

        items.set_grid_size(CardSize::IconSmall);
        pump_once();
        let card = find_card(&items.root, item.id);
        assert!(!has_named(&card, "card-tag-divider"));
        assert_eq!(find_class(&card, "card-tag-icon").len(), 0);

        items.set_grid_size(CardSize::Thumb4);
        pump_once();
        let card = find_card(&items.root, item.id);
        assert_eq!(find_class(&card, "card-tag-icon").len(), 4);

        let mut one_user = file_item(9002, "/tmp", "one_user.txt", false);
        one_user
            .tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        let no_user = file_item(9003, "/tmp", "no_user.txt", false);
        items.set_items(&[one_user.clone(), no_user.clone()], false);
        items.set_grid_size(CardSize::IconLarge);
        pump_once();
        let one_icons =
            find_class(&find_card(&items.root, one_user.id), "card-tag-icon");
        assert_eq!(one_icons.len(), 4);
        assert_eq!(one_icons[0].tooltip_text().as_deref(), Some("status:todo"));
        assert_eq!(
            find_class(&find_card(&items.root, no_user.id), "card-tag-icon")
                .len(),
            4
        );

        items.set_grid_size(CardSize::IconMedium);
        pump_once();
        assert_eq!(
            find_class(&find_card(&items.root, one_user.id), "card-tag-icon")
                .len(),
            2
        );

        items.set_grid_size(CardSize::IconSmall);
        pump_once();
        assert_eq!(
            find_class(&find_card(&items.root, one_user.id), "card-tag-icon")
                .len(),
            0
        );
    });
}

#[test]
fn thumbnails_load_serially_for_image_text_note_dir_without_upscaling() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("thumbs-integration");
        let img_path = dir.join("big.png");
        write_solid_png(&img_path, 900, 600);
        let txt_path = dir.join("readme.txt");
        fs::write(&txt_path, "first line\nsecond line\n").unwrap();
        let sub_dir = dir.join("folder");
        fs::create_dir_all(&sub_dir).unwrap();
        fs::write(sub_dir.join("inner.txt"), "x").unwrap();

        let dir_str = dir.to_string_lossy().to_string();
        let img_item = file_item(1, &dir_str, "big.png", false);
        let txt_item = file_item(2, &dir_str, "readme.txt", false);
        let dir_item = file_item(3, &dir_str, "folder", true);
        let gz_path = dir.join("memo.txt.gz");
        crate::test_support::write_gz(&gz_path, "note line 1\nnote line 2");
        let mut note_item = Item::new_empty(ItemId::Stored(4), ItemKind::File);
        note_item.tags.push(
            TypedTag::new(SType::Itemfile, gz_path.to_string_lossy().as_ref()),
            Origin::File,
        );
        note_item
            .tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);

        let (items, ov, _, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.set_items(
            &[
                img_item.clone(),
                txt_item.clone(),
                dir_item.clone(),
                note_item.clone(),
            ],
            false,
        );
        items.set_grid_size(CardSize::Thumb6);
        items.show(false, false, &[], None, &[], None);

        let ready = crate::pump_until(Duration::from_secs(2), || {
            let c1 = find_card(&items.root, img_item.id);
            let c2 = find_card(&items.root, txt_item.id);
            let c3 = find_card(&items.root, dir_item.id);
            let c4 = find_card(&items.root, note_item.id);
            let has_pic = !descendants(&c1)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Picture>().ok())
                .collect::<Vec<_>>()
                .is_empty();
            has_pic
                && !find_class(&c2, "thumb-text-preview").is_empty()
                && !find_class(&c3, "thumb-dir-preview").is_empty()
                && !find_class(&c4, "thumb-text-preview").is_empty()
        });
        assert!(ready, "all four thumbnail kinds must render asynchronously");

        let small_pic = descendants(&find_card(&items.root, img_item.id))
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Picture>().ok())
            .unwrap();
        assert_eq!(small_pic.content_fit(), gtk::ContentFit::Contain);
        let small_tex_w = small_pic
            .paintable()
            .map(|p| p.intrinsic_width())
            .unwrap_or(0);
        assert!(small_tex_w > 0 && small_tex_w < 900, "w={small_tex_w}");

        items.set_grid_size(CardSize::Thumb1);
        let upsized = crate::pump_until(Duration::from_secs(2), || {
            let c1 = find_card(&items.root, img_item.id);
            descendants(&c1)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Picture>().ok())
                .and_then(|p| p.paintable())
                .is_some_and(|p| p.intrinsic_width() > small_tex_w)
        });
        assert!(upsized, "larger card size must decode higher resolution");

        items.set_list_size(CardSize::Thumb4);
        items.show(true, false, &[], None, &[], None);
        let list_ready = crate::pump_until(Duration::from_secs(2), || {
            let col = named(&items.root, "items-column-view");
            descendants(&col)
                .into_iter()
                .any(|w| w.is::<gtk::Picture>())
        });
        assert!(list_ready, "column view must also render thumbnails");
    });
}

#[test]
fn list_view_supports_custom_type_columns() {
    crate::on_gtk_thread(|| {
        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        let mut item = file_item(50, "/tmp", "task.rs", false);
        item.tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        items.set_items(std::slice::from_ref(&item), false);
        items.set_list_columns(&[
            "name".into(),
            "status".into(),
            "size".into(),
        ]);
        items.show(true, false, &[], None, &[], None);
        pump_once();

        let col_view = named(&items.root, "items-column-view")
            .downcast::<gtk::ColumnView>()
            .unwrap();
        let col_ids: Vec<String> = (0..col_view.columns().n_items())
            .filter_map(|i| col_view.columns().item(i))
            .filter_map(|o| o.downcast::<gtk::ColumnViewColumn>().ok())
            .filter_map(|c| c.id().map(|s| s.to_string()))
            .collect();
        assert_eq!(col_ids, vec!["name", "status", "size"]);

        let has_todo = descendants(col_view.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .any(|l| l.label() == "todo");
        assert!(has_todo, "custom status column must render tag value");

        let cols_btn = named(&items.root, "items-columns-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        cols_btn.emit_clicked();
        pump_once();

        let remove_btn = descendants(ov.upcast_ref())
            .into_iter()
            .find(|w| w.widget_name() == "col-remove-status")
            .and_downcast::<gtk::Button>()
            .expect("remove button for custom column must exist");
        remove_btn.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(m, Msg::SetListColumns(c) if c == &vec!["name", "size"])
        }));
    });
}

#[test]
fn item_cards_keep_uniform_size_across_long_text_dir_image_and_untagged() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("uniform-card-sizes");
        let img_path = dir.join("photo.png");
        write_solid_png(&img_path, 900, 600);
        let txt_path = dir.join("long.txt");
        let long_body = (1..=20)
            .map(|i| format!("line {i}: long text preview line content"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&txt_path, long_body).unwrap();
        let sub_dir = dir.join("many_entries");
        fs::create_dir_all(&sub_dir).unwrap();
        for i in 1..=8 {
            fs::write(sub_dir.join(format!("file_{i}_long_name.txt")), "x")
                .unwrap();
        }

        let dir_str = dir.to_string_lossy().to_string();
        let mut img_item = file_item(11, &dir_str, "photo.png", false);
        img_item
            .tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        let txt_item = file_item(12, &dir_str, "long.txt", false);
        let dir_item = file_item(13, &dir_str, "many_entries", true);
        let mut untagged = Item::new_empty(ItemId::Stored(14), ItemKind::Item);
        untagged.tags.push(
            TypedTag::new(
                SType::Name,
                "very_long_name_without_user_tags_to_test_card_uniformity",
            ),
            Origin::Builtin,
        );

        let (items, ov, _, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        let all = vec![
            img_item.clone(),
            txt_item.clone(),
            dir_item.clone(),
            untagged.clone(),
        ];
        items.set_items(&all, false);
        items.set_grid_size(CardSize::Thumb6);
        items.show(false, false, &[], None, &[], None);

        let ready = crate::pump_until(Duration::from_secs(2), || {
            let c1 = find_card(&items.root, img_item.id);
            let c2 = find_card(&items.root, txt_item.id);
            let c3 = find_card(&items.root, dir_item.id);
            let has_pic =
                descendants(&c1).into_iter().any(|w| w.is::<gtk::Picture>());
            has_pic
                && !find_class(&c2, "thumb-text-preview").is_empty()
                && !find_class(&c3, "thumb-dir-preview").is_empty()
        });
        assert!(ready, "thumbnails must finish loading");
        pump_once();

        let thumb_sizes: Vec<(i32, i32)> = all
            .iter()
            .map(|it| {
                let c = find_card(&items.root, it.id);
                (c.width(), c.height())
            })
            .collect();
        assert!(thumb_sizes[0].0 > 0 && thumb_sizes[0].1 > 0);
        for pair in &thumb_sizes {
            assert_eq!(pair, &thumb_sizes[0], "all={thumb_sizes:?}");
        }

        items.set_grid_size(CardSize::IconLarge);
        pump_once();
        let icon_sizes: Vec<(i32, i32)> = all
            .iter()
            .map(|it| {
                let c = find_card(&items.root, it.id);
                (c.width(), c.height())
            })
            .collect();
        assert!(icon_sizes[0].0 > 0 && icon_sizes[0].1 > 0);
        for pair in &icon_sizes {
            assert_eq!(pair, &icon_sizes[0], "all={icon_sizes:?}");
        }
    });
}

#[test]
fn icon_small_cards_omit_title_and_show_name_tooltip() {
    crate::on_gtk_thread(|| {
        let long_name =
            "very_long_filename_without_prefix_or_ellipsis_check.txt";
        let short_item = file_item(201, "/tmp", "a.txt", false);
        let long_item = file_item(202, "/tmp", long_name, false);

        let (items, ov, _, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.set_grid_size(CardSize::IconSmall);
        items.set_items(&[short_item.clone(), long_item.clone()], false);
        items.show(false, false, &[], None, &[], None);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            find_card(&items.root, short_item.id).width() > 0
                && find_card(&items.root, long_item.id).width() > 0
        }));

        let c_short = find_card(&items.root, short_item.id);
        let c_long = find_card(&items.root, long_item.id);
        assert_eq!(c_short.width(), c_long.width());
        assert!(
            c_short.width() >= 56 && c_short.width() <= 64,
            "small card width should be compact near 56px, got {}",
            c_short.width()
        );

        for (card, expected) in [(c_short, "a.txt"), (c_long, long_name)] {
            assert!(!has_named(&card, "item-card-title"));
            assert_eq!(card.tooltip_text().as_deref(), Some(expected));
        }

        items.set_grid_size(CardSize::IconMedium);
        pump_once();
        let c_med = find_card(&items.root, short_item.id);
        assert!(has_named(&c_med, "item-card-title"));
        assert!(c_med.tooltip_text().is_none());
    });
}

#[test]
fn ctrl_wheel_steps_item_size_continuously_and_inverts_in_list_mode() {
    crate::on_gtk_thread(|| {
        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let stack = named(&items.root, "items-view-stack");
        let ctrls = stack.observe_controllers();
        let has_capture_scroll = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .filter_map(|c| c.downcast::<gtk::EventControllerScroll>().ok())
            .any(|sc| sc.propagation_phase() == gtk::PropagationPhase::Capture);
        assert!(has_capture_scroll);

        let icon = named(&items.root, "items-size-icon")
            .downcast::<gtk::Image>()
            .unwrap();
        let label = named(&items.root, "items-size-label")
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(icon.icon_name().as_deref(), Some("user-home-symbolic"));
        assert_eq!(label.label(), CardSize::IconLarge.compact_label());

        assert!(items.step_size_by_wheel(1));
        assert_eq!(
            icon.icon_name().as_deref(),
            Some("folder-pictures-symbolic")
        );
        assert_eq!(label.label(), CardSize::Thumb6.compact_label());
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetGridCardSize(CardSize::Thumb6))));

        assert!(items.step_size_by_wheel(-1));
        assert_eq!(label.label(), CardSize::IconLarge.compact_label());
        assert!(items.step_size_by_wheel(-1));
        assert_eq!(label.label(), CardSize::IconMedium.compact_label());
        assert!(items.step_size_by_wheel(-1));
        assert_eq!(label.label(), CardSize::IconSmall.compact_label());
        drain(&seen);

        // Crossing Grid IconSmall downward enters List IconSmall.
        assert!(items.step_size_by_wheel(-1));
        assert_eq!(label.label(), CardSize::IconSmall.compact_label());
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetListCardSize(CardSize::IconSmall))));
        assert!(msgs.iter().any(|m| matches!(m, Msg::ToggleView)));

        // Inside List mode, same downward wheel grows size up to Thumb2.
        assert!(items.step_size_by_wheel(-1));
        assert_eq!(label.label(), CardSize::IconMedium.compact_label());
        for expected in [
            CardSize::IconLarge,
            CardSize::Thumb6,
            CardSize::Thumb5,
            CardSize::Thumb4,
            CardSize::Thumb3,
            CardSize::Thumb2,
        ] {
            assert!(items.step_size_by_wheel(-1));
            assert_eq!(label.label(), expected.compact_label());
        }
        assert!(!items.step_size_by_wheel(-1));
        assert_eq!(label.label(), CardSize::Thumb2.compact_label());

        // Wheel up shrinks in List mode and crosses back to Grid IconSmall.
        drain(&seen);
        assert!(items.step_size_by_wheel(1));
        assert_eq!(label.label(), CardSize::Thumb3.compact_label());
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetListCardSize(CardSize::Thumb3))));

        for _ in 0..6 {
            assert!(items.step_size_by_wheel(1));
        }
        assert_eq!(label.label(), CardSize::IconSmall.compact_label());
        drain(&seen);

        assert!(items.step_size_by_wheel(1));
        assert_eq!(label.label(), CardSize::IconSmall.compact_label());
        let msgs = drain(&seen);
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Msg::SetGridCardSize(CardSize::IconSmall))));
        assert!(msgs.iter().any(|m| matches!(m, Msg::ToggleView)));
    });
}

#[test]
fn text_thumbnail_increases_visible_lines_when_card_grows() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("text-thumb-multiline");
        let txt_path = dir.join("multi.txt");
        let body: String = (1..=30)
            .map(|i| format!("line {i:02}: multiline thumbnail check"))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&txt_path, body).unwrap();

        let dir_str = dir.to_string_lossy().to_string();
        let txt_item = file_item(301, &dir_str, "multi.txt", false);

        let (items, ov, _, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.set_items(std::slice::from_ref(&txt_item), false);
        items.set_grid_size(CardSize::Thumb6);
        items.show(false, false, &[], None, &[], None);

        assert!(crate::pump_until(Duration::from_secs(2), || {
            let card = find_card(&items.root, txt_item.id);
            !find_class(&card, "thumb-text-line").is_empty()
        }));
        let text_line_count = |root: &gtk::Widget| -> usize {
            find_class(root, "thumb-text-line")
                .first()
                .and_then(|w| w.downcast_ref::<gtk::Label>())
                .map(|lbl| lbl.text().lines().count())
                .unwrap_or(0)
        };
        let small_lines = text_line_count(&find_card(&items.root, txt_item.id));

        items.set_grid_size(CardSize::Thumb1);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            let card = find_card(&items.root, txt_item.id);
            text_line_count(&card) > small_lines
        }));
    });
}

fn right_click_card(card: &gtk::Widget) {
    let cell = card.parent().expect("card must sit inside cell overlay");
    let ctrls = cell.observe_controllers();
    let click = (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .filter_map(|o| o.downcast::<gtk::GestureClick>().ok())
        .find(|g| g.button() == gdk::BUTTON_SECONDARY)
        .expect("secondary click gesture on item cell must exist");
    click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
}

#[test]
fn item_card_context_menu_switches_icon_mode_with_left_indicator() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("icon-mode-panel");
        let mut favs = FavoritesStore::load(dir.to_path_buf()).unwrap();
        favs.set_query_symbol("status:todo", "🚀").unwrap();

        let mut tagged = file_item(401, "/tmp", "tagged.txt", false);
        tagged
            .tags
            .push(TypedTag::new("status", "todo"), Origin::User);
        let untagged = file_item(402, "/tmp", "plain.txt", false);
        let folder = file_item(403, "/tmp", "subdir", true);

        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.set_favorites(&favs);
        items.set_items(
            &[tagged.clone(), untagged.clone(), folder.clone()],
            false,
        );
        items.set_grid_size(CardSize::IconLarge);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        // Normal item right-click menu omits "削除" and shows icon actions.
        let card = find_card(&items.root, tagged.id);
        right_click_card(&card);
        pump_once();

        let menu_labels: Vec<String> = descendants(ov.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .filter_map(|b| b.label().map(|s| s.to_string()))
            .collect();
        assert!(!menu_labels.iter().any(|l| l == "削除"), "{menu_labels:?}");

        let edit_btn = named(&ov, "item-icon-edit-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            edit_btn.label().as_deref(),
            Some("「ファイル」のアイコンを変更")
        );

        let entry_btn = named(&ov, "item-icon-mode-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            entry_btn.label().as_deref(),
            Some("アイコン種類: デフォルト ▸")
        );
        entry_btn.emit_clicked();
        pump_once();

        let panel = named(&ov, "item-icon-mode-panel");
        let default_row = named(&panel, "item-icon-mode-default");
        let top_row = named(&panel, "item-icon-mode-top");
        assert_eq!(
            named(&default_row, "item-icon-mode-indicator").opacity(),
            1.0
        );
        assert_eq!(named(&top_row, "item-icon-mode-indicator").opacity(), 0.0);

        // User-defined Types (e.g. status) come before system Types (e.g. size).
        let mode_keys: Vec<String> = descendants(&panel)
            .into_iter()
            .filter_map(|w| {
                w.widget_name()
                    .as_str()
                    .strip_prefix("item-icon-mode-type:")
                    .map(str::to_string)
            })
            .collect();
        let status_pos = mode_keys
            .iter()
            .position(|k| k == "status")
            .expect("status type must exist");
        if let Some(removed_pos) =
            mode_keys.iter().position(|k| k == "removed_file")
        {
            assert!(status_pos < removed_pos, "{mode_keys:?}");
        }

        // Customize Folder default icon via right-click -> picker.
        let folder_card = find_card(&items.root, folder.id);
        right_click_card(&folder_card);
        pump_once();
        let folder_edit_btn = named(&ov, "item-icon-edit-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            folder_edit_btn.label().as_deref(),
            Some("「フォルダ」のアイコンを変更")
        );
        folder_edit_btn.emit_clicked();
        pump_once();
        drain(&seen);
        let sym_entry =
            named(&ov, "icon-symbol").downcast::<gtk::Entry>().unwrap();
        sym_entry.set_text("📁");
        sym_entry.emit_activate();
        pump_once();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(
                m,
                Msg::SetDefaultItemSymbol(DefaultItemKind::Folder, s) if s == "📁"
            )
        }));

        let mut defaults = BTreeMap::new();
        defaults
            .insert("folder".to_string(), DefaultItemIcon::Symbol("📁".into()));
        items.set_default_item_icons(&defaults);
        pump_once();
        let folder_icon =
            named(&find_card(&items.root, folder.id), "item-main-icon")
                .downcast::<gtk::Label>()
                .expect("customized folder card must show symbol icon");
        assert_eq!(folder_icon.label(), "📁");

        // Resetting Folder icon returns to built-in default message.
        right_click_card(&find_card(&items.root, folder.id));
        pump_once();
        named(&ov, "item-icon-edit-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump_once();
        drain(&seen);
        named(&ov, "icon-default")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump_once();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(m, Msg::SetDefaultItemIcon(DefaultItemKind::Folder, None))
        }));

        // Switch mode to Type: status via filtered selection panel.
        right_click_card(&find_card(&items.root, tagged.id));
        pump_once();
        named(&ov, "item-icon-mode-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump_once();
        let panel = named(&ov, "item-icon-mode-panel");
        let search = named(&panel, "item-icon-mode-search")
            .downcast::<gtk::SearchEntry>()
            .unwrap();
        search.set_text("status");
        pump_once();
        assert!(!has_named(&panel, "item-icon-mode-top"));
        let status_row = named(&panel, "item-icon-mode-type:status")
            .downcast::<gtk::Button>()
            .unwrap();
        status_row.emit_clicked();
        pump_once();

        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(m, Msg::SetItemIconMode(ItemIconMode::ByType(t)) if t == "status")
        }));

        items.set_icon_mode(ItemIconMode::ByType("status".into()));
        pump_once();
        let tagged_card = find_card(&items.root, tagged.id);
        let tagged_icon = named(&tagged_card, "item-main-icon")
            .downcast::<gtk::Label>()
            .expect("tagged item must use custom symbol tag icon");
        assert_eq!(tagged_icon.label(), "🚀");

        // In ByType("status"), right-clicking tagged card edits `status:todo`.
        right_click_card(&tagged_card);
        pump_once();
        let tag_edit_btn = named(&ov, "item-icon-edit-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            tag_edit_btn.label().as_deref(),
            Some("「status:todo」のアイコンを変更")
        );
        tag_edit_btn.emit_clicked();
        pump_once();
        drain(&seen);
        named(&ov, "icon-default")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump_once();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(
                m,
                Msg::LeftPane(LeftPaneMsg::SetQueryIcon(q, None))
                    if q == "status:todo"
            )
        }));

        let plain_card = find_card(&items.root, untagged.id);
        let plain_icon = named(&plain_card, "item-main-icon")
            .downcast::<gtk::Image>()
            .expect("untagged item must fall back to default icon");
        assert_eq!(
            plain_icon.icon_name().as_deref(),
            Some("text-x-generic-symbolic")
        );

        items.show(true, false, &[], None, &[], None);
        let has_list_icons = crate::pump_until(Duration::from_secs(2), || {
            let col_view = named(&items.root, "items-column-view");
            let labels: Vec<String> = find_class(&col_view, "item-main-icon")
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .map(|l| l.label().to_string())
                .collect();
            labels.contains(&"🚀".to_string())
                && labels.contains(&"📁".to_string())
        });
        assert!(
            has_list_icons,
            "list view must apply tag and default item icons"
        );
    });
}

#[test]
fn thumb_size_context_menu_switches_per_kind_display_type_between_thumb_and_icon(
) {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("thumb-display-mode-menu");
        let img_path = dir.join("cat.png");
        write_solid_png(&img_path, 64, 64);
        let txt_path = dir.join("main.rs");
        fs::write(&txt_path, "fn main() {}\n").unwrap();

        let img_item = file_item(501, &dir.to_string_lossy(), "cat.png", false);
        let txt_item = file_item(502, &dir.to_string_lossy(), "main.rs", false);
        let tag_item = crate::focus::model::virtual_tag_item(
            &crate::domain::tags::parse_tag("status:todo").unwrap(),
        );

        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.set_items(
            &[img_item.clone(), txt_item.clone(), tag_item.clone()],
            false,
        );
        items.set_grid_size(CardSize::IconLarge);
        items.show(false, false, &[], None, &[], None);
        pump_layout();

        // Non-thumbnail size must omit display-type submenu.
        right_click_card(&find_card(&items.root, img_item.id));
        pump_layout();
        assert!(!has_named(&ov, "item-thumb-display-menu-btn"));

        // Thumbnail size shows per-kind display-type submenu for thumbable items.
        items.set_grid_size(CardSize::Thumb4);
        pump_layout();

        right_click_card(&find_card(&items.root, img_item.id));
        pump_layout();
        let btn = named(&ov, "item-thumb-display-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            btn.label().as_deref(),
            Some("「画像」の表示タイプ: サムネイル ▸")
        );

        drain(&seen);
        btn.emit_clicked();
        pump_layout();
        let panel = named(&ov, "item-thumb-display-panel");
        let thumb_row = named(&panel, "item-thumb-display-thumbnail");
        let icon_row = named(&panel, "item-thumb-display-icon")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            named(&thumb_row, "item-thumb-display-indicator").opacity(),
            1.0
        );
        assert_eq!(
            named(&icon_row, "item-thumb-display-indicator").opacity(),
            0.0
        );
        icon_row.emit_clicked();
        pump_once();

        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(
                m,
                Msg::SetThumbDisplayMode(
                    ThumbItemKind::Image,
                    ThumbDisplayMode::Icon
                )
            )
        }));

        let before_req =
            find_class(&find_card(&items.root, img_item.id), "thumb-frame")
                .pop()
                .unwrap()
                .size_request();

        let mut modes = BTreeMap::new();
        modes.insert("image".to_string(), ThumbDisplayMode::Icon);
        items.set_thumb_display_modes(&modes);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            let txt_card = find_card(&items.root, txt_item.id);
            !find_class(&txt_card, "thumb-text-line").is_empty()
        }));

        let img_card = find_card(&items.root, img_item.id);
        let img_frame = find_class(&img_card, "thumb-frame").pop().unwrap();
        assert_eq!(img_frame.size_request(), before_req);
        assert!(has_named(&img_card, "item-main-icon"));
        assert!(descendants(&img_card)
            .into_iter()
            .all(|w| w.downcast::<gtk::Picture>().is_err()));

        let txt_card = find_card(&items.root, txt_item.id);
        assert!(!has_named(&txt_card, "item-main-icon"));

        right_click_card(&img_card);
        pump_layout();
        let updated_btn = named(&ov, "item-thumb-display-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            updated_btn.label().as_deref(),
            Some("「画像」の表示タイプ: アイコン ▸")
        );

        right_click_card(&find_card(&items.root, tag_item.id));
        pump_layout();
        assert!(!has_named(&ov, "item-thumb-display-menu-btn"));

        // List view at thumbnail size also shows display-type menu.
        items.set_list_size(CardSize::Thumb4);
        items.show(true, false, &[], None, &[], None);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            descendants(&named(&items.root, "items-column-view"))
                .into_iter()
                .any(|w| {
                    w.has_css_class("item-row")
                        && w.widget_name() == img_item.id.to_string()
                })
        }));
        let col_view = named(&items.root, "items-column-view");
        let img_row = descendants(&col_view)
            .into_iter()
            .find(|w| {
                w.has_css_class("item-row")
                    && w.widget_name() == img_item.id.to_string()
            })
            .unwrap();
        right_click_card(&img_row);
        pump_layout();
        let list_btn = named(&ov, "item-thumb-display-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(
            list_btn.label().as_deref(),
            Some("「画像」の表示タイプ: アイコン ▸")
        );
    });
}

#[test]
fn item_card_id_tab_shows_all_sizes_copies_and_omits_prefix() {
    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);

        let item =
            file_item(Origin::File.block_lo() + 42, "/tmp", "doc.txt", false);
        items.set_items(std::slice::from_ref(&item), false);
        items.set_grid_size(CardSize::IconLarge);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let card = find_card(&items.root, item.id);
        assert!(
            named(&items.root, "items-grid-view").has_css_class("items-grid")
        );
        assert!(!card.has_css_class("item-card-has-tab"));
        let title = named(&card, "item-card-title")
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(title.text(), "doc.txt");

        let card_overlay =
            card.parent().and_downcast::<gtk::Overlay>().unwrap();
        let tab = named(&card_overlay, "item-id-tab");
        assert!(tab.is_visible());
        assert!(!tab.has_css_class("item-id-tab-small"));
        assert!(!tab.has_css_class("item-id-tab-volatile"));
        assert!(tab.cursor().is_none());
        assert_eq!(tab.tooltip_text().as_deref(), Some("File(42)"));
        let large_icon = descendants(&tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .expect("item-id-tab must contain icon");
        assert!(large_icon.has_css_class("origin-id-icon"));
        assert_eq!(large_icon.pixel_size(), 14);
        assert!(!descendants(&tab)
            .into_iter()
            .any(|w| w.has_css_class("origin-id-num")));

        let assert_tab_inside = |label: &str| {
            let card = find_card(&items.root, item.id);
            assert!(!card.has_css_class("item-card-has-tab"));
            let card_overlay =
                card.parent().and_downcast::<gtk::Overlay>().unwrap();
            let tab = named(&card_overlay, "item-id-tab");
            let icon = named(&card, "item-main-icon");
            assert!(
                crate::pump_until(Duration::from_secs(2), || {
                    tab.compute_bounds(&card_overlay)
                        .is_some_and(|r| r.height() > 0.0)
                        && card
                            .compute_bounds(&card_overlay)
                            .is_some_and(|r| r.height() > 0.0)
                        && icon
                            .compute_bounds(&card_overlay)
                            .is_some_and(|r| r.height() > 0.0)
                }),
                "{label}: bounds unavailable"
            );
            let tab_rect = tab.compute_bounds(&card_overlay).unwrap();
            let card_rect = card.compute_bounds(&card_overlay).unwrap();
            let icon_rect = icon.compute_bounds(&card_overlay).unwrap();
            assert!(
                tab_rect.x() >= card_rect.x() + 0.5
                    && tab_rect.x() <= card_rect.x() + 3.0,
                "{label}: tab={tab_rect:?} card={card_rect:?}"
            );
            assert!(
                tab_rect.y() >= card_rect.y() + 0.5
                    && tab_rect.y() <= card_rect.y() + 3.0,
                "{label}: tab={tab_rect:?} card={card_rect:?}"
            );
            assert!(
                icon_rect.y() >= tab_rect.y() + tab_rect.height() - 1.0,
                "{label}: icon={icon_rect:?} tab={tab_rect:?}"
            );
        };
        assert_tab_inside("large-unselected");

        let ctrls = tab.observe_controllers();
        let click = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .find_map(|obj| {
                let g = obj.downcast::<gtk::GestureClick>().ok()?;
                (g.button() == gdk::BUTTON_PRIMARY).then_some(g)
            })
            .expect("item-id-tab must have primary GestureClick");
        drain(&seen);
        click.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
        click.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(
                |m| matches!(m, Msg::CopyText(t) if t == "item_id:File(42)")
            ),
            "{msgs:?}"
        );
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::ClickItem { .. })),
            "{msgs:?}"
        );

        items.toggle_selected(0);
        pump_once();
        assert_tab_inside("large-selected");

        items.clear_selection();
        items.set_grid_size(CardSize::IconSmall);
        pump_once();
        let card = find_card(&items.root, item.id);
        let card_overlay =
            card.parent().and_downcast::<gtk::Overlay>().unwrap();
        let small_tab = named(&card_overlay, "item-id-tab");
        assert!(small_tab.is_visible());
        assert!(small_tab.has_css_class("item-id-tab-small"));
        let small_icon = descendants(&small_tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .expect("small item-id-tab must contain icon");
        assert_eq!(small_icon.pixel_size(), 12);
        assert!(!descendants(&small_tab)
            .into_iter()
            .any(|w| w.has_css_class("origin-id-num")));
        assert_tab_inside("small-unselected");

        // Unregistered (Volatile) tag items show dimmed icon-only tabs
        // with unregistered tooltip and disabled copy.
        let vol_tag = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
        let mut vol_search_tag =
            Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
        vol_search_tag
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        items.set_items(&[vol_tag.clone(), vol_search_tag.clone()], false);
        items.set_grid_size(CardSize::IconLarge);
        pump_once();
        for vol in [&vol_tag, &vol_search_tag] {
            let vcard = find_card(&items.root, vol.id);
            let voverlay =
                vcard.parent().and_downcast::<gtk::Overlay>().unwrap();
            let vtab = named(&voverlay, "item-id-tab");
            assert!(vtab.is_visible());
            assert!(vtab.has_css_class("item-id-tab-volatile"));
            assert!(descendants(&vtab)
                .into_iter()
                .any(|w| w.has_css_class("origin-id-volatile")));
            let vimg = descendants(&vtab)
                .into_iter()
                .find_map(|w| w.downcast::<gtk::Image>().ok())
                .expect("volatile item-id-tab must contain icon");
            assert!(vimg.gicon().is_some());
            assert_eq!(vimg.pixel_size(), 14);
            assert_eq!(
                vtab.tooltip_text().as_deref(),
                Some("未登録（ID なし）")
            );
            assert!(vtab.cursor().is_none());
            let ctrls = vtab.observe_controllers();
            let vclick = (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|obj| {
                    let g = obj.downcast::<gtk::GestureClick>().ok()?;
                    (g.button() == gdk::BUTTON_PRIMARY).then_some(g)
                })
                .expect("item-id-tab must have primary GestureClick");
            drain(&seen);
            vclick.emit_by_name::<()>("pressed", &[&1i32, &4.0f64, &4.0f64]);
            vclick.emit_by_name::<()>("released", &[&1i32, &4.0f64, &4.0f64]);
            let vmsgs = drain(&seen);
            assert!(
                !vmsgs.iter().any(|m| matches!(m, Msg::CopyText(_))),
                "{vmsgs:?}"
            );
        }
    });
}

#[test]
fn view_menu_thumb_text_font_controls_visibility_persist_and_render() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("thumb-text-font-controls");
        let dir_str = dir.to_string_lossy().to_string();
        let body: String = (1..=40)
            .map(|i| format!("line {i}: text thumbnail font check\n"))
            .collect();
        fs::write(dir.join("notes.txt"), body).unwrap();
        write_solid_png(&dir.join("pic.png"), 64, 64);
        let txt = file_item(501, &dir_str, "notes.txt", false);
        let img = file_item(502, &dir_str, "pic.png", false);

        let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(prefs.data.thumb_text_font_size, 12);
        prefs.set_thumb_text_font_size(2).unwrap();
        assert_eq!(prefs.data.thumb_text_font_size, 6);
        prefs.set_thumb_text_font_size(99).unwrap();
        assert_eq!(prefs.data.thumb_text_font_size, 24);
        prefs.set_thumb_text_font_size(15).unwrap();
        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert_eq!(reloaded.data.thumb_text_font_size, 15);

        let _css = super::helpers::ScopedCss::load();
        let (items, ov, seen, _) = setup_items();
        let _win = crate::test_window(900, 620, &ov);
        items.set_items(&[txt.clone(), img.clone()], false);
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let font_box = named(&items.root, "items-thumb-font-box");
        let dec = named(&items.root, "items-thumb-font-dec")
            .downcast::<gtk::Button>()
            .unwrap();
        let inc = named(&items.root, "items-thumb-font-inc")
            .downcast::<gtk::Button>()
            .unwrap();

        // Hidden in icon sizes (grid and list).
        assert!(!font_box.is_visible());
        items.show(true, false, &[], None, &[], None);
        assert!(!font_box.is_visible());

        // Visible in thumbnail sizes (list and grid).
        items.set_list_size(CardSize::Thumb4);
        assert!(font_box.is_visible());
        items.show(false, false, &[], None, &[], None);
        items.set_grid_size(CardSize::Thumb4);
        assert!(font_box.is_visible());
        assert!(dec.is_sensitive());
        assert!(inc.is_sensitive());

        assert!(crate::pump_until(Duration::from_secs(2), || {
            !find_class(&find_card(&items.root, txt.id), "thumb-text-line")
                .is_empty()
                && descendants(&find_card(&items.root, img.id))
                    .into_iter()
                    .any(|w| w.downcast::<gtk::Picture>().is_ok())
        }));
        let pic_before = descendants(&find_card(&items.root, img.id))
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Picture>().ok())
            .expect("image card must render a Picture");
        let paintable_before = pic_before.paintable();
        assert!(paintable_before.is_some());

        drain(&seen);
        inc.emit_clicked();
        assert!(drain(&seen)
            .iter()
            .any(|m| matches!(m, Msg::SetThumbTextFontSize(13))));
        dec.emit_clicked();
        assert!(drain(&seen)
            .iter()
            .any(|m| matches!(m, Msg::SetThumbTextFontSize(12))));
        dec.emit_clicked();
        assert!(drain(&seen)
            .iter()
            .any(|m| matches!(m, Msg::SetThumbTextFontSize(11))));

        let text_line_count = |root: &gtk::Widget| -> usize {
            find_class(root, "thumb-text-line")
                .first()
                .and_then(|w| w.downcast_ref::<gtk::Label>())
                .map(|lbl| lbl.text().lines().count())
                .unwrap_or(0)
        };

        // Boundary sensitivity at 6px and 24px.
        items.set_thumb_text_font_size(6);
        assert!(!dec.is_sensitive());
        assert!(inc.is_sensitive());
        assert!(crate::pump_until(Duration::from_secs(2), || {
            find_class(&find_card(&items.root, txt.id), "thumb-text-preview")
                .first()
                .is_some_and(|w| w.has_css_class("thumb-font-6"))
        }));
        let card_small = find_card(&items.root, txt.id);
        let lines_small = text_line_count(&card_small);
        let frame_small = find_class(&card_small, "thumb-frame").pop().unwrap();
        let h_small = frame_small.measure(gtk::Orientation::Vertical, -1).1;

        items.set_thumb_text_font_size(24);
        assert!(dec.is_sensitive());
        assert!(!inc.is_sensitive());
        assert!(crate::pump_until(Duration::from_secs(2), || {
            find_class(&find_card(&items.root, txt.id), "thumb-text-preview")
                .first()
                .is_some_and(|w| w.has_css_class("thumb-font-24"))
        }));
        let card_large = find_card(&items.root, txt.id);
        let lines_large = text_line_count(&card_large);
        let frame_large = find_class(&card_large, "thumb-frame").pop().unwrap();
        let h_large = frame_large.measure(gtk::Orientation::Vertical, -1).1;

        let pic_after = descendants(&find_card(&items.root, img.id))
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Picture>().ok())
            .expect("image card must keep its Picture");
        assert_eq!(paintable_before, pic_after.paintable());

        assert!(
            lines_small > lines_large,
            "small={lines_small} large={lines_large}"
        );
        assert_eq!(h_small, h_large);
    });
}

#[test]
fn list_view_name_column_does_not_expand_and_supports_thumb2() {
    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let (items, ov, _seen, db) = setup_items();
        let _win = crate::test_window(960, 600, &ov);

        let rows = db.items("name:README.md | name:cat.png").unwrap();
        items.set_items(&rows, false);
        items.set_list_size(CardSize::IconSmall);
        items.set_view_menu_collapsed(true);
        items.show(true, false, &[], None, &[], None);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            !find_class(&items.root, "item-row").is_empty()
        }));
        pump_once();

        let view_menu = named(&items.root, "items-view-menu");
        assert!(!has_named(&view_menu, "items-columns-btn"));
        let stack = named(&items.root, "items-view-stack");
        let cols_btn = named(&stack, "items-columns-btn");
        assert!(cols_btn.is_visible());

        let col_view = named(&items.root, "items-column-view")
            .downcast::<gtk::ColumnView>()
            .unwrap();
        let cols = col_view.columns();
        let n_cols = cols.n_items();
        assert!(n_cols >= 3);
        let media_col = cols
            .item(0)
            .and_downcast::<gtk::ColumnViewColumn>()
            .unwrap();
        assert!(media_col.id().is_none());
        assert_eq!(media_col.title().as_deref(), Some("❖"));
        assert!(!media_col.expands());
        assert!(!media_col.is_resizable());
        assert!(media_col.sorter().is_none());
        assert!(media_col.fixed_width() > 0);
        let mut name_fixed = None;
        let mut parentdir_fixed = None;
        for idx in 1..n_cols - 1 {
            let col = cols
                .item(idx)
                .and_downcast::<gtk::ColumnViewColumn>()
                .unwrap();
            assert!(col.id().is_some(), "data column {idx} must have id");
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
            "name fixed_width must be positive auto width: {name_fixed:?}"
        );
        assert!(
            parentdir_fixed.is_some_and(|w| w > 0),
            "parentdir fixed_width must be positive auto width: {parentdir_fixed:?}"
        );

        let spacer = cols
            .item(n_cols - 1)
            .and_downcast::<gtk::ColumnViewColumn>()
            .unwrap();
        assert!(spacer.id().is_none());
        assert!(spacer.expands());
        assert!(!spacer.is_resizable());
        assert!(spacer.sorter().is_none());

        let row_cell = find_class(&col_view, "item-row")
            .into_iter()
            .find(|w| rows.iter().any(|r| w.widget_name() == r.id.to_string()))
            .expect("bound name row must exist");
        let name_bounds = row_cell.compute_bounds(&col_view).unwrap();
        assert!(
            name_bounds.width() > 0.0 && name_bounds.width() < 320.0,
            "name cell width should be compact: {name_bounds:?}"
        );

        let col_bounds = col_view.compute_bounds(&stack).unwrap();
        let btn_bounds = cols_btn.compute_bounds(&stack).unwrap();
        assert!(
            btn_bounds.x() + btn_bounds.width() >= col_bounds.width() - 24.0,
            "cols_btn={btn_bounds:?} col={col_bounds:?}"
        );
        assert!(
            btn_bounds.y() <= 16.0,
            "cols_btn should sit on header row: {btn_bounds:?}"
        );
        let mut header_h = 0.0_f32;
        let mut child = col_view.first_child();
        while let Some(w) = child {
            if w.css_name() == "header" {
                header_h = w.height() as f32;
                break;
            }
            child = w.next_sibling();
        }
        if header_h > 0.0 {
            assert!(
                btn_bounds.y() + btn_bounds.height() <= header_h - 0.5,
                "cols_btn must not overlap bottom border: btn={btn_bounds:?} header_h={header_h}"
            );
        }

        // Opening the columns menu aligns its right edge to the button (leftward).
        cols_btn
            .clone()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump_once();
        let panel_box = find_class(&ov, "list-columns-panel")
            .into_iter()
            .next()
            .expect("columns panel must open");
        let btn_in_ov = cols_btn.compute_bounds(&ov).unwrap();
        let panel_in_ov = panel_box.compute_bounds(&ov).unwrap();
        assert!(
            panel_in_ov.x() + panel_in_ov.width()
                <= btn_in_ov.x() + btn_in_ov.width() + 2.0,
            "columns menu must open leftward: panel={panel_in_ov:?} btn={btn_in_ov:?}"
        );
        cols_btn
            .clone()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump_once();

        items.set_list_size(CardSize::Thumb3);
        assert!(crate::pump_until(Duration::from_secs(2), || {
            !find_class(&col_view, "thumb-frame").is_empty()
        }));
        pump_once();
        let w3 = find_class(&col_view, "thumb-frame")[0]
            .measure(gtk::Orientation::Horizontal, -1)
            .1;

        items.set_list_size(CardSize::Thumb2);
        let label = named(&items.root, "items-size-label")
            .downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(label.label(), CardSize::Thumb2.compact_label());
        pump_once();
        let w2 = find_class(&col_view, "thumb-frame")[0]
            .measure(gtk::Orientation::Horizontal, -1)
            .1;
        assert!(w2 > w3, "thumb2 width {w2} must exceed thumb3 width {w3}");
    });
}

fn right_click_column_header(col_view: &gtk::ColumnView, col_idx: usize) {
    let mut header = None;
    let mut child = col_view.first_child();
    while let Some(w) = child {
        if w.css_name() == "header" {
            header = Some(w);
            break;
        }
        child = w.next_sibling();
    }
    let header = header.expect("columnview header must exist");
    let mut buttons = Vec::new();
    let mut child = header.first_child();
    while let Some(w) = child {
        if w.css_name() == "button" {
            buttons.push(w.clone());
        }
        child = w.next_sibling();
    }
    let target = &buttons[col_idx];
    let rect = target.compute_bounds(col_view).unwrap();
    let cx = f64::from(rect.x() + rect.width() * 0.5);
    let cy = f64::from(rect.y() + rect.height() * 0.5);
    let ctrls = col_view.observe_controllers();
    let click = (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
        .find(|c| {
            c.button() == gdk::BUTTON_SECONDARY
                && c.propagation_phase() == gtk::PropagationPhase::Capture
        })
        .expect("columnview must have secondary capture GestureClick");
    click.emit_by_name::<()>("pressed", &[&1i32, &cx, &cy]);
}

fn column_fixed_width(col_view: &gtk::ColumnView, id: &str) -> i32 {
    let cols = col_view.columns();
    (0..cols.n_items())
        .filter_map(|i| cols.item(i))
        .filter_map(|o| o.downcast::<gtk::ColumnViewColumn>().ok())
        .find(|c| c.id().as_deref() == Some(id))
        .map(|c| c.fixed_width())
        .expect("column must exist")
}

#[test]
fn list_view_column_width_persistence_and_reset_menus() {
    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let (items, ov, seen, db) = setup_items();
        let _win = crate::test_window(960, 600, &ov);

        let rows = db.items("name:README.md | name:cat.png").unwrap();
        items.set_items(&rows, false);
        items.show(true, false, &[], None, &[], None);
        pump_once();

        let col_view = named(&items.root, "items-column-view")
            .downcast::<gtk::ColumnView>()
            .unwrap();
        let auto_parentdir = column_fixed_width(&col_view, "parentdir");
        let auto_name = column_fixed_width(&col_view, "name");
        assert!(auto_parentdir > 0);
        assert!(auto_name > 0);

        let widths = BTreeMap::from([("parentdir".to_string(), 320)]);
        items.set_list_column_widths(&widths);
        pump_once();
        assert_eq!(column_fixed_width(&col_view, "parentdir"), 320);
        assert_eq!(column_fixed_width(&col_view, "name"), auto_name);

        // Right-click leading ❖ column (index 0): no reset menu.
        right_click_column_header(&col_view, 0);
        pump_once();
        assert!(!has_named(&ov, "col-reset-width-btn"));

        // Right-click trailing spacer (index 5): no reset menu.
        right_click_column_header(&col_view, 5);
        pump_once();
        assert!(!has_named(&ov, "col-reset-width-btn"));

        // Right-click parentdir (index 4): reset button sensitive.
        right_click_column_header(&col_view, 4);
        pump_once();
        let reset_btn = named(&ov, "col-reset-width-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(reset_btn.is_sensitive());
        reset_btn.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| {
            matches!(m, Msg::SetListColumnWidth(id, None) if id == "parentdir")
        }));

        // Right-click name (index 1): reset button insensitive.
        right_click_column_header(&col_view, 1);
        pump_once();
        let reset_btn = named(&ov, "col-reset-width-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!reset_btn.is_sensitive());

        // Columns panel: "全ての列幅をリセット" sensitive when widths exist.
        let cols_btn = named(&items.root, "items-columns-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        cols_btn.emit_clicked();
        pump_once();
        let reset_all = named(&ov, "col-reset-all-widths-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(reset_all.is_sensitive());
        reset_all.emit_clicked();
        let msgs = drain(&seen);
        assert!(msgs.iter().any(|m| matches!(m, Msg::ResetListColumnWidths)));

        // Clearing widths restores auto width and disables reset-all.
        items.set_list_column_widths(&BTreeMap::new());
        pump_once();
        assert_eq!(column_fixed_width(&col_view, "parentdir"), auto_parentdir);
        cols_btn.emit_clicked();
        pump_once();
        let reset_all = named(&ov, "col-reset-all-widths-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!reset_all.is_sensitive());
    });
}

#[test]
fn list_view_auto_expands_caps_wraps_and_clicks_non_thumb_name_area() {
    use ttfm::types::{ItemId, SType};
    use ttfm::{Item, ItemKind, Origin, TypedTag};

    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let (items, ov, seen, _db) = setup_items();
        let _win = crate::test_window(640, 480, &ov);

        let mut item = Item::new_empty(ItemId::Stored(42), ItemKind::File);
        item.tags
            .push(TypedTag::new(SType::Name, "README.md"), Origin::Builtin);
        let long_dir = "/tmp/".to_string() + &"very_long_segment/".repeat(12);
        item.tags.push(
            TypedTag::new(SType::Parentdir, long_dir.as_str()),
            Origin::Builtin,
        );

        items.set_list_size(CardSize::IconSmall);
        items.set_items(&[item.clone()], false);
        items.show(true, false, &[], None, &[], None);
        pump_layout();

        let col_view = named(&items.root, "items-column-view")
            .downcast::<gtk::ColumnView>()
            .unwrap();
        let parentdir_w = column_fixed_width(&col_view, "parentdir");
        assert_eq!(
            parentdir_w,
            20 + crate::browser::prefs::OTHER_AUTO_COL_MAX_PX + 4,
            "long parentdir must auto-expand up to cap"
        );

        let media_row = find_class(&col_view, "item-media-row")
            .into_iter()
            .find(|w| w.widget_name() == item.id.to_string())
            .expect("media row must exist");
        assert!(
            descendants(&media_row)
                .into_iter()
                .any(|w| w.widget_name() == "item-main-icon"),
            "media cell must contain icon"
        );
        let name_row = find_class(&col_view, "item-row")
            .into_iter()
            .find(|w| w.widget_name() == item.id.to_string())
            .expect("name row must exist");
        assert!(
            !descendants(&name_row)
                .into_iter()
                .any(|w| w.widget_name() == "item-main-icon"
                    || w.has_css_class("thumb-frame")),
            "name cell must not contain icon or thumbnail"
        );
        let name_lbl = descendants(&name_row)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Label>().ok())
            .expect("name label must exist");
        assert!(!name_lbl.wraps());
        assert_eq!(name_lbl.ellipsize(), gtk::pango::EllipsizeMode::Middle);

        items.set_list_size(CardSize::Thumb6);
        pump_layout();
        let media_row = find_class(&col_view, "item-media-row")
            .into_iter()
            .find(|w| w.widget_name() == item.id.to_string())
            .expect("media row must exist after Thumb6");
        assert!(
            descendants(&media_row)
                .into_iter()
                .any(|w| w.has_css_class("thumb-frame")),
            "media cell must contain thumb-frame at Thumb6"
        );
        let name_row = find_class(&col_view, "item-row")
            .into_iter()
            .find(|w| w.widget_name() == item.id.to_string())
            .expect("name row must exist after Thumb6");
        assert!(
            !descendants(&name_row)
                .into_iter()
                .any(|w| w.has_css_class("thumb-frame")),
            "name cell must not contain thumb-frame at Thumb6"
        );
        let name_lbl = descendants(&name_row)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Label>().ok())
            .expect("name label must exist after Thumb6");
        assert!(name_lbl.wraps());
        assert!(name_lbl.lines() >= 2);

        // Click the media column cell.
        let stack = named(&items.root, "items-view-stack");
        let mb = media_row.compute_bounds(&stack).unwrap();
        let mx = f64::from(mb.x() + mb.width() * 0.5);
        let my = f64::from(mb.y() + mb.height() * 0.5);
        let ctrls = stack.observe_controllers();
        let click = (0..ctrls.n_items())
            .filter_map(|i| ctrls.item(i))
            .filter_map(|o| o.downcast::<gtk::GestureClick>().ok())
            .find(|g| g.button() == gdk::BUTTON_PRIMARY)
            .expect("primary GestureClick on stack");
        click.emit_by_name::<()>("pressed", &[&1i32, &mx, &my]);
        click.emit_by_name::<()>("released", &[&1i32, &mx, &my]);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ClickItem {
                    id,
                    ctrl: false,
                    shift: false
                } if *id == item.id
            )),
            "clicking media cell must emit ClickItem: {msgs:?}"
        );

        // Click the right-side area of the name column cell.
        let nb = name_row.compute_bounds(&stack).unwrap();
        let click_x = f64::from(nb.x() + nb.width() - 6.0);
        let click_y = f64::from(nb.y() + nb.height() * 0.5);
        click.emit_by_name::<()>("pressed", &[&1i32, &click_x, &click_y]);
        click.emit_by_name::<()>("released", &[&1i32, &click_x, &click_y]);
        let msgs = drain(&seen);
        assert!(
            msgs.iter().any(|m| matches!(
                m,
                Msg::ClickItem {
                    id,
                    ctrl: false,
                    shift: false
                } if *id == item.id
            )),
            "clicking non-thumb name area must emit ClickItem: {msgs:?}"
        );

        // Clicking a non-name cell (parentdir) must NOT emit ClickItem.
        let dir_cell = find_class(&col_view, "item-row")
            .into_iter()
            .find(|w| {
                !w.has_css_class("item-drag-handle")
                    && descendants(w).into_iter().any(|d| {
                        d.downcast::<gtk::Label>().is_ok_and(|l| {
                            l.text().contains("very_long_segment")
                        })
                    })
            })
            .expect("parentdir cell must exist");
        let db = dir_cell.compute_bounds(&stack).unwrap();
        let dx = f64::from(db.x() + db.width() * 0.5);
        let dy = f64::from(db.y() + db.height() * 0.5);
        click.emit_by_name::<()>("pressed", &[&1i32, &dx, &dy]);
        click.emit_by_name::<()>("released", &[&1i32, &dx, &dy]);
        let msgs = drain(&seen);
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::ClickItem { .. })),
            "clicking parentdir cell must not emit ClickItem: {msgs:?}"
        );
    });
}

#[test]
fn icon_cards_use_typedtag_icons_for_tag_type_and_volatile_defs() {
    crate::on_gtk_thread(|| {
        let (items, overlay, _seen, _db) = setup_items();
        let _win = crate::test_window(960, 640, &overlay);
        let tag_def = Item::new_empty(ItemId::Stored(51), ItemKind::Tag);
        let type_def = Item::new_empty(ItemId::Stored(52), ItemKind::Type);
        let mut vol_tag =
            Item::new_empty(ItemId::Volatile(53), ItemKind::Volatile);
        vol_tag
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        let mut vol_type =
            Item::new_empty(ItemId::Volatile(54), ItemKind::Volatile);
        vol_type
            .tags
            .push(TypedTag::new(SType::Type, "type"), Origin::Builtin);

        items.set_items(
            &[
                tag_def.clone(),
                type_def.clone(),
                vol_tag.clone(),
                vol_type.clone(),
            ],
            false,
        );
        items.set_grid_size(CardSize::IconLarge);
        pump_once();

        for (item, expected) in [
            (&tag_def, "typedtag-symbolic"),
            (&type_def, "typedtag-type-symbolic"),
            (&vol_tag, "typedtag-symbolic"),
            (&vol_type, "typedtag-type-symbolic"),
        ] {
            let card = find_card(&items.root, item.id);
            let main = named(&card, "item-main-icon")
                .downcast::<gtk::Image>()
                .expect("item-main-icon must be GtkImage");
            assert_eq!(
                main.icon_name().as_deref(),
                Some(expected),
                "id={:?}",
                item.id
            );
        }
    });
}
