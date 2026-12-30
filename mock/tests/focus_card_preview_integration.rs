use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TypedTag};

use super::helpers::{
    capture_widget_png, descendants, drain, has_named as find_named, listen,
    named, pump, pump_layout, pump_once, ScopedCss,
};
use crate::app::{
    blocked_by_delete_preview, copy_image_to_clipboard, focus_key_action,
    KeyAction, Msg,
};
use crate::browser::Items;
use crate::domain::db::Db;
use crate::domain::prefs::{
    focus_preview_enabled_in, UiPrefsStore, UI_PREFS_FILE,
};
use crate::domain::tags::item_path;
use crate::focus::model::{focus_compact_card_width, focus_medium_card_size};
use crate::focus::preview::{
    fit_image_scale, step_focus_id, FocusNav, FocusPreviewMode, PreviewKind,
    TEXT_INITIAL_BYTES,
};
use crate::kit::overlay::Panel;
use crate::kit::UiShell;
use crate::test_support::TempHome;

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
        .push(TypedTag::new(SType::Filename, name), Origin::File);
    item.tags
        .push(TypedTag::new(SType::Name, name), Origin::Builtin);
    if is_dir {
        item.tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
    }
    item
}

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

#[test]
fn focus_card_image_and_large_viewer_zoom_end_to_end() {
    crate::on_gtk_thread(|| {
        let (items, overlay, seen, db) = setup_items();
        let _win = crate::test_window(960, 700, &overlay);
        let cat = db.items("name:cat.png").unwrap()[0].clone();
        let sea = db.items("name:sea.jpg").unwrap()[0].clone();
        let cat_path = item_path(&cat).unwrap();

        items.show(false, false, &[cat.clone()], Some(false), &[], None);
        let card = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .expect("focus card must exist");
        assert!(card.has_css_class("focus-card-medium"));
        assert_eq!(card.size_request(), (-1, -1));
        let dimmer = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-dimmer"))
            .expect("focus dimmer");
        pump_layout();
        let (exp_w, exp_h) =
            focus_medium_card_size(dimmer.width(), dimmer.height());
        assert_eq!((card.width(), card.height()), (exp_w, exp_h));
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

        items.set_focus_preview_mode(FocusPreviewMode::Large);
        items.show(false, false, &[cat.clone()], Some(false), &[], None);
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

        items.show(false, false, &[sea], Some(false), &[], None);
        assert!(find_named(&card, "focus-image-canvas"));

        let mut disabled = BTreeMap::new();
        disabled.insert(PreviewKind::Image.key().to_string(), false);
        items.set_focus_preview_enabled(&disabled);
        items.show(false, false, &[cat.clone()], Some(false), &[], None);
        assert!(find_named(&card, "focus-fallback-icon"));
        assert!(!find_named(&card, "focus-preview-modes"));

        items.set_focus_preview_enabled(&BTreeMap::new());
        items.show(false, false, &[cat], Some(false), &[], None);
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
            matches!(m, Msg::SetFocusPreviewMode(FocusPreviewMode::Medium))
        }));
        assert!(msgs.iter().any(|m| matches!(m, Msg::ClickBackground)));

        let display = gtk::prelude::WidgetExt::display(&items.root);
        copy_image_to_clipboard(&display, &cat_path).unwrap();
        let content = display.clipboard().content().expect("clipboard image");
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
        items.show(false, false, &[readme], Some(false), &[], None);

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

        let note_dir = TempHome::new("preview-gztext-itemfile");
        let note_path = note_dir.join("memo.txt.gz");
        crate::test_support::write_gz(&note_path, "ライン1\nライン2");
        let mut note = Item::new_empty(ItemId::Stored(9001), ItemKind::File);
        note.tags
            .push(TypedTag::new(SType::Name, "memo"), Origin::Builtin);
        note.tags.push(
            TypedTag::new(
                SType::Itemfile,
                note_path.to_string_lossy().as_ref(),
            ),
            Origin::File,
        );
        note.tags
            .push(TypedTag::new(SType::ItemfileType, "gztext"), Origin::User);
        items.show(false, false, &[note], Some(false), &[], None);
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

        items.set_focus_preview_mode(FocusPreviewMode::Large);
        let dir_str = temp.to_string_lossy().to_string();
        let big_item = file_item(9002, &dir_str, "big.txt", false);
        items.show(false, false, &[big_item], Some(false), &[], None);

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
        items.show(false, false, &[dir_named], Some(false), &[], None);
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
        let sub_pos = labels.iter().position(|t| t == "sub_folder").unwrap();
        let alpha_pos = labels.iter().position(|t| t == "alpha.txt").unwrap();
        assert!(sub_pos < alpha_pos);

        fs::write(temp.join("bin.dat"), [0u8, 159, 146, 150]).unwrap();
        let bin_item = file_item(9004, &dir_str, "bin.dat", false);
        items.show(false, false, &[bin_item], Some(false), &[], None);
        assert!(!find_named(&card, "focus-preview-text"));
        assert!(find_named(&card, "focus-fallback-icon"));
    });
}

#[test]
fn focus_preview_persistence_and_prev_next_navigation() {
    let dir = TempHome::new("focus-preview-prefs");
    let mut store = UiPrefsStore::load(dir.to_path_buf()).unwrap();
    let mut enabled = BTreeMap::new();
    enabled.insert(PreviewKind::Directory.key().to_string(), false);
    store.set_focus_preview_enabled(enabled).unwrap();
    let raw = fs::read_to_string(dir.join(UI_PREFS_FILE)).unwrap();
    assert!(!raw.contains("focus_preview_modes"), "{raw}");

    let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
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
    assert_eq!(legacy.data.focus_text_font_size, 13);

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
    assert!(
        focus_key_action(gdk::Key::Left, none, false, false, false, false)
            .is_none()
    );
    assert!(
        focus_key_action(gdk::Key::c, ctrl, true, true, false, false).is_none()
    );
    assert!(!blocked_by_delete_preview(
        &Msg::SetFocusPreviewMode(FocusPreviewMode::Large),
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
            &[],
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
            &[],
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
        items.show(false, false, &[cat], Some(false), &[], None);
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
        assert_eq!(prev.margin_top(), 0);
        assert_eq!(prev.margin_bottom(), 0);
        assert_eq!(prev.margin_start(), 0);
        assert_eq!(next.margin_end(), 0);

        let dimmer = descendants(overlay.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-dimmer"))
            .expect("focus dimmer");
        pump_once();
        let dim_h = dimmer.height();
        let expected_h = crate::focus::preview::side_nav_height(dim_h) as f32;
        assert!(dim_h > 0);
        let prev_bounds = prev.compute_bounds(&dimmer).expect("prev bounds");
        let next_bounds = next.compute_bounds(&dimmer).expect("next bounds");
        assert!(
            (prev_bounds.height() - expected_h).abs() <= 1.5,
            "prev bounds height {} vs expected {} (dim_h={dim_h})",
            prev_bounds.height(),
            expected_h
        );
        assert!(
            (next_bounds.height() - expected_h).abs() <= 1.5,
            "next bounds height {} vs expected {} (dim_h={dim_h})",
            next_bounds.height(),
            expected_h
        );
        let expected_y = (dim_h as f32 - prev_bounds.height()) * 0.5;
        assert!(
            (prev_bounds.y() - expected_y).abs() <= 1.5,
            "prev y {} vs expected {}",
            prev_bounds.y(),
            expected_y
        );
        let emit_scroll = |w: &gtk::Widget, dy: f64| {
            let c = w.observe_controllers();
            let sc = (0..c.n_items())
                .filter_map(|i| c.item(i))
                .find_map(|x| x.downcast::<gtk::EventControllerScroll>().ok())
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
        items.set_focus_preview_mode(FocusPreviewMode::Large);

        let pano = db.items("name:panorama.jpg").unwrap()[0].clone();
        let tower = db.items("name:tower.jpg").unwrap()[0].clone();
        items.show(false, false, &[pano], Some(false), &[], None);
        let card = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .expect("focus card");
        assert!(find_named(&card, "focus-image-canvas"));
        assert!(fit_image_scale(4000.0, 1200.0, 960.0, 700.0, false) < 1.0);

        items.show(false, false, &[tower], Some(false), &[], None);
        assert!(find_named(&card, "focus-image-canvas"));
        assert!(fit_image_scale(1200.0, 4000.0, 960.0, 700.0, false) < 1.0);

        let rs = db.items("name:main.rs").unwrap()[0].clone();
        items.show(false, false, &[rs], Some(false), &[], None);
        let tv = named(&card, "focus-preview-text")
            .downcast::<gtk::TextView>()
            .unwrap();
        assert!(crate::pump_until(std::time::Duration::from_secs(5), || {
            tv.buffer().tag_table().size() > 1
        }));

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
        items.show(false, false, &[toml], Some(false), &[], None);
        let toml_tv = named(&card, "focus-preview-text")
            .downcast::<gtk::TextView>()
            .unwrap();
        assert!(crate::pump_until(std::time::Duration::from_secs(5), || {
            toml_tv.buffer().tag_table().size() > 1
        }));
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

fn emit_primary_click_release(widget: &gtk::Widget, x: f64, y: f64) {
    let ctrls = widget.observe_controllers();
    let click = (0..ctrls.n_items())
        .filter_map(|i| ctrls.item(i))
        .find_map(|obj| {
            let g = obj.downcast::<gtk::GestureClick>().ok()?;
            (g.button() == gdk::BUTTON_PRIMARY).then_some(g)
        })
        .expect("primary GestureClick must exist");
    click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
    click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
}

fn origin_stored(origin: Origin, offset: i64) -> ItemId {
    ItemId::Stored(origin.block_lo() + offset)
}

#[test]
fn focus_card_id_tab_hud_badge_stack_tooltip_and_copy() {
    crate::on_gtk_thread(|| {
        let _css = super::helpers::ScopedCss::load();
        let (items, overlay, seen, db) = setup_items();
        let _win = crate::test_window(960, 700, &overlay);

        let mut file =
            Item::new_empty(origin_stored(Origin::File, 7), ItemKind::File);
        file.tags
            .push(TypedTag::new(SType::Name, "note.txt"), Origin::File);
        let mut user =
            Item::new_empty(origin_stored(Origin::User, 3), ItemKind::Item);
        user.tags
            .push(TypedTag::new(SType::Name, "memo"), Origin::User);
        let mut plugin =
            Item::new_empty(origin_stored(Origin::Plugin, 5), ItemKind::Item);
        plugin
            .tags
            .push(TypedTag::new(SType::Name, "ext"), Origin::Plugin);
        let mut sys =
            Item::new_empty(origin_stored(Origin::Builtin, 9), ItemKind::Item);
        sys.tags
            .push(TypedTag::new(SType::Name, "sys"), Origin::Builtin);

        for (item, expected_cls, expected_tip) in [
            (&file, None, "File(7)"),
            (&user, Some("origin-id-num-user"), "User(3)"),
            (&plugin, Some("origin-id-num-plugin"), "Plg(5)"),
            (&sys, Some("origin-id-num-builtin"), "Sys(9)"),
        ] {
            items.show(
                false,
                false,
                std::slice::from_ref(item),
                Some(false),
                &[],
                None,
            );
            let tab = named(&items.root, "focus-id-tab");
            assert!(tab.is_visible());
            assert_eq!(tab.tooltip_text().as_deref(), Some(expected_tip));
            let card = descendants(items.root.upcast_ref())
                .into_iter()
                .find(|w| w.has_css_class("focus-card"))
                .unwrap();
            assert!(!card.has_css_class("focus-card-has-tab"));
            let labels: Vec<String> = descendants(&card)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Label>().ok())
                .map(|l| l.text().to_string())
                .collect();
            assert!(
                !labels.iter().any(|t| t.starts_with("[FILE]")
                    || t.starts_with("[ITEM]")
                    || t.starts_with("[TAG]")
                    || t.starts_with("[TYPE]")),
                "{labels:?}"
            );
            let num = descendants(&tab)
                .into_iter()
                .find(|w| w.has_css_class("origin-id-num"))
                .expect("origin-id-num must exist");
            if let Some(cls) = expected_cls {
                assert!(num.has_css_class(cls), "{expected_tip} missing {cls}");
            } else {
                assert!(!num.has_css_class("origin-id-num-user"));
                assert!(!num.has_css_class("origin-id-num-plugin"));
                assert!(!num.has_css_class("origin-id-num-builtin"));
            }
            drain(&seen);
            emit_primary_click_release(&tab, 4.0, 4.0);
            let msgs = drain(&seen);
            let want = format!("item_id:{expected_tip}");
            assert!(
                msgs.iter()
                    .any(|m| matches!(m, Msg::CopyText(t) if t == &want)),
                "{msgs:?}"
            );
            assert!(
                !msgs.iter().any(|m| matches!(m, Msg::ClickBackground)),
                "{msgs:?}"
            );
        }

        // Category icon overrides for dir, tag, and type items.
        let mut dir_item =
            Item::new_empty(origin_stored(Origin::File, 10), ItemKind::File);
        dir_item
            .tags
            .push(TypedTag::new(SType::IsDir, "true"), Origin::Builtin);
        items.show(false, false, &[dir_item], None, &[], None);
        let dir_tab = named(&items.root, "focus-id-tab");
        let dir_img = descendants(&dir_tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .unwrap();
        assert_eq!(dir_img.icon_name().as_deref(), Some("folder-symbolic"));
        assert_eq!(dir_img.pixel_size(), 15);

        let tag_item =
            Item::new_empty(origin_stored(Origin::User, 11), ItemKind::Tag);
        items.show(false, false, &[tag_item], None, &[], None);
        let tag_tab = named(&items.root, "focus-id-tab");
        let tag_img = descendants(&tag_tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .unwrap();
        assert!(tag_img.gicon().is_some());
        assert!(tag_img.icon_name().is_none());

        let type_item =
            Item::new_empty(origin_stored(Origin::User, 12), ItemKind::Type);
        items.show(false, false, &[type_item], None, &[], None);
        let type_tab = named(&items.root, "focus-id-tab");
        let type_img = descendants(&type_tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .unwrap();
        assert!(type_img.gicon().is_some());
        assert!(type_img.icon_name().is_none());

        // Volatile items show dimmed `~` badge with disabled copy.
        let vol = Item::new_empty(ItemId::Volatile(0), ItemKind::Tag);
        items.show(false, false, &[vol], None, &[], None);
        let vol_tab = named(&items.root, "focus-id-tab");
        assert!(vol_tab.is_visible());
        assert!(vol_tab.has_css_class("focus-id-tab-volatile"));
        assert!(descendants(&vol_tab)
            .into_iter()
            .any(|w| w.has_css_class("origin-id-volatile")));
        let vol_img = descendants(&vol_tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .unwrap();
        assert!(vol_img.gicon().is_some());
        assert_eq!(vol_img.pixel_size(), 15);
        let vol_num = descendants(&vol_tab)
            .into_iter()
            .find(|w| w.has_css_class("origin-id-num"))
            .and_downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(vol_num.text(), "~");
        assert_eq!(
            vol_tab.tooltip_text().as_deref(),
            Some("未登録（ID なし）")
        );
        assert!(vol_tab.cursor().is_none());
        drain(&seen);
        emit_primary_click_release(&vol_tab, 4.0, 4.0);
        let vol_msgs = drain(&seen);
        assert!(
            !vol_msgs.iter().any(|m| matches!(m, Msg::CopyText(_))),
            "{vol_msgs:?}"
        );

        let mut vol_search =
            Item::new_empty(ItemId::Volatile(1), ItemKind::Volatile);
        vol_search
            .tags
            .push(TypedTag::new(SType::Type, "tag"), Origin::Builtin);
        items.show(false, false, &[vol_search], None, &[], None);
        let vol_search_tab = named(&items.root, "focus-id-tab");
        assert!(vol_search_tab.is_visible());
        let vol_search_img = descendants(&vol_search_tab)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .unwrap();
        assert!(vol_search_img.gicon().is_some());
        let vol_search_num = descendants(&vol_search_tab)
            .into_iter()
            .find(|w| w.has_css_class("origin-id-num"))
            .and_downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(vol_search_num.text(), "~");

        let vol_stack = [
            Item::new_empty(ItemId::Volatile(2), ItemKind::Tag),
            Item::new_empty(ItemId::Volatile(3), ItemKind::Volatile),
        ];
        items.show(false, false, &vol_stack, None, &[], None);
        let vol_stack_tab = named(&items.root, "focus-id-tab");
        assert!(vol_stack_tab.is_visible());
        let vol_stack_num = descendants(&vol_stack_tab)
            .into_iter()
            .find(|w| w.has_css_class("origin-id-num"))
            .and_downcast::<gtk::Label>()
            .unwrap();
        assert_eq!(vol_stack_num.text(), "~");
        assert!(descendants(&vol_stack_tab)
            .into_iter()
            .any(|w| w.has_css_class("origin-id-ellipsis")));
        assert_eq!(
            vol_stack_tab.tooltip_text().as_deref(),
            Some("2 件（未登録・ID なし）")
        );
        drain(&seen);
        emit_primary_click_release(&vol_stack_tab, 4.0, 4.0);
        let vol_stack_msgs = drain(&seen);
        assert!(
            !vol_stack_msgs.iter().any(|m| matches!(m, Msg::CopyText(_))),
            "{vol_stack_msgs:?}"
        );

        // 25-item stack shows ellipsis, caps tooltip at 20 + remainder,
        // and copies all stored item_id tags newline-separated.
        let stack: Vec<Item> = (0..25)
            .map(|i| {
                Item::new_empty(origin_stored(Origin::File, i), ItemKind::File)
            })
            .collect();
        items.show(false, false, &stack, None, &[], None);
        let stack_tab = named(&items.root, "focus-id-tab");
        assert!(stack_tab.is_visible());
        assert!(descendants(&stack_tab)
            .into_iter()
            .any(|w| w.has_css_class("origin-id-ellipsis")));
        let tip = stack_tab.tooltip_text().unwrap().to_string();
        assert!(tip.contains("25 件"), "{tip}");
        assert!(tip.contains("File(0)"), "{tip}");
        assert!(tip.contains("File(19)"), "{tip}");
        assert!(!tip.contains("File(20)"), "{tip}");
        assert!(tip.contains("他 5 件"), "{tip}");
        drain(&seen);
        emit_primary_click_release(&stack_tab, 4.0, 4.0);
        let want_copy: String = (0..25)
            .map(|i| format!("item_id:File({i})"))
            .collect::<Vec<_>>()
            .join("\n");
        let msgs = drain(&seen);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::CopyText(t) if t == &want_copy)),
            "{msgs:?}"
        );

        // Text Large preview places borderless ID cutout inside top-left
        // and offsets viewer bar past it so the title never overlaps.
        items.set_focus_preview_mode(FocusPreviewMode::Large);
        let readme = db.items("name:README.md").unwrap()[0].clone();
        items.show(
            false,
            false,
            std::slice::from_ref(&readme),
            None,
            &[],
            None,
        );
        let shell = named(&items.root, "focus-card-shell");
        let text_tab = named(&shell, "focus-id-tab");
        let text_card = descendants(&shell)
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .unwrap();
        let top_bar = named(&text_card, "focus-viewer-bar");
        assert!(text_card.has_css_class("focus-card-large"));
        assert!(!text_card.has_css_class("focus-card-has-tab"));
        assert!(text_tab.is_visible());
        assert!(descendants(&text_tab)
            .into_iter()
            .any(|w| w.has_css_class("origin-id-num")));
        assert!(crate::pump_until(std::time::Duration::from_secs(2), || {
            text_tab
                .compute_bounds(&shell)
                .is_some_and(|r| r.height() > 0.0)
                && text_card
                    .compute_bounds(&shell)
                    .is_some_and(|r| r.height() > 0.0)
                && top_bar
                    .compute_bounds(&shell)
                    .is_some_and(|r| r.width() > 0.0)
        }));
        let tab_rect = text_tab.compute_bounds(&shell).unwrap();
        let card_rect = text_card.compute_bounds(&shell).unwrap();
        let bar_rect = top_bar.compute_bounds(&shell).unwrap();
        assert!(
            (tab_rect.x() - (card_rect.x() + 2.0)).abs() <= 1.0,
            "tab={tab_rect:?} card={card_rect:?}"
        );
        assert!(
            (tab_rect.y() - (card_rect.y() + 2.0)).abs() <= 1.0,
            "tab={tab_rect:?} card={card_rect:?}"
        );
        assert!(
            bar_rect.x() >= tab_rect.x() + tab_rect.width() - 1.0,
            "bar={bar_rect:?} tab={tab_rect:?}"
        );

        // Image Large Viewer moves ID badge into HUD top bar.
        items.set_focus_preview_mode(FocusPreviewMode::Large);
        let cat = db.items("name:cat.png").unwrap()[0].clone();
        items.show(false, false, std::slice::from_ref(&cat), None, &[], None);
        assert!(!named(&items.root, "focus-id-tab").is_visible());
        let viewer_bar = named(&items.root, "focus-viewer-bar");
        let hud_id = named(&viewer_bar, "focus-viewer-id");
        assert!(hud_id.is_visible());
        drain(&seen);
        emit_primary_click_release(&hud_id, 4.0, 4.0);
        let want_cat = format!("item_id:{}", cat.id);
        let msgs = drain(&seen);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::CopyText(t) if t == &want_cat)),
            "{msgs:?}"
        );
    });
}

#[test]
fn focus_click_reuses_side_library_chips_and_keeps_preview_and_exclusions() {
    use crate::domain::tags::parse_tag;

    crate::on_gtk_thread(|| {
        let dir = TempHome::new("focus-click-reuse-chips");
        let db = Db::shared_samples();
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        app.window.set_default_size(1200, 780);
        app.window.present();
        crate::pump_until(std::time::Duration::from_secs(2), || {
            app.window.is_mapped() && app.window.width() > 0
        });
        pump_layout();
        let main_rs = db.items("name:main.rs").unwrap()[0].clone();
        let tag_project = parse_tag("project:selector").unwrap();
        let tag_status = parse_tag("status:todo").unwrap();

        let initial_lib = app.side.visible_library_tag_order_for_test();
        assert!(
            initial_lib.contains(&tag_project)
                && initial_lib.contains(&tag_status),
            "initial library must contain sample tags: {initial_lib:?}"
        );
        let survivor = initial_lib
            .iter()
            .find(|t| **t != tag_project && **t != tag_status)
            .expect("must have at least one non-attached library tag")
            .clone();
        let survivor_ptr = app
            .side
            .library_chip_widget_ptr_for_test(&survivor)
            .expect("survivor chip widget ptr");
        let project_ptr = app
            .side
            .library_chip_widget_ptr_for_test(&tag_project)
            .expect("project chip widget ptr");

        app.handle(Msg::StageTempItems(vec![main_rs.id])).unwrap();
        app.handle(Msg::ClearUnpinnedFinder).unwrap();
        app.handle(Msg::ClickItem {
            id: main_rs.id,
            ctrl: false,
            shift: false,
        })
        .unwrap();
        app.refresh();

        let card = descendants(app.list.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .expect("focus card");
        let tv = named(&card, "focus-preview-text")
            .downcast::<gtk::TextView>()
            .expect("focus text preview");
        assert!(
            crate::pump_until(std::time::Duration::from_secs(5), || {
                tv.buffer().tag_table().size() > 1
            }),
            "focus text preview must apply syntax highlight"
        );

        let attached = app.side.visible_attached_tag_order_for_test();
        assert!(attached.contains(&tag_project), "{attached:?}");
        assert!(attached.contains(&tag_status), "{attached:?}");
        let selected_frame = named(&app.side.inspector, "selected-tags-frame");
        assert!(!selected_frame.is_visible());
        let drawer_keys = app.list.focus.visible_tag_keys_for_test();
        assert!(
            drawer_keys.contains(&"project:selector".to_string())
                && drawer_keys.contains(&"status:todo".to_string()),
            "drawer must show attached tags in Medium mode: {drawer_keys:?}"
        );
        app.handle(Msg::SetFocusPreviewMode(FocusPreviewMode::Large))
            .unwrap();
        app.refresh();
        assert!(selected_frame.is_visible());
        app.handle(Msg::SetFocusPreviewMode(FocusPreviewMode::Medium))
            .unwrap();
        app.refresh();
        assert!(!selected_frame.is_visible());
        let focused_lib = app.side.visible_library_tag_order_for_test();
        assert!(
            focused_lib.contains(&tag_project)
                && focused_lib.contains(&tag_status),
            "attached tags must stay visible in library: {focused_lib:?}"
        );
        assert_eq!(
            app.side.library_chip_widget_ptr_for_test(&tag_project),
            Some(project_ptr),
            "attached library chip widget must be reused on focus"
        );
        assert_eq!(
            app.side.library_chip_widget_ptr_for_test(&survivor),
            Some(survivor_ptr),
            "surviving library chip widget must be reused on focus"
        );

        app.handle(Msg::ClickBackground).unwrap();
        app.refresh();

        let restored_lib = app.side.visible_library_tag_order_for_test();
        assert!(
            restored_lib.contains(&tag_project)
                && restored_lib.contains(&tag_status),
            "excluded tags must reappear on unfocus: {restored_lib:?}"
        );
        assert_eq!(
            app.side.library_chip_widget_ptr_for_test(&survivor),
            Some(survivor_ptr),
            "surviving library chip widget must be reused on unfocus"
        );
        assert_eq!(
            app.side.library_chip_widget_ptr_for_test(&tag_project),
            Some(project_ptr),
            "hidden library chip widget must be reused on unfocus"
        );
    });
}

#[test]
fn focus_preview_mode_persists_across_step_and_resets_on_close() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("focus-preview-session");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app = crate::app::App::new_for_test(db.clone(), &dir);
        let cat = db.items("name:cat.png").unwrap()[0].clone();
        let readme = db.items("name:README.md").unwrap()[0].clone();
        app.items = vec![cat.clone(), readme.clone()];

        app.focus_on(vec![cat.id]);
        app.refresh();
        assert_eq!(app.focus_preview_mode, FocusPreviewMode::Medium);
        assert!(app.list.focus.card.has_css_class("focus-card-medium"));

        app.handle(Msg::SetFocusPreviewMode(FocusPreviewMode::Large))
            .unwrap();
        app.refresh();
        assert_eq!(app.focus_preview_mode, FocusPreviewMode::Large);
        assert!(app.list.focus.card.has_css_class("focus-card-large"));

        // Stepping across preview kinds (image -> text -> image) keeps Large.
        app.handle(Msg::StepFocus(1)).unwrap();
        app.refresh();
        assert_eq!(app.focus_preview_mode, FocusPreviewMode::Large);
        assert!(app.list.focus.card.has_css_class("focus-card-large"));
        app.handle(Msg::StepFocus(-1)).unwrap();
        app.refresh();
        assert_eq!(app.focus_preview_mode, FocusPreviewMode::Large);
        assert!(app.list.focus.card.has_css_class("focus-card-large"));

        // Closing resets back to Medium on next open.
        app.handle(Msg::ClickBackground).unwrap();
        app.refresh();
        assert_eq!(app.focus_preview_mode, FocusPreviewMode::Medium);
        assert_eq!(
            app.list.focus.focus_preview_mode(),
            FocusPreviewMode::Medium
        );
        app.focus_on(vec![cat.id]);
        app.refresh();
        assert_eq!(app.focus_preview_mode, FocusPreviewMode::Medium);
        assert!(app.list.focus.card.has_css_class("focus-card-medium"));
        assert!(!app.list.focus.card.has_css_class("focus-card-large"));

        let prefs_path = dir.join(UI_PREFS_FILE);
        if prefs_path.exists() {
            let raw = fs::read_to_string(prefs_path).unwrap();
            assert!(!raw.contains("focus_preview_modes"), "{raw}");
        }
    });
}

#[test]
fn focus_card_medium_scales_across_large_medium_and_small_windows() {
    use std::time::Duration;

    crate::on_gtk_thread(|| {
        let (items, overlay, _seen, db) = setup_items();
        let readme = db.items("name:README.md").unwrap()[0].clone();
        let dimmer = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-dimmer"))
            .expect("focus dimmer");
        let card = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .expect("focus card");

        let wait_size = |w: i32, h: i32| {
            crate::pump_until(Duration::from_secs(2), || {
                (dimmer.width() - w).abs() <= 4
                    && (dimmer.height() - h).abs() <= 4
            });
            pump_layout();
        };

        // Large pane: expands proportionally (54% width, 72% height).
        let guard = crate::test_window(1100, 740, &overlay);
        items.show(
            false,
            false,
            std::slice::from_ref(&readme),
            Some(false),
            &[],
            None,
        );
        wait_size(1100, 740);
        let (lw, lh) = focus_medium_card_size(dimmer.width(), dimmer.height());
        assert!(lw > 500 && lh > 440, "expected growth: ({lw}, {lh})");
        assert_eq!((card.width(), card.height()), (lw, lh));
        drop(guard);

        // Medium pane: holds base size 500x440.
        let guard = crate::test_window(700, 550, &overlay);
        wait_size(700, 550);
        assert_eq!((card.width(), card.height()), (500, 440));
        drop(guard);

        // Small pane: shrinks inside frame margin (pane - 32).
        let guard = crate::test_window(480, 380, &overlay);
        wait_size(480, 380);
        let (sw, sh) = focus_medium_card_size(dimmer.width(), dimmer.height());
        assert!(sw < 500 && sh < 440, "expected shrink: ({sw}, {sh})");
        assert!(card.width() < 500, "card.width={}", card.width());
        assert!(card.height() < 440, "card.height={}", card.height());
        assert!(
            card.width() <= dimmer.width(),
            "card={} dimmer={}",
            card.width(),
            dimmer.width()
        );
        assert!(
            card.height() <= dimmer.height(),
            "card={} dimmer={}",
            card.height(),
            dimmer.height()
        );
        drop(guard);

        // Compact card: shrinks cleanly on narrow pane.
        let mut short_item =
            Item::new_empty(ItemId::Stored(109), ItemKind::Item);
        short_item
            .tags
            .push(TypedTag::new(SType::Name, "short"), Origin::User);
        let _guard = crate::test_window(360, 400, &overlay);
        items.show(false, false, &[short_item], Some(false), &[], None);
        wait_size(360, 400);
        let expected_compact = focus_compact_card_width(dimmer.width(), 0);
        assert!(expected_compact < 400);
        assert!(
            card.width() < 400 && card.width() <= dimmer.width(),
            "compact card.width={} dimmer.width={}",
            card.width(),
            dimmer.width()
        );
    });
}

#[test]
fn app_window_and_focus_card_shrink_together_with_css_and_titlebar() {
    use std::time::Duration;

    struct ScopedCss {
        display: gdk::Display,
        provider: gtk::CssProvider,
    }
    impl Drop for ScopedCss {
        fn drop(&mut self) {
            gtk::style_context_remove_provider_for_display(
                &self.display,
                &self.provider,
            );
        }
    }

    crate::on_gtk_thread(|| {
        let display = gdk::Display::default().expect("display");
        let provider = gtk::CssProvider::new();
        provider.load_from_string(crate::kit::style::MOCK_CSS);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let _css_guard = ScopedCss { display, provider };
        let dir = TempHome::new("focus-shrink-with-css");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app =
            crate::app::App::new_for_test_with_titlebar(db.clone(), &dir);
        app.window.present();
        crate::pump_until(Duration::from_secs(2), || {
            app.window.is_mapped() && app.window.width() > 0
        });
        pump_layout();

        let (win_min_w, _, _, _) =
            app.window.measure(gtk::Orientation::Horizontal, -1);
        assert!(
            win_min_w <= 600,
            "window min width must shrink below old lock: {win_min_w}"
        );

        let query_frame = descendants(app.bar.header.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("ttql-input-box"))
            .expect("query bar frame must exist");
        assert!(
            query_frame.width() >= 550,
            "query bar must still expand wide at 1200px: {}",
            query_frame.width()
        );

        let paned = descendants(app.window.upcast_ref())
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Paned>().ok())
            .expect("main Paned must exist");
        let dimmer = app.list.focus.dimmer.clone();
        let card = app.list.focus.card.clone();

        let readme = db.items("name:README.md").unwrap()[0].clone();
        app.focus_on(vec![readme.id]);
        app.refresh();
        crate::pump_until(Duration::from_secs(2), || card.width() >= 500);
        pump_layout();

        // Narrow center pane while focus card stays open.
        paned.set_position(360);
        crate::pump_until(Duration::from_secs(2), || {
            dimmer.width() > 0 && dimmer.width() <= 380 && card.width() < 400
        });
        pump_layout();
        assert!(
            card.width() <= dimmer.width() && card.width() < 400,
            "card={} dimmer={}",
            card.width(),
            dimmer.width()
        );
        let font_dec = named(&card, "focus-text-font-dec");
        assert!(!font_dec.is_visible(), "toolbar must hide when narrow");
        assert!(find_named(&card, "focus-more-actions-btn"));

        // Widen back: toolbar and inline buttons restore.
        paned.set_position(860);
        crate::pump_until(Duration::from_secs(2), || {
            dimmer.width() >= 600 && font_dec.is_visible()
        });
        pump_layout();
        assert!(font_dec.is_visible());

        // Compact card with long title also shrinks inside narrow center pane.
        let mut long_item =
            Item::new_empty(ItemId::Stored(199), ItemKind::Item);
        long_item.tags.push(
            TypedTag::new(SType::Name, "long_focus_item_title_".repeat(4)),
            Origin::User,
        );
        app.list
            .show(false, false, &[long_item], Some(false), &[], None);
        paned.set_position(340);
        crate::pump_until(Duration::from_secs(2), || {
            dimmer.width() > 0
                && dimmer.width() <= 360
                && card.width() <= dimmer.width()
        });
        pump_layout();
        assert!(
            card.width() <= dimmer.width(),
            "compact card={} dimmer={}",
            card.width(),
            dimmer.width()
        );
    });
}

#[test]
fn focus_card_tag_area_drawer_modes_filter_stowed_resize_and_large_fallback() {
    use crate::focus::tag_area::model::{
        FocusTagViewMode, COLOR_TYPE_MATCH, COLOR_TYPE_UNMATCH,
    };

    crate::on_gtk_thread(|| {
        let cap_dir = std::env::var_os("MOCK_FOCUS_CAPTURE_DIR")
            .map(std::path::PathBuf::from);
        let _css = ScopedCss::load();
        crate::kit::install_default_icon_theme();
        let _dark_css = cap_dir.as_ref().map(|dir| {
            fs::create_dir_all(dir).unwrap();
            ScopedCss::load_str(
                "@define-color theme_bg_color #242428;\n\
                 @define-color theme_base_color #1e1e22;\n\
                 @define-color theme_fg_color #f2f1f0;\n\
                 window, .background { background-color: #242428; \
                 color: #f2f1f0; }",
            )
        });
        let snap = |name: &str, widget: &gtk::Widget| {
            let Some(dir) = &cap_dir else {
                return;
            };
            let path = dir.join(name);
            let mut last_err = String::new();
            for _ in 0..8 {
                widget.queue_draw();
                pump(std::time::Duration::from_millis(40));
                match capture_widget_png(widget, &path) {
                    Ok((w, h)) if w > 0 && h > 0 => return,
                    Ok((w, h)) => last_err = format!("zero size {w}x{h}"),
                    Err(err) => last_err = err,
                }
            }
            panic!("capture {name} failed: {last_err}");
        };

        let dir = TempHome::new("focus-tag-area-drawer-e2e");
        let db = Rc::new(Db::with_samples().unwrap());
        let mut app =
            crate::app::App::new_for_test_with_titlebar(db.clone(), &dir);
        app.window.present();
        crate::pump_until(std::time::Duration::from_secs(2), || {
            app.window.is_mapped() && app.window.width() > 0
        });
        let readme = db.items("name:README.md").unwrap()[0].clone();
        app.handle(Msg::ClickItem {
            id: readme.id,
            ctrl: false,
            shift: false,
        })
        .unwrap();
        app.refresh();
        pump_layout();

        let win_child = app.window.child().unwrap();
        let shell = named(&app.list.root, "focus-card-shell");
        let panel = named(&shell, "fc-tag-panel");
        assert!(panel.is_visible());
        let selected_frame = named(&app.side.inspector, "selected-tags-frame");
        assert!(!selected_frame.is_visible());
        if app.list.focus.nav_prev.is_visible()
            && app.list.focus.nav_next.is_visible()
        {
            let dimmer = &app.list.focus.dimmer;
            let sb = shell.compute_bounds(dimmer).unwrap();
            let pb = app.list.focus.nav_prev.compute_bounds(dimmer).unwrap();
            let nb = app.list.focus.nav_next.compute_bounds(dimmer).unwrap();
            assert!(
                sb.x() >= pb.x() + pb.width() - 0.5,
                "shell overlaps nav_prev: shell={} prev={}",
                sb.x(),
                pb.x() + pb.width()
            );
            assert!(
                sb.x() + sb.width() <= nb.x() + 0.5,
                "shell overlaps nav_next: shell_end={} next={}",
                sb.x() + sb.width(),
                nb.x()
            );
        }
        snap("01_full_medium_tag_list.png", &win_child);
        snap("01_card_medium_tag_list.png", &shell);

        assert_eq!(
            app.ui_prefs.data.focus_tag_view_mode,
            FocusTagViewMode::TagList
        );
        let resize_handle = named(&shell, "fc-resize-handle");
        assert_eq!(
            resize_handle.cursor().and_then(|c| c.name()).as_deref(),
            Some("pointer")
        );
        let collapse_btn = named(&shell, "fc-collapse-btn");
        assert!(find_named(&collapse_btn, "fc-strip-chevron"));
        let motion_on = |w: &gtk::Widget| {
            let ctrls = w.observe_controllers();
            (0..ctrls.n_items())
                .filter_map(|i| ctrls.item(i))
                .find_map(|c| c.downcast::<gtk::EventControllerMotion>().ok())
                .expect("EventControllerMotion must exist")
        };
        let handle_motion = motion_on(&resize_handle);
        assert!(!collapse_btn.has_css_class("fc-strip-linked-hover"));
        handle_motion.emit_by_name::<()>("enter", &[&4.0_f64, &4.0_f64]);
        assert!(collapse_btn.has_css_class("fc-strip-linked-hover"));
        handle_motion.emit_by_name::<()>("leave", &[]);
        assert!(!collapse_btn.has_css_class("fc-strip-linked-hover"));

        let strip_motion = motion_on(&collapse_btn);
        assert!(!resize_handle.has_css_class("fc-end-cap-linked-hover"));
        strip_motion.emit_by_name::<()>("enter", &[&4.0_f64, &4.0_f64]);
        assert!(resize_handle.has_css_class("fc-end-cap-linked-hover"));
        strip_motion.emit_by_name::<()>("leave", &[]);
        assert!(!resize_handle.has_css_class("fc-end-cap-linked-hover"));

        let expanded_card_w = app.list.focus.card.width();
        let dimmer = app.list.focus.dimmer.clone();
        let exp_bounds = shell.compute_bounds(&dimmer).unwrap();
        let exp_left = exp_bounds.x();
        let exp_right =
            dimmer.width() as f32 - (exp_bounds.x() + exp_bounds.width());
        assert!(
            (exp_left - exp_right).abs() <= 2.0,
            "expanded focus shell must be centered: left={exp_left} right={exp_right}"
        );
        for kept in ["mtime", "parentdir", "extension", "size"] {
            assert!(
                !app.list.focus.tag_area.is_stowed_for_test(kept),
                "{kept} must remain in main by default"
            );
        }
        for stowed in [
            "name",
            "filename",
            "path",
            "stem",
            "is_dir",
            "itemfile",
            "itemfile_type",
            "itemdata",
            "filelink",
            "rank",
            "selector_rank_boost",
        ] {
            assert!(
                app.list.focus.tag_area.is_stowed_for_test(stowed),
                "{stowed} must be stowed by default"
            );
        }
        let main_scroll = named(&shell, "fc-main-scroll");
        let first_lbl = named(&main_scroll, "fc-row-label-col")
            .downcast::<gtk::Label>()
            .unwrap();
        assert!(first_lbl.has_css_class("fc-row-label-col"));
        let parent_row = named(&main_scroll, "fc-row-type-col")
            .downcast::<gtk::Label>()
            .unwrap();
        assert!(parent_row.wraps());

        // Collapse via message and verify narrow icon-only tab + end-cap.
        app.handle(Msg::SetFocusTagCollapsed(true)).unwrap();
        app.refresh();
        pump_layout();
        assert_eq!(app.list.focus.card.width(), expanded_card_w);
        let col_bounds = shell.compute_bounds(&dimmer).unwrap();
        assert!(
            (col_bounds.x() - exp_left).abs() <= 1.5,
            "collapsed shell must keep expanded left x: col={} exp={exp_left}",
            col_bounds.x()
        );
        let tab = named(&shell, "fc-collapsed-tab");
        assert!(tab.is_visible());
        assert!(find_named(&tab, "fc-collapsed-end-cap"));
        assert!(!find_named(&shell, "fc-tag-panel"));
        snap("02_card_collapsed.png", &shell);

        // Expand back and cycle through TagCloud -> LabelList -> TagList.
        app.handle(Msg::SetFocusTagCollapsed(false)).unwrap();
        app.handle(Msg::SetFocusTagViewMode(FocusTagViewMode::TagCloud))
            .unwrap();
        app.refresh();
        pump_layout();
        assert!(find_named(&shell, "fc-tag-panel"));
        snap("03_card_tag_cloud.png", &shell);

        app.handle(Msg::SetFocusTagViewMode(FocusTagViewMode::LabelList))
            .unwrap();
        app.refresh();
        pump_layout();
        assert!(find_named(&shell, "fc-tag-panel"));
        snap("04_card_label_list.png", &shell);

        app.handle(Msg::SetFocusTagViewMode(FocusTagViewMode::TagList))
            .unwrap();
        app.refresh();
        pump_layout();

        // Filter entry highlights matching characters and auto-expands stowed.
        let entry = named(&shell, "fc-filter-entry")
            .downcast::<gtk::Entry>()
            .unwrap();
        entry.set_text("proj");
        pump_layout();
        let ms = named(&shell, "fc-main-scroll");
        let proj_lbl = named(&ms, "fc-row-type-col")
            .downcast::<gtk::Label>()
            .unwrap();
        let markup = proj_lbl.label();
        assert!(
            markup.contains(COLOR_TYPE_MATCH)
                && markup.contains(COLOR_TYPE_UNMATCH),
            "expected filter highlight markup, got: {markup}"
        );
        snap("05_card_filter_proj.png", &shell);
        entry.set_text("README");
        pump_layout();
        assert!(find_named(&shell, "fc-stowed-drawer"));
        snap("06_card_filter_stowed.png", &shell);
        entry.set_text("");
        pump_layout();

        // Step selection with Up/Down messages.
        app.handle(Msg::FocusTagStepSelection(1)).unwrap();
        app.refresh();
        pump_layout();
        let selected_rows = descendants(&named(&shell, "fc-main-scroll"))
            .into_iter()
            .filter(|w| w.has_css_class("fc-list-row-selected"))
            .count();
        assert_eq!(selected_rows, 1);
        snap("07_card_selected_tag.png", &shell);

        // Large preview hides Focus Tag Area and shows Right Pane frame.
        app.handle(Msg::SetFocusPreviewMode(FocusPreviewMode::Large))
            .unwrap();
        app.refresh();
        pump_layout();
        assert!(!named(&shell, "fc-attach-slot").is_visible());
        assert!(selected_frame.is_visible());
        snap("08_full_large_preview.png", &win_child);

        // Returning to Medium restores drawer and hides Right Pane frame.
        app.handle(Msg::SetFocusPreviewMode(FocusPreviewMode::Medium))
            .unwrap();
        app.refresh();
        pump_layout();
        assert!(named(&shell, "fc-attach-slot").is_visible());
        assert!(!selected_frame.is_visible());

        if cap_dir.is_some() {
            app.handle(Msg::FocusType(ttfm::TagType::from("project")))
                .unwrap();
            app.refresh();
            pump_layout();
            snap("09_card_compact.png", &shell);
        }
    });
}
