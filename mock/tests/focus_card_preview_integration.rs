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
    descendants, drain, has_named as find_named, listen, named,
};
use crate::app::{
    blocked_by_delete_preview, copy_image_to_clipboard, focus_key_action,
    KeyAction, Msg,
};
use crate::model::db::Db;
use crate::model::preview::{
    fit_image_scale, step_focus_id, FocusNav, FocusPreviewMode, PreviewKind,
    TEXT_INITIAL_BYTES,
};
use crate::model::tags::item_path;
use crate::model::ui_prefs::{
    focus_preview_enabled_in, UiPrefsStore, UI_PREFS_FILE,
};
use crate::test_support::TempHome;
use crate::ui::items::Items;
use crate::ui::overlay::Panel;
use crate::ui::Ctx;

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

        let mut note = Item::new_empty(ItemId::Stored(9001), ItemKind::Note);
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
        let sub_pos = labels.iter().position(|t| t == "sub_folder").unwrap();
        let alpha_pos = labels.iter().position(|t| t == "alpha.txt").unwrap();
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
    assert!(
        focus_key_action(gdk::Key::Left, none, false, false, false, false)
            .is_none()
    );
    assert!(
        focus_key_action(gdk::Key::c, ctrl, true, true, false, false).is_none()
    );
    assert!(!blocked_by_delete_preview(
        &Msg::SetFocusPreviewMode(PreviewKind::Image, FocusPreviewMode::Large),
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
        items.show(false, false, std::slice::from_ref(&cat), Some(false), None);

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
        items.show(false, false, std::slice::from_ref(&cat), Some(false), None);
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
