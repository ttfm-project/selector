use std::cell::Cell;
use std::fs;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};

use super::{
    build_close_button, build_mode_switcher, build_nav_pos_label,
    build_preview_body, PreparedImageViewer,
};
use crate::app::Msg;
use crate::model::preview::{
    FocusNav, FocusPreviewMode, PreviewContent, PreviewKind,
    TEXT_FONT_SIZE_DEFAULT,
};
use crate::test_support::TempHome;

fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        out.push(node.clone());
        let mut child = node.first_child();
        while let Some(next) = child {
            stack.push(next.clone());
            child = next.next_sibling();
        }
    }
    out
}

#[test]
fn preview_builders_support_two_slot_modes_close_and_viewer() {
    crate::on_gtk_thread(|| {
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = seen.clone();
        relm4::gtk::glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                sink.borrow_mut().push(msg);
            }
        });
        let modes = build_mode_switcher(
            PreviewKind::Image,
            FocusPreviewMode::Medium,
            &tx,
        );
        let mut names = Vec::new();
        let mut icons = Vec::new();
        let mut cur = modes.first_child();
        while let Some(child) = cur {
            if let Ok(b) = child.clone().downcast::<gtk::Button>() {
                names.push(b.widget_name().to_string());
                let icon = descendants(b.upcast_ref())
                    .into_iter()
                    .find_map(|w| w.downcast::<gtk::Image>().ok())
                    .and_then(|img| img.icon_name().map(|s| s.to_string()));
                icons.push(icon);
            }
            cur = child.next_sibling();
        }
        assert_eq!(names, vec!["focus-mode-large"]);
        assert_eq!(icons, vec![Some("view-fullscreen-symbolic".to_string())]);

        let modes_large = build_mode_switcher(
            PreviewKind::Image,
            FocusPreviewMode::Large,
            &tx,
        );
        let restore_btn = modes_large
            .first_child()
            .and_downcast::<gtk::Button>()
            .unwrap();
        assert_eq!(restore_btn.widget_name(), "focus-mode-medium");
        let restore_icon = descendants(restore_btn.upcast_ref())
            .into_iter()
            .find_map(|w| w.downcast::<gtk::Image>().ok())
            .and_then(|img| img.icon_name().map(|s| s.to_string()));
        assert_eq!(restore_icon.as_deref(), Some("view-restore-symbolic"));

        let pos = build_nav_pos_label(FocusNav {
            index: 0,
            total: 2,
            has_more: true,
        });
        assert_eq!(pos.text(), "1 / 2+");

        let close = build_close_button(&tx);
        close.emit_clicked();
        let main = relm4::gtk::glib::MainContext::default();
        while main.iteration(false) {}
        assert!(seen
            .borrow()
            .iter()
            .any(|m| matches!(m, Msg::ClickBackground)));

        let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
        let dir = TempHome::new("preview-widget-test");
        let bad_img = dir.join("broken.png");
        fs::write(&bad_img, b"not-a-png").unwrap();
        assert!(build_preview_body(
            &PreviewContent::Image {
                path: bad_img.clone()
            },
            FocusPreviewMode::Medium,
            None,
            &font_size,
            &tx,
        )
        .is_none());
        assert!(PreparedImageViewer::prepare(&bad_img).is_none());

        let empty_dir = build_preview_body(
            &PreviewContent::Directory {
                entries: Vec::new(),
                truncated: false,
            },
            FocusPreviewMode::Medium,
            None,
            &font_size,
            &tx,
        )
        .expect("empty dir renders");
        let labels: Vec<String> = descendants(&empty_dir.body)
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Label>().ok())
            .map(|l| l.text().to_string())
            .collect();
        assert!(labels.iter().any(|t| t == "空のディレクトリ"));
    });
}

#[test]
fn overlay_detaches_side_nav_hud_controllers() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("preview-hud-detach");
        let img = dir.join("tiny.png");
        let tex = gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_static(&[0, 128, 255, 255]),
            4,
        );
        fs::write(&img, &tex.save_to_png_bytes()).unwrap();

        let nav_prev = gtk::Button::with_label("◀");
        let nav_next = gtk::Button::with_label("▶");
        let base_prev = nav_prev.observe_controllers().n_items();
        let base_next = nav_next.observe_controllers().n_items();

        let viewer = PreparedImageViewer::prepare(&img).expect("valid png");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let overlay =
            viewer.build_overlay(&top, &actions, &[&nav_prev, &nav_next], None);
        let host = gtk::Box::new(gtk::Orientation::Vertical, 0);
        host.append(&overlay);
        assert_eq!(nav_prev.observe_controllers().n_items(), base_prev + 1);
        assert_eq!(nav_next.observe_controllers().n_items(), base_next + 1);

        host.remove(&overlay);
        assert_eq!(nav_prev.observe_controllers().n_items(), base_prev);
        assert_eq!(nav_next.observe_controllers().n_items(), base_next);
        assert!(!nav_prev.has_css_class("focus-hud-hidden"));
        assert!(nav_prev.can_target());
        assert!(!nav_next.has_css_class("focus-hud-hidden"));
        assert!(nav_next.can_target());

        let viewer2 = PreparedImageViewer::prepare(&img).expect("valid png");
        let top2 = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let actions2 = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let overlay2 = viewer2.build_overlay(
            &top2,
            &actions2,
            &[&nav_prev, &nav_next],
            None,
        );
        assert_eq!(nav_prev.observe_controllers().n_items(), base_prev + 1);
        assert_eq!(nav_next.observe_controllers().n_items(), base_next + 1);
        drop(overlay2);
        assert_eq!(nav_prev.observe_controllers().n_items(), base_prev);
        assert_eq!(nav_next.observe_controllers().n_items(), base_next);
    });
}

#[test]
fn text_preview_applies_syntax_highlight_and_font_size_controls() {
    crate::on_gtk_thread(|| {
        let (tx, rx) = relm4::channel::<Msg>();
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = seen.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(msg) = rx.recv().await {
                sink.borrow_mut().push(msg);
            }
        });
        let dir = TempHome::new("preview-text-hl-font");
        let rs_path = dir.join("main.rs");
        let code = "fn main() {\n    // comment\n    let s = \"hi\";\n}";
        fs::write(&rs_path, code).unwrap();
        let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
        let built = build_preview_body(
            &PreviewContent::Text {
                text: code.to_string(),
                source_path: Some(rs_path),
                loaded_bytes: code.len(),
                total_bytes: code.len(),
                truncated: false,
            },
            FocusPreviewMode::Large,
            None,
            &font_size,
            &tx,
        )
        .expect("text preview");
        let tv = descendants(&built.body)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::TextView>().ok())
            .expect("text view");
        assert_eq!(tv.wrap_mode(), gtk::WrapMode::WordChar);
        let table = tv.buffer().tag_table();
        assert!(table.lookup("focus-text-font-size").is_some());
        assert!(table.size() > 1, "expected highlight tags in tag table");

        let bar = built.toolbar.expect("large toolbar");
        let by_name = |root: &gtk::Box, name: &str| {
            descendants(root.upcast_ref())
                .into_iter()
                .find_map(|w| {
                    (w.widget_name() == name)
                        .then(|| w.downcast::<gtk::Button>().ok())
                        .flatten()
                })
                .expect(name)
        };
        let inc = by_name(&bar, "focus-text-font-inc");
        let dec = by_name(&bar, "focus-text-font-dec");
        let reset = by_name(&bar, "focus-text-font-reset");
        assert_eq!(reset.label().as_deref(), Some("13px"));

        inc.emit_clicked();
        assert_eq!(font_size.get(), 14);
        assert_eq!(reset.label().as_deref(), Some("14px"));
        dec.emit_clicked();
        assert_eq!(font_size.get(), 13);
        inc.emit_clicked();
        reset.emit_clicked();
        assert_eq!(font_size.get(), TEXT_FONT_SIZE_DEFAULT);
        let main = glib::MainContext::default();
        while main.iteration(false) {}
        assert!(seen
            .borrow()
            .iter()
            .any(|m| matches!(m, Msg::SetFocusTextFontSize(14))));

        let note = build_preview_body(
            &PreviewContent::Text {
                text: "plain memo".to_string(),
                source_path: None,
                loaded_bytes: 10,
                total_bytes: 10,
                truncated: false,
            },
            FocusPreviewMode::Medium,
            None,
            &font_size,
            &tx,
        )
        .expect("note preview");
        let note_tv = descendants(&note.body)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::TextView>().ok())
            .expect("note text view");
        assert_eq!(note_tv.buffer().tag_table().size(), 1);
        assert_eq!(note_tv.wrap_mode(), gtk::WrapMode::None);
        let note_bar = note.toolbar.expect("medium text toolbar");
        let _ = by_name(&note_bar, "focus-text-font-dec");
        let note_reset = by_name(&note_bar, "focus-text-font-reset");
        let note_inc = by_name(&note_bar, "focus-text-font-inc");
        note_inc.emit_clicked();
        assert_eq!(font_size.get(), TEXT_FONT_SIZE_DEFAULT + 1);
        assert_eq!(note_reset.label().as_deref(), Some("14px"));

        let huge = format!("{}{}", "a\n".repeat(7000), "z".repeat(5000));
        let huge_built = build_preview_body(
            &PreviewContent::Text {
                text: huge.clone(),
                source_path: None,
                loaded_bytes: huge.len(),
                total_bytes: huge.len(),
                truncated: false,
            },
            FocusPreviewMode::Large,
            None,
            &font_size,
            &tx,
        )
        .expect("huge text preview");
        let huge_tv = descendants(&huge_built.body)
            .into_iter()
            .find_map(|w| w.downcast::<gtk::TextView>().ok())
            .expect("huge text view");
        assert_eq!(huge_tv.wrap_mode(), gtk::WrapMode::None);
        let huge_bar = huge_built.toolbar.expect("huge toolbar");
        let wrap_btn = descendants(huge_bar.upcast_ref())
            .into_iter()
            .find_map(|w| {
                (w.widget_name() == "focus-text-wrap")
                    .then(|| w.downcast::<gtk::ToggleButton>().ok())
                    .flatten()
            })
            .expect("wrap toggle");
        assert!(!wrap_btn.is_active());
        wrap_btn.set_active(true);
        assert_eq!(huge_tv.wrap_mode(), gtk::WrapMode::WordChar);
    });
}

#[test]
fn large_image_canvas_cursor_name_matches_zoom_and_drag() {
    use super::{canvas_cursor_name, ImageZoom};

    assert_eq!(canvas_cursor_name(ImageZoom::AutoFit, false), None);
    assert_eq!(canvas_cursor_name(ImageZoom::AutoFit, true), None);
    assert_eq!(canvas_cursor_name(ImageZoom::FitFill, false), None);
    assert_eq!(canvas_cursor_name(ImageZoom::FitFill, true), None);
    assert_eq!(
        canvas_cursor_name(ImageZoom::Scale(1.0), false),
        Some("grab")
    );
    assert_eq!(
        canvas_cursor_name(ImageZoom::Scale(1.0), true),
        Some("grabbing")
    );
    assert_eq!(
        canvas_cursor_name(ImageZoom::Scale(2.0), false),
        Some("grab")
    );
}

#[test]
fn large_image_viewer_updates_canvas_cursor_on_zoom() {
    crate::on_gtk_thread(|| {
        let dir = TempHome::new("preview-pan-cursor");
        let img = dir.join("tiny.png");
        let tex = gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_static(&[0, 128, 255, 255]),
            4,
        );
        fs::write(&img, &tex.save_to_png_bytes()).unwrap();

        let viewer = PreparedImageViewer::prepare(&img).expect("valid png");
        assert!(viewer.canvas.cursor().is_none());

        let by_name = |name: &str| -> gtk::Button {
            descendants(viewer.toolbar().upcast_ref())
                .into_iter()
                .find_map(|w| {
                    (w.widget_name() == name)
                        .then(|| w.downcast::<gtk::Button>().ok())
                        .flatten()
                })
                .expect(name)
        };
        by_name("focus-image-zoom-100").emit_clicked();
        let grab_name = viewer
            .canvas
            .cursor()
            .and_then(|c| c.name())
            .map(|s| s.to_string());
        assert_eq!(grab_name.as_deref(), Some("grab"));

        by_name("focus-image-zoom-fit").emit_clicked();
        assert!(viewer.canvas.cursor().is_none());
    });
}

#[test]
fn text_editor_buffer_has_no_strong_reference_cycle() {
    use super::{build_text_editor_preview, TextEditInit};
    use crate::model::drafts::{content_hash, DraftStore};
    use ttfm::types::ItemId;

    crate::on_gtk_thread(|| {
        let dir = TempHome::new("preview-editor-no-cycle");
        let (tx, _rx) = relm4::channel::<Msg>();
        let font_size = Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT));
        let dirty_dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let init = TextEditInit {
            item_id: ItemId::Stored(1),
            base_text: "hello".into(),
            base_hash: content_hash("hello"),
            fingerprint: None,
            generation: 1,
            restored_draft: None,
            draft_store: DraftStore::new(dir.to_path_buf()),
            dirty_dot,
        };
        let built = build_text_editor_preview(
            None,
            FocusPreviewMode::Medium,
            &font_size,
            &tx,
            init,
        );
        let weak_buf = built.editor.as_ref().unwrap().buffer.downgrade();
        drop(built);
        assert!(
            weak_buf.upgrade().is_none(),
            "ActiveTextEditor and TextBuffer must not form a reference cycle"
        );
    });
}
