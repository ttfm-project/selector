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
