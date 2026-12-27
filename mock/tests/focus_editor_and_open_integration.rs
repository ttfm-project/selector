use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;
use ttfm::config::ConfirmMode;
use ttfm::edit::{DataInput, QueryType, WriteOptions};
use ttfm::types::{ItemId, SType};
use ttfm::{Item, ItemKind, Origin, TypedTag};

use super::helpers::{
    descendants, drain, has_named, listen, named, pump_layout, pump_once,
    AlwaysConfirm,
};
use crate::app::{editor_key_action, EditorKeyAction, Msg};
use crate::browser::Items;
use crate::domain::db::Db;
use crate::domain::prefs::{UiPrefsStore, UI_PREFS_FILE};
use crate::domain::tags::{id_query, tag_value};
use crate::focus::drafts::{content_hash, DraftStore, DRAFTS_SUBDIR};
use crate::focus::open_apps::{
    open_app_key_for, resolve_open_app, split_button_label, OpenAppPref,
    ResolvedOpenApp,
};
use crate::focus::preview::{
    item_editability, load_full_editable_text, Editability, FocusPreviewMode,
    INLINE_EDIT_MAX_BYTES,
};
use crate::kit::overlay::Panel;
use crate::kit::UiShell;
use crate::test_support::TempHome;

struct TestInlineInput {
    bytes: Vec<u8>,
}

impl DataInput for TestInlineInput {
    fn stdin(&mut self) -> anyhow::Result<Box<dyn std::io::Read + '_>> {
        anyhow::bail!("stdin unused")
    }

    fn check_terminal(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn open_editor(
        &mut self,
        _command: &str,
        file: &std::path::Path,
    ) -> anyhow::Result<bool> {
        fs::write(file, &self.bytes)?;
        Ok(true)
    }
}

fn button_text(btn: &gtk::Button) -> Option<String> {
    if let Some(label) = btn.label() {
        return Some(label.to_string());
    }
    descendants(btn.upcast_ref())
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Label>().ok())
        .map(|l| l.text().to_string())
}

fn button_icon_name(btn: &gtk::Button) -> Option<String> {
    descendants(btn.upcast_ref())
        .into_iter()
        .find_map(|w| w.downcast::<gtk::Image>().ok())
        .and_then(|img| img.icon_name().map(|s| s.to_string()))
}

fn setup_items(db: Rc<Db>) -> (Items, gtk::Overlay, Rc<RefCell<Vec<Msg>>>) {
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let shell = UiShell {
        tx,
        panel: Panel::new(&overlay),
    };
    let items = Items::new(&shell, db.clone());
    overlay.set_child(Some(&items.root));
    (items, overlay, listen(rx))
}

#[test]
fn split_button_label_and_override_persistence_work_for_itemfile_and_files() {
    let db = Db::with_samples().unwrap();
    let mut prompt = AlwaysConfirm;
    let created = db
        .edit_with_options(
            "new:::",
            Some("name:\"real-note.txt\""),
            QueryType::Tag,
            WriteOptions::noconfirm(),
            &mut prompt,
        )
        .unwrap();
    let real_id = created.edited_items[0];
    let real_if = db
        .search(&id_query(&[real_id]), ttfm::SearchOptions::default())
        .unwrap()
        .results
        .pop()
        .unwrap();
    crate::on_gtk_thread(move || {
        let dir = TempHome::new("open-override");
        let mut prefs = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        let db = Rc::new(db);
        let (items, overlay, seen) = setup_items(db.clone());
        let _win = crate::test_window(960, 700, &overlay);

        let readme = db.items("name:README.md").unwrap()[0].clone();
        assert_eq!(open_app_key_for(&readme).as_deref(), Some("md"));
        assert_eq!(
            resolve_open_app(&prefs.data.open_apps, &readme, true),
            ResolvedOpenApp::BuiltinEditor
        );
        assert_eq!(split_button_label(&ResolvedOpenApp::OsDefault), "開く");
        assert_eq!(split_button_label(&ResolvedOpenApp::BuiltinEditor), "編集");

        items.set_open_app_overrides(&prefs.data.open_apps);
        items.show(false, false, &[readme.clone()], Some(false), &[], None);
        pump_once();
        let open_btn = named(&items.root, "focus-open-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(button_text(&open_btn).as_deref(), Some("編集"));
        assert_eq!(
            button_icon_name(&open_btn).as_deref(),
            Some("document-edit-symbolic")
        );
        assert!(!open_btn.has_css_class("suggested-action"));
        assert!(has_named(&items.root, "focus-open-menu-btn"));
        assert!(!named(&items.root, "focus-open-menu-btn")
            .has_css_class("suggested-action"));
        assert!(descendants(items.root.upcast_ref())
            .iter()
            .any(|w| w.has_css_class("focus-action-hotkey")));
        assert!(descendants(items.root.upcast_ref())
            .iter()
            .any(|w| w.has_css_class("focus-kbd-return")));

        // Override "md" to OS default and persist to ui.toml.
        prefs
            .set_open_app_override("md".into(), Some(OpenAppPref::OsDefault))
            .unwrap();
        let reloaded = UiPrefsStore::load(dir.to_path_buf()).unwrap();
        assert!(dir.join(UI_PREFS_FILE).exists());
        assert_eq!(
            reloaded.data.open_apps.get("md"),
            Some(&OpenAppPref::OsDefault)
        );
        items.set_open_app_overrides(&reloaded.data.open_apps);
        items.show(false, false, &[readme.clone()], Some(false), &[], None);
        pump_once();
        let os_btn = named(&items.root, "focus-open-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(button_text(&os_btn).as_deref(), Some("開く"));
        assert_eq!(
            button_icon_name(&os_btn).as_deref(),
            Some("document-open-symbolic")
        );

        // Set up menu test with OS default active so clicking Selector radio switches it back.
        let menu_btn = named(&items.root, "focus-open-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        menu_btn.emit_clicked();
        pump_once();
        let menu = named(&overlay, "focus-open-apps-menu");
        let menu_labels: Vec<String> = descendants(&menu)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.text().to_string())
            .collect();
        assert!(menu_labels.iter().any(|l| l == "開く"), "{menu_labels:?}");
        assert!(menu_labels.iter().any(|l| l == "既定"), "{menu_labels:?}");
        assert!(
            menu_labels.iter().any(|l| l == "Selector"),
            "{menu_labels:?}"
        );
        assert!(
            !menu_labels.iter().any(|l| l == "内蔵テキストエディタ"),
            "{menu_labels:?}"
        );
        assert!(
            menu_labels.iter().any(|l| l == "OS 既定"),
            "{menu_labels:?}"
        );
        let seps: Vec<gtk::Separator> = descendants(&menu)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Separator>().ok())
            .collect();
        assert!(
            seps.iter()
                .any(|s| s.orientation() == gtk::Orientation::Horizontal),
            "expected horizontal header separator"
        );
        assert!(
            seps.iter()
                .any(|s| s.orientation() == gtk::Orientation::Vertical),
            "expected vertical column separator"
        );

        let selector_launch = named(&menu, "open-app-launch-selector")
            .downcast::<gtk::Button>()
            .unwrap();
        let selector_radio = named(&menu, "open-app-radio-selector")
            .downcast::<gtk::Button>()
            .unwrap();
        let row = selector_launch.parent().unwrap();
        let mut child = row.first_child();
        let mut saw_launch = false;
        let mut saw_sep = false;
        let mut saw_radio = false;
        while let Some(w) = child {
            if w == *selector_launch.upcast_ref::<gtk::Widget>() {
                saw_launch = true;
            } else if w.is::<gtk::Separator>() && saw_launch {
                saw_sep = true;
            } else if w == *selector_radio.upcast_ref::<gtk::Widget>()
                && saw_sep
            {
                saw_radio = true;
            }
            child = w.next_sibling();
        }
        assert!(
            saw_launch && saw_sep && saw_radio,
            "expected launch | sep | radio order"
        );

        let os_default_launch = descendants(&menu)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| {
                b.has_css_class("focus-open-app-btn")
                    && button_text(b).as_deref() == Some("OS 既定")
            })
            .expect("OS 既定 launch button must exist");
        let os_row = os_default_launch.parent().unwrap();
        let sel_row = selector_launch.parent().unwrap();
        assert!(os_row.has_css_class("focus-open-app-row-default"));
        assert!(!sel_row.has_css_class("focus-open-app-row-default"));
        assert!(descendants(&menu)
            .into_iter()
            .all(|w| !w.has_css_class("focus-app-default-active")));

        let menu_icons: Vec<String> = descendants(&menu)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Image>().ok())
            .filter_map(|img| img.icon_name().map(|s| s.to_string()))
            .collect();
        assert!(
            !menu_icons.iter().any(|n| n == "starred-symbolic"),
            "{menu_icons:?}"
        );
        assert!(
            menu_icons.iter().any(|n| n == "radio-checked-symbolic"),
            "{menu_icons:?}"
        );
        assert!(
            menu_icons.iter().any(|n| n == "radio-symbolic"),
            "{menu_icons:?}"
        );

        // Simulating App::refresh() between press and release must keep
        // the exact same button instances attached (never recreate rows).
        items.set_open_app_overrides(&prefs.data.open_apps);
        assert!(selector_launch.root().is_some());
        assert!(selector_radio.root().is_some());
        assert_eq!(
            named(&menu, "open-app-launch-selector"),
            *selector_launch.upcast_ref::<gtk::Widget>()
        );
        assert_eq!(
            named(&menu, "open-app-radio-selector"),
            *selector_radio.upcast_ref::<gtk::Widget>()
        );

        // Clicking radio keeps menu open and updates the same widgets in-place.
        drain(&seen);
        selector_radio.emit_clicked();
        pump_once();
        assert!(drain(&seen).iter().any(|m| matches!(
            m,
            Msg::SetOpenAppOverride {
                key,
                pref: None,
            } if key == "md"
        )));
        assert!(
            has_named(&overlay, "focus-open-apps-menu"),
            "radio click must keep open-apps menu open"
        );
        assert!(selector_launch.root().is_some());
        assert!(selector_radio.root().is_some());
        assert!(os_default_launch.root().is_some());
        assert!(sel_row.has_css_class("focus-open-app-row-default"));
        assert!(!os_row.has_css_class("focus-open-app-row-default"));
        assert_eq!(
            button_icon_name(&selector_radio).as_deref(),
            Some("radio-checked-symbolic")
        );
        let live_main_btn = named(&items.root, "focus-open-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(button_text(&live_main_btn).as_deref(), Some("編集"));
        assert_eq!(
            button_icon_name(&live_main_btn).as_deref(),
            Some("document-edit-symbolic")
        );

        // While Selector is default, clicking left "OS 既定" must still
        // emit OpenFocusedWith(ResolvedOpenApp::OsDefault) and close menu.
        drain(&seen);
        os_default_launch.emit_clicked();
        pump_once();
        assert!(drain(&seen).iter().any(|m| matches!(
            m,
            Msg::OpenFocusedWith(ResolvedOpenApp::OsDefault)
        )));
        assert!(!has_named(&overlay, "focus-open-apps-menu"));

        // Re-open menu and click left Selector button -> BuiltinEditor + close.
        menu_btn.emit_clicked();
        pump_once();
        let sel_launch_reopened = named(&overlay, "open-app-launch-selector")
            .downcast::<gtk::Button>()
            .unwrap();
        drain(&seen);
        sel_launch_reopened.emit_clicked();
        pump_once();
        assert!(drain(&seen).iter().any(|m| matches!(
            m,
            Msg::OpenFocusedWith(ResolvedOpenApp::BuiltinEditor)
        )));
        assert!(!has_named(&overlay, "focus-open-apps-menu"));

        // Stored item_kind:item defaults to 編集.
        let mut item = Item::new_empty(ItemId::Stored(99), ItemKind::Item);
        item.tags
            .push(TypedTag::new(SType::Name, "note"), Origin::User);
        items.show(false, false, &[item], Some(false), &[], None);
        pump_once();
        let item_btn = named(&items.root, "focus-open-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(button_text(&item_btn).as_deref(), Some("編集"));

        // Real DB `new:::` itemfile loaded via search defaults to 編集 + checked Selector radio.
        items.show(false, false, &[real_if], Some(false), &[], None);
        pump_once();
        let if_btn = named(&items.root, "focus-open-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(button_text(&if_btn).as_deref(), Some("編集"));
        let if_menu_btn = named(&items.root, "focus-open-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        if_menu_btn.emit_clicked();
        pump_once();
        let if_menu = named(&overlay, "focus-open-apps-menu");
        let if_selector_radio = descendants(&if_menu)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| b.widget_name() == "open-app-radio-selector")
            .expect("itemfile Selector radio button must exist");
        assert_eq!(
            button_icon_name(&if_selector_radio).as_deref(),
            Some("radio-checked-symbolic")
        );
    });
}

#[test]
fn inline_editor_state_icon_undo_redo_draft_and_save_controls_work() {
    crate::on_gtk_thread(|| {
        let home = TempHome::new("inline-editor");
        let drafts = DraftStore::new(home.to_path_buf());
        let db = Db::shared_samples();
        let (items, overlay, seen) = setup_items(db.clone());
        let _win = crate::test_window(960, 700, &overlay);
        let readme = db.items("name:README.md").unwrap()[0].clone();
        let saved = load_full_editable_text(&readme).unwrap();

        // Viewing mode: dim pencil icon button, NO undo/redo buttons.
        items.show(false, false, &[readme.clone()], Some(false), &[], None);
        pump_once();
        let state_btn = named(&items.root, "focus-edit-state-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(state_btn.has_css_class("focus-edit-icon-idle"));
        assert!(!has_named(&items.root, "focus-text-undo"));
        assert!(!has_named(&items.root, "focus-text-redo"));
        drain(&seen);
        state_btn.emit_clicked();
        assert!(drain(&seen)
            .iter()
            .any(|m| matches!(m, Msg::StartInlineEdit)));

        // Enter inline edit mode with no draft yet.
        items.set_focus_preview_mode(FocusPreviewMode::Large);
        items.begin_inline_edit(
            readme.id,
            saved.clone(),
            crate::focus::drafts::content_hash(&saved),
            None,
            None,
            drafts.clone(),
        );
        items.show(false, false, &[readme.clone()], Some(false), &[], None);
        pump_once();

        let tv = named(&items.root, "focus-preview-text")
            .downcast::<gtk::TextView>()
            .unwrap();
        assert!(tv.is_editable());
        assert!(tv.is_cursor_visible());
        assert!(descendants(items.root.upcast_ref())
            .iter()
            .any(|w| w.has_css_class("focus-preview-frame-editing")));
        assert!(descendants(items.root.upcast_ref())
            .iter()
            .any(|w| w.has_css_class("focus-edit-icon-active")));
        let dot = named(&items.root, "focus-edit-dirty-dot");
        assert!(!dot.is_visible());

        let undo_btn = named(&items.root, "focus-text-undo")
            .downcast::<gtk::Button>()
            .unwrap();
        let redo_btn = named(&items.root, "focus-text-redo")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!undo_btn.is_sensitive());
        assert!(!redo_btn.is_sensitive());
        let save_btn = named(&items.root, "focus-save-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(button_text(&save_btn).as_deref(), Some("書込"));
        assert_eq!(
            button_icon_name(&save_btn).as_deref(),
            Some("text-editor-symbolic")
        );
        assert!(!save_btn.has_css_class("suggested-action"));
        assert!(!has_named(&items.root, "focus-discard-btn"));
        let edit_btn_labels: Vec<String> = descendants(items.root.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .filter_map(|b| button_text(&b))
            .collect();
        assert!(
            !edit_btn_labels.iter().any(|l| l == "削除"),
            "{edit_btn_labels:?}"
        );
        assert!(
            edit_btn_labels.iter().any(|l| l == "仮留"),
            "{edit_btn_labels:?}"
        );
        assert!(
            edit_btn_labels.iter().any(|l| l == "閉じる"),
            "{edit_btn_labels:?}"
        );
        assert!(has_named(&items.root, "focus-more-actions-btn"));
        let kbd_texts: Vec<String> = descendants(items.root.upcast_ref())
            .into_iter()
            .filter(|w| w.has_css_class("focus-kbd"))
            .filter_map(|w| {
                descendants(&w)
                    .into_iter()
                    .find_map(|c| c.downcast::<gtk::Label>().ok())
                    .map(|l| l.text().to_string())
            })
            .collect();
        assert!(kbd_texts.iter().any(|t| t == "Ctrl"), "{kbd_texts:?}");
        assert!(kbd_texts.iter().any(|t| t == "S"), "{kbd_texts:?}");
        assert!(kbd_texts.iter().any(|t| t == "Esc"), "{kbd_texts:?}");

        // Edit text -> dirty dot appears, draft saved under selector/drafts.
        let buf = tv.buffer();
        let edited = format!("{saved}\nEdited line");
        buf.begin_user_action();
        let mut end = buf.end_iter();
        buf.insert(&mut end, "\nEdited line");
        buf.end_user_action();
        pump_once();
        assert!(dot.is_visible());
        assert!(undo_btn.is_sensitive());

        let flushed = items.flush_active_draft().unwrap();
        assert!(flushed);
        let draft_dir = home.join(DRAFTS_SUBDIR);
        assert!(draft_dir.is_dir());
        let loaded = drafts.load(readme.id).unwrap().unwrap();
        assert_eq!(loaded.text, edited);
        assert_eq!(loaded.base_hash, content_hash(&saved));

        // Undo reverts to saved text and removes draft; Redo restores it.
        undo_btn.emit_clicked();
        pump_once();
        let after_undo = buf
            .text(&buf.start_iter(), &buf.end_iter(), false)
            .to_string();
        assert_eq!(after_undo, saved);
        assert!(!dot.is_visible());
        assert!(redo_btn.is_sensitive());
        items.flush_active_draft().unwrap();
        assert!(drafts.load(readme.id).unwrap().is_none());

        redo_btn.emit_clicked();
        pump_once();
        let after_redo = buf
            .text(&buf.start_iter(), &buf.end_iter(), false)
            .to_string();
        assert_eq!(after_redo, edited);
        assert!(dot.is_visible());

        // Closing and re-opening restores draft as one undoable step.
        items.flush_active_draft().unwrap();
        items.end_inline_edit();
        items.show(false, false, &[], None, &[], None);
        pump_once();

        let restored = drafts.load(readme.id).unwrap().unwrap();
        items.begin_inline_edit(
            readme.id,
            saved.clone(),
            restored.base_hash,
            restored.fingerprint,
            Some(restored.text),
            drafts.clone(),
        );
        items.show(false, false, &[readme], Some(false), &[], None);
        pump_once();
        let tv2 = named(&items.root, "focus-preview-text")
            .downcast::<gtk::TextView>()
            .unwrap();
        let buf2 = tv2.buffer();
        assert_eq!(
            buf2.text(&buf2.start_iter(), &buf2.end_iter(), false)
                .as_str(),
            edited
        );
        assert!(buf2.can_undo());
        buf2.undo();
        pump_once();
        assert_eq!(
            buf2.text(&buf2.start_iter(), &buf2.end_iter(), false)
                .as_str(),
            saved
        );
    });
}

#[test]
fn save_updates_item_to_itemfile_and_gztext_and_real_file_inode() {
    use std::os::unix::fs::MetadataExt;

    let db = Db::with_samples().unwrap();

    // Item -> Itemfile via ttfm edit_with_data_input + renumbering.
    let mut prompt = AlwaysConfirm;
    let create_resp = db
        .edit_with_options(
            "new::",
            Some("name:\"draft-note\""),
            QueryType::Tag,
            WriteOptions::noconfirm(),
            &mut prompt,
        )
        .unwrap();
    let old_id = create_resp.edited_items[0];
    let mut input = TestInlineInput {
        bytes: b"hello itemdata".to_vec(),
    };
    let save_opts = WriteOptions {
        confirm: ConfirmMode::Never,
        text_editor: Some("selector-inline".into()),
        ..WriteOptions::noconfirm()
    };
    let save_resp = db
        .edit_with_data_input(
            &id_query(&[old_id]),
            Some("itemdata:"),
            QueryType::Tag,
            save_opts.clone(),
            &mut prompt,
            &mut input,
        )
        .unwrap();
    let new_id = save_resp
        .renumbered
        .iter()
        .find(|(from, _)| *from == old_id)
        .map(|(_, to)| *to)
        .or_else(|| save_resp.edited_items.first().copied())
        .unwrap();
    let saved_item = db.items(&id_query(&[new_id])).unwrap().pop().unwrap();
    assert_eq!(saved_item.item_kind, ItemKind::File);
    assert!(tag_value(&saved_item, SType::Itemfile).is_some());
    assert_eq!(
        load_full_editable_text(&saved_item).unwrap(),
        "hello itemdata"
    );

    // Save again to verify updating existing itemfile.
    let mut input2 = TestInlineInput {
        bytes: b"second revision".to_vec(),
    };
    db.edit_with_data_input(
        &id_query(&[new_id]),
        Some("itemdata:"),
        QueryType::Tag,
        save_opts,
        &mut prompt,
        &mut input2,
    )
    .unwrap();
    let rev2 = db.items(&id_query(&[new_id])).unwrap().pop().unwrap();
    assert_eq!(load_full_editable_text(&rev2).unwrap(), "second revision");

    // Real file save via App::save_inline_edit preserves inode.
    crate::on_gtk_thread(move || {
        let app_db = Rc::new(db);
        let dir = TempHome::new("save-real-file");
        let path = dir.join("doc.txt");
        fs::write(&path, "initial content\n").unwrap();
        let before_ino = fs::metadata(&path).unwrap().ino();
        let ids = app_db.register(std::slice::from_ref(&path)).unwrap();
        let file_id = ids[0];
        let updated = "updated real file content\n";
        let mut app = crate::app::App::new_for_test(app_db, &dir);
        app.focus_on(vec![file_id]);
        app.refresh();
        app.handle(Msg::StartInlineEdit).unwrap();
        app.refresh();
        let tv = named(&app.list.root, "focus-preview-text")
            .downcast::<gtk::TextView>()
            .unwrap();
        tv.buffer().set_text(updated);
        app.handle(Msg::SaveInlineEdit).unwrap();
        let after_ino = fs::metadata(&path).unwrap().ino();
        assert_eq!(before_ino, after_ino);
        assert_eq!(fs::read_to_string(&path).unwrap(), updated);
    });
}

#[test]
fn readonly_and_oversized_files_show_lock_icon_and_editor_key_routing() {
    let ctrl = gdk::ModifierType::CONTROL_MASK;
    let ctrl_shift =
        gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
    let none = gdk::ModifierType::empty();

    assert_eq!(
        editor_key_action(gdk::Key::s, ctrl, false),
        Some(EditorKeyAction::Save)
    );
    assert_eq!(
        editor_key_action(gdk::Key::y, ctrl, false),
        Some(EditorKeyAction::Redo)
    );
    assert_eq!(
        editor_key_action(gdk::Key::Escape, none, false),
        Some(EditorKeyAction::Escape)
    );
    assert_eq!(editor_key_action(gdk::Key::z, ctrl, false), None);
    assert_eq!(editor_key_action(gdk::Key::Z, ctrl_shift, false), None);
    assert_eq!(editor_key_action(gdk::Key::s, ctrl, true), None);

    let dir = TempHome::new("readonly-lock");
    let ro_path = dir.join("ro.txt");
    fs::write(&ro_path, "locked").unwrap();
    fs::set_permissions(&ro_path, fs::Permissions::from_mode(0o444)).unwrap();

    let big_path = dir.join("big.txt");
    let big = fs::File::create(&big_path).unwrap();
    big.set_len((INLINE_EDIT_MAX_BYTES + 1) as u64).unwrap();

    let make_item = |id: i64, p: &std::path::Path| {
        let mut item = Item::new_empty(ItemId::Stored(id), ItemKind::File);
        item.tags.push(
            TypedTag::new(
                SType::Parentdir,
                p.parent().unwrap().to_string_lossy().as_ref(),
            ),
            Origin::Builtin,
        );
        item.tags.push(
            TypedTag::new(
                SType::Filename,
                p.file_name().unwrap().to_string_lossy().as_ref(),
            ),
            Origin::File,
        );
        item
    };

    let ro_item = make_item(1, &ro_path);
    let big_item = make_item(2, &big_path);
    assert!(matches!(
        item_editability(&ro_item),
        Editability::ReadOnly(_)
    ));
    assert!(matches!(
        item_editability(&big_item),
        Editability::ReadOnly(_)
    ));

    crate::on_gtk_thread(move || {
        let db = Db::shared_samples();
        let (items, overlay, _seen) = setup_items(db);
        let _win = crate::test_window(960, 700, &overlay);
        items.show(false, false, &[ro_item], Some(false), &[], None);
        pump_once();
        assert!(descendants(items.root.upcast_ref())
            .iter()
            .any(|w| w.has_css_class("focus-edit-icon-locked")));
        assert!(!has_named(&items.root, "focus-edit-state-btn"));
    });
    fs::set_permissions(&ro_path, fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn neutral_actions_more_menu_and_inline_title_rename_work() {
    // End-to-end DB rename: user name overrides file name without renaming disk file.
    let db = Db::with_samples().unwrap();
    let readme_db = db.items("name:README.md").unwrap()[0].clone();
    let mut prompt = AlwaysConfirm;
    db.edit_with_options(
        &id_query(&[readme_db.id]),
        Some("name:\"Project Guide\""),
        QueryType::Tag,
        WriteOptions::noconfirm(),
        &mut prompt,
    )
    .unwrap();
    let renamed = db.items(&id_query(&[readme_db.id])).unwrap().pop().unwrap();
    assert_eq!(crate::domain::tags::item_title(&renamed), "Project Guide");
    assert!(crate::domain::tags::item_path(&renamed).unwrap().exists());
    db.edit_with_options(
        &id_query(&[readme_db.id]),
        Some("name:"),
        QueryType::Untag,
        WriteOptions::noconfirm(),
        &mut prompt,
    )
    .unwrap();
    let restored = db.items(&id_query(&[readme_db.id])).unwrap().pop().unwrap();
    assert_eq!(crate::domain::tags::item_title(&restored), "README.md");

    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (items, overlay, seen) = setup_items(db.clone());
        let _win = crate::test_window(960, 700, &overlay);

        let readme = db.items("name:README.md").unwrap()[0].clone();
        items.show(false, false, &[readme.clone()], Some(false), &[], None);
        pump_once();

        // All action buttons are neutral (no suggested/destructive classes).
        let card = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .unwrap();
        for w in descendants(&card) {
            if let Ok(b) = w.downcast::<gtk::Button>() {
                assert!(
                    !b.has_css_class("suggested-action")
                        && !b.has_css_class("destructive-action"),
                    "unexpected colored button: {:?}",
                    button_text(&b)
                );
            }
        }

        // Right ▾ menu holds neutral Delete with "Del" hint and emits DeleteFocused.
        let more_btn = named(&card, "focus-more-actions-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        more_btn.emit_clicked();
        pump_once();
        let more_menu = named(&overlay, "focus-more-actions-menu");
        let del_btn = named(&more_menu, "focus-delete-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap();
        assert!(!del_btn.has_css_class("destructive-action"));
        assert!(descendants(del_btn.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .any(|l| l.text() == "Del"));
        drain(&seen);
        del_btn.emit_clicked();
        pump_once();
        assert!(drain(&seen).iter().any(|m| matches!(m, Msg::DeleteFocused)));
        assert!(!has_named(&overlay, "focus-more-actions-menu"));

        // Inline title click -> Entry appears in Stack; Enter emits RenameFocusedItem.
        let title_slot = named(&card, "focus-title-slot")
            .downcast::<gtk::Stack>()
            .unwrap();
        let title_label = named(&card, "focus-title-label");
        let title_entry = named(&card, "focus-title-entry")
            .downcast::<gtk::Entry>()
            .unwrap();
        assert_eq!(title_slot.visible_child_name().as_deref(), Some("label"));
        let click = title_label
            .observe_controllers()
            .into_iter()
            .filter_map(|c| {
                c.ok().and_then(|o| o.downcast::<gtk::GestureClick>().ok())
            })
            .next()
            .expect("title label must have click controller");
        click.emit_by_name::<()>("released", &[&1i32, &5.0f64, &5.0f64]);
        pump_once();
        assert_eq!(title_slot.visible_child_name().as_deref(), Some("entry"));
        assert_eq!(title_entry.text().as_str(), "README.md");

        drain(&seen);
        title_entry.set_text("Project Guide");
        title_entry.emit_activate();
        pump_once();
        assert_eq!(title_slot.visible_child_name().as_deref(), Some("label"));
        assert!(drain(&seen).iter().any(|m| matches!(
            m,
            Msg::RenameFocusedItem(id, name)
                if *id == readme.id && name == "Project Guide"
        )));
    });
}

fn widget_bounds_in(
    widget: &gtk::Widget,
    ancestor: &gtk::Widget,
) -> (f32, f32, f32, f32) {
    let rect = widget
        .compute_bounds(ancestor)
        .expect("widget must compute bounds inside ancestor");
    (rect.x(), rect.y(), rect.width(), rect.height())
}

fn title_click_controller(label: &gtk::Widget) -> gtk::GestureClick {
    label
        .observe_controllers()
        .into_iter()
        .filter_map(|c| {
            c.ok().and_then(|o| o.downcast::<gtk::GestureClick>().ok())
        })
        .next()
        .expect("title label must have click controller")
}

fn title_escape_controller(entry: &gtk::Entry) -> gtk::EventControllerKey {
    entry
        .observe_controllers()
        .into_iter()
        .filter_map(|c| {
            c.ok()
                .and_then(|o| o.downcast::<gtk::EventControllerKey>().ok())
        })
        .next()
        .expect("title entry must have key controller")
}

fn assert_title_edit_keeps_bounds(
    items: &Items,
    overlay: &gtk::Overlay,
    card: &gtk::Widget,
    dimmer: &gtk::Widget,
    label_name: &str,
) {
    pump_layout();
    let before = widget_bounds_in(card, dimmer);
    let slot = named(card, "focus-title-slot")
        .downcast::<gtk::Stack>()
        .unwrap();
    assert!(slot.is_hhomogeneous(), "{label_name}: hhomogeneous");
    assert!(slot.is_vhomogeneous(), "{label_name}: vhomogeneous");
    let title_label = named(card, "focus-title-label");
    let title_entry = named(card, "focus-title-entry")
        .downcast::<gtk::Entry>()
        .unwrap();
    title_click_controller(&title_label)
        .emit_by_name::<()>("released", &[&1i32, &5.0f64, &5.0f64]);
    pump_once();
    assert_eq!(slot.visible_child_name().as_deref(), Some("entry"));
    let during = widget_bounds_in(card, dimmer);
    assert_eq!(before, during, "{label_name}: card moved on edit start");

    title_escape_controller(&title_entry).emit_by_name::<bool>(
        "key-pressed",
        &[&gdk::Key::Escape, &0u32, &gdk::ModifierType::empty()],
    );
    pump_once();
    assert_eq!(slot.visible_child_name().as_deref(), Some("label"));
    let after = widget_bounds_in(card, dimmer);
    assert_eq!(before, after, "{label_name}: card moved on edit cancel");
    let _ = (items, overlay);
}

#[test]
fn inline_title_edit_keeps_focus_card_bounds_unchanged_across_layouts() {
    crate::on_gtk_thread(|| {
        let db = Db::shared_samples();
        let (items, overlay, _seen) = setup_items(db.clone());
        let _win = crate::test_window(960, 700, &overlay);
        let dimmer = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-dimmer"))
            .unwrap();
        let card = descendants(items.root.upcast_ref())
            .into_iter()
            .find(|w| w.has_css_class("focus-card"))
            .unwrap();

        // Compact (short title)
        let mut short_item =
            Item::new_empty(ItemId::Stored(101), ItemKind::Item);
        short_item
            .tags
            .push(TypedTag::new(SType::Name, "a"), Origin::User);
        items.show(false, false, &[short_item], Some(false), &[], None);
        assert_title_edit_keeps_bounds(
            &items,
            &overlay,
            &card,
            &dimmer,
            "compact-short",
        );

        // Compact (long title > 400px)
        let mut long_item =
            Item::new_empty(ItemId::Stored(102), ItemKind::Item);
        let long_name = "long_focus_item_title_".repeat(4);
        long_item
            .tags
            .push(TypedTag::new(SType::Name, long_name), Origin::User);
        items.show(false, false, &[long_item], Some(false), &[], None);
        assert_title_edit_keeps_bounds(
            &items,
            &overlay,
            &card,
            &dimmer,
            "compact-long",
        );

        // FixedMedium text preview
        let readme = db.items("name:README.md").unwrap()[0].clone();
        items.show(false, false, &[readme.clone()], Some(false), &[], None);
        assert_title_edit_keeps_bounds(
            &items,
            &overlay,
            &card,
            &dimmer,
            "medium-text",
        );

        // FixedMedium image preview
        let cat = db.items("name:cat.png").unwrap()[0].clone();
        items.show(false, false, &[cat], Some(false), &[], None);
        assert_title_edit_keeps_bounds(
            &items,
            &overlay,
            &card,
            &dimmer,
            "medium-image",
        );

        // Large text preview: focus-viewer-bar height must not shift.
        items.set_focus_preview_mode(FocusPreviewMode::Large);
        items.show(false, false, &[readme], Some(false), &[], None);
        assert!(crate::pump_until(
            std::time::Duration::from_secs(2),
            || card.width() == dimmer.width()
                && card.height() == dimmer.height()
                && dimmer.width() > 0
        ));
        let bar = named(&card, "focus-viewer-bar");
        let bar_before = widget_bounds_in(&bar, &card);
        assert_title_edit_keeps_bounds(
            &items,
            &overlay,
            &card,
            &dimmer,
            "large-text",
        );
        let bar_after = widget_bounds_in(&bar, &card);
        assert_eq!(bar_before.3, bar_after.3, "large-text viewer bar height");
    });
}

#[test]
fn inline_edit_save_updates_text_file_thumbnail_in_grid() {
    use std::time::Duration;

    use crate::browser::prefs::CardSize;

    let thumb_lines = |root: &gtk::Widget| -> Vec<String> {
        descendants(root)
            .into_iter()
            .filter(|w| w.has_css_class("thumb-text-line"))
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.text().to_string())
            .collect()
    };

    let db = Db::with_samples().unwrap();
    crate::on_gtk_thread(move || {
        let app_db = Rc::new(db);
        let dir = TempHome::new("inline-edit-thumb-refresh");
        let path = dir.join("doc_thumb.txt");
        fs::write(&path, "INITIAL_THUMB_LINE\nsecond\n").unwrap();
        let file_id = app_db.register(std::slice::from_ref(&path)).unwrap()[0];

        let mut app = crate::app::App::new_for_test(app_db, &dir);
        app.set_query("name:doc_thumb.txt").unwrap();
        app.handle(Msg::SetGridCardSize(CardSize::Thumb4)).unwrap();
        app.refresh();
        app.window.set_default_size(1000, 700);
        app.window.present();

        let grid = named(&app.list.root, "items-grid-view");
        assert!(
            crate::pump_until(Duration::from_secs(5), || {
                thumb_lines(&grid)
                    .iter()
                    .any(|line| line.contains("INITIAL_THUMB_LINE"))
            }),
            "initial thumbnail text must render: {:?}",
            thumb_lines(&grid)
        );

        for (next_text, expected, old) in [
            (
                "EDITED_THUMB_FIRST_LINE\nsecond",
                "EDITED_THUMB_FIRST_LINE",
                "INITIAL_THUMB_LINE",
            ),
            (
                "EDITED_THUMB_SECOND_LINE\n",
                "EDITED_THUMB_SECOND_LINE",
                "EDITED_THUMB_FIRST_LINE",
            ),
        ] {
            app.focus_on(vec![file_id]);
            app.refresh();
            app.handle(Msg::StartInlineEdit).unwrap();
            app.refresh();
            let tv = named(&app.list.root, "focus-preview-text")
                .downcast::<gtk::TextView>()
                .unwrap();
            tv.buffer().set_text(next_text);
            app.handle(Msg::SaveInlineEdit).unwrap();
            app.refresh();

            assert!(
                crate::pump_until(Duration::from_secs(5), || {
                    let lines = thumb_lines(&grid);
                    lines.iter().any(|l| l.contains(expected))
                        && !lines.iter().any(|l| l.contains(old))
                }),
                "thumbnail must update to {expected}: {:?}",
                thumb_lines(&grid)
            );
        }
        app.window.close();
    });
}
