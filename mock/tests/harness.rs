use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::prelude::*;

#[test]
fn pump_until_exits_early_when_condition_is_already_met() {
    crate::on_gtk_thread(|| {
        let start = Instant::now();
        assert!(crate::pump_until(Duration::from_secs(2), || true));
        assert!(start.elapsed() < Duration::from_millis(200));
    });
}

#[test]
fn test_window_reuses_window_resizes_and_clears_child_on_drop() {
    crate::on_gtk_thread(|| {
        let a = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let guard_a = crate::test_window(900, 500, &a);
        let root_a = a.root().unwrap();
        assert!((a.width() - 900).abs() <= 2, "w={}", a.width());
        assert!((a.height() - 500).abs() <= 2, "h={}", a.height());
        drop(guard_a);
        assert!(a.parent().is_none());

        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let _guard_b = crate::test_window(300, 260, &b);
        let root_b = b.root().unwrap();
        assert_eq!(root_a, root_b);
        assert!((b.width() - 300).abs() <= 2, "w={}", b.width());
        assert!((b.height() - 260).abs() <= 2, "h={}", b.height());
    });
}

#[test]
fn capture_widget_png_renders_styled_focus_card_to_valid_png() {
    use std::rc::Rc;

    use super::helpers::{capture_widget_png, named, pump, ScopedCss};
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::test_support::TempHome;
    use crate::ui::items::Items;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    crate::on_gtk_thread(|| {
        let _css = ScopedCss::load();
        let db = Rc::new(Db::with_samples().unwrap());
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db: db.clone(),
            panel: Panel::new(&overlay),
        };
        let items = Items::new(&ctx);
        overlay.set_child(Some(&items.root));
        let _win = crate::test_window(960, 700, &overlay);

        let readme = db.items("name:README.md").unwrap()[0].clone();
        items.show(false, false, &[readme], Some(false), None);
        pump(Duration::from_millis(40));
        named(&items.root, "focus-open-menu-btn")
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
        pump(Duration::from_millis(40));

        let dir = TempHome::new("gtk4-png-capture");
        let out = dir.join("focus_overlay.png");
        let (w, h) = capture_widget_png(&overlay, &out).unwrap();
        assert!(w >= 950 && h >= 690, "unexpected size {w}x{h}");

        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.len() > 2048, "png too small: {}", bytes.len());
        assert!(
            bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "invalid PNG header"
        );
        if let Some(dst) =
            std::env::var_os("SELECTOR_CAPTURE_OUT").filter(|v| !v.is_empty())
        {
            if let Some(parent) = std::path::Path::new(&dst).parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::copy(&out, dst).unwrap();
        }
    });
}
