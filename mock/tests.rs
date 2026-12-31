#[allow(dead_code)]
mod app;
#[allow(dead_code)]
mod browser;
mod domain;
mod focus;
#[allow(dead_code)]
mod inspector;
mod kit;
mod navigation;
mod operations;
mod query_bar;
#[allow(dead_code)]
mod stage;
#[allow(dead_code)]
#[cfg(test)]
mod test_support;

#[cfg(test)]
type GtkJob = Box<dyn FnOnce() + Send>;

#[cfg(test)]
fn run_gtk_loop(rx: std::sync::mpsc::Receiver<GtkJob>) {
    relm4::gtk::init().unwrap();
    crate::kit::install_default_icon_theme();
    while let Ok(job) = rx.recv() {
        job();
    }
}

#[cfg(test)]
fn start_gtk_worker() -> std::sync::mpsc::Sender<GtkJob> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("gtk-main".into())
        .spawn(move || run_gtk_loop(rx))
        .unwrap();
    tx
}

#[cfg(test)]
fn run_gtk_job(
    run: impl FnOnce() + Send + 'static,
    done_tx: std::sync::mpsc::SyncSender<std::thread::Result<()>>,
) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    done_tx.send(res).expect("caller waits on done_rx");
}

#[cfg(test)]
fn on_gtk_thread(run: impl FnOnce() + Send + 'static) {
    use std::sync::{mpsc, OnceLock};

    static TX: OnceLock<mpsc::Sender<GtkJob>> = OnceLock::new();
    let tx = TX.get_or_init(start_gtk_worker);
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let job: GtkJob = Box::new(move || run_gtk_job(run, done_tx));
    tx.send(job).unwrap();
    if let Err(payload) = done_rx.recv().unwrap() {
        std::panic::resume_unwind(payload);
    }
}

#[cfg(test)]
pub(crate) fn pump_until(
    timeout: std::time::Duration,
    mut ready: impl FnMut() -> bool,
) -> bool {
    use relm4::gtk::glib;
    let ctx = glib::MainContext::default();
    let deadline = std::time::Instant::now() + timeout;
    let mut first = true;
    loop {
        while ctx.iteration(false) {}
        if ready() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        if first {
            first = false;
            std::thread::yield_now();
        } else {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
pub(crate) fn assert_replace_mode_icon(btn: &relm4::gtk::Button) {
    use relm4::gtk::{self, gio, prelude::*};

    assert!(btn.label().is_none());
    let img = btn
        .child()
        .and_downcast::<gtk::Image>()
        .expect("replace mode button must show icon");
    assert_eq!(img.widget_name(), "click-replace-icon");
    assert!(img.has_css_class("icon-rotate-replace"));
    let file_icon = img
        .gicon()
        .and_downcast::<gio::FileIcon>()
        .expect("replace mode icon must use FileIcon");
    let base = file_icon
        .file()
        .basename()
        .and_then(|p| p.to_str().map(str::to_owned));
    assert_eq!(base.as_deref(), Some("arrow-symbolic.svg"));
}

#[cfg(test)]
pub(crate) fn widget_descendants(
    root: &relm4::gtk::Widget,
) -> Vec<relm4::gtk::Widget> {
    use relm4::gtk::prelude::*;

    let mut out = vec![root.clone()];
    let mut index = 0;
    while index < out.len() {
        let mut child = out[index].first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            out.push(widget);
        }
        index += 1;
    }
    out
}

#[cfg(test)]
pub(crate) struct TestWindowGuard(relm4::gtk::Window, relm4::gtk::Paned);

#[cfg(test)]
impl Drop for TestWindowGuard {
    fn drop(&mut self) {
        use relm4::gtk::{glib, prelude::*, Widget};
        GtkWindowExt::set_focus(&self.0, None::<&Widget>);
        self.1.set_start_child(None::<&Widget>);
        let ctx = glib::MainContext::default();
        while ctx.iteration(false) {}
    }
}

#[cfg(test)]
#[derive(Clone)]
struct TestStage {
    window: relm4::gtk::Window,
    h_paned: relm4::gtk::Paned,
    v_paned: relm4::gtk::Paned,
}

#[cfg(test)]
thread_local! {
    static SHARED_STAGE: std::cell::RefCell<Option<TestStage>> = const {
        std::cell::RefCell::new(None)
    };
}

#[cfg(test)]
pub(crate) fn test_window(
    width: i32,
    height: i32,
    child: &impl relm4::gtk::prelude::IsA<relm4::gtk::Widget>,
) -> TestWindowGuard {
    use relm4::gtk::{self, prelude::*, Orientation, Widget};
    use std::time::{Duration, Instant};

    let stage = SHARED_STAGE.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(stage) = slot.as_ref() {
            return stage.clone();
        }
        let win = gtk::Window::new();
        win.set_default_size(1240, 800);
        let h_paned = gtk::Paned::new(Orientation::Horizontal);
        let v_paned = gtk::Paned::new(Orientation::Vertical);
        let spacer_right = gtk::Box::new(Orientation::Vertical, 0);
        let spacer_bottom = gtk::Box::new(Orientation::Horizontal, 0);
        h_paned.set_start_child(Some(&v_paned));
        h_paned.set_end_child(Some(&spacer_right));
        h_paned.set_resize_start_child(false);
        h_paned.set_shrink_start_child(true);
        h_paned.set_resize_end_child(true);
        h_paned.set_shrink_end_child(true);
        v_paned.set_end_child(Some(&spacer_bottom));
        v_paned.set_resize_start_child(false);
        v_paned.set_shrink_start_child(true);
        v_paned.set_resize_end_child(true);
        v_paned.set_shrink_end_child(true);
        win.set_child(Some(&h_paned));
        let stage = TestStage {
            window: win,
            h_paned,
            v_paned,
        };
        *slot = Some(stage.clone());
        stage
    });

    GtkWindowExt::set_focus(&stage.window, None::<&Widget>);
    stage.v_paned.set_start_child(None::<&Widget>);
    stage.v_paned.set_start_child(Some(child));
    stage.h_paned.set_position(width);
    stage.v_paned.set_position(height);
    if !stage.window.is_visible() || !stage.window.is_mapped() {
        stage.window.present();
    } else {
        stage.v_paned.queue_resize();
        stage.h_paned.queue_resize();
    }

    pump_until(Duration::from_millis(250), || {
        stage.window.is_mapped() && child.width() > 0 && child.height() > 0
    });
    let mut last_size = (child.width(), child.height());
    let mut stable_since = Instant::now();
    pump_until(Duration::from_millis(60), || {
        let (min_w, _, _, _) = child.measure(Orientation::Horizontal, -1);
        let want_w = width.max(min_w);
        let (min_h, _, _, _) = child.measure(Orientation::Vertical, want_w);
        let want_h = height.max(min_h);
        let cur = (child.width(), child.height());
        if (cur.0 - want_w).abs() <= 2 && (cur.1 - want_h).abs() <= 2 {
            return true;
        }
        if cur != last_size {
            last_size = cur;
            stable_since = Instant::now();
            return false;
        }
        stable_since.elapsed() >= Duration::from_millis(18)
    });
    TestWindowGuard(stage.window, stage.v_paned)
}

#[cfg(test)]
mod tests {
    mod center_view_menu_and_thumbs_integration;
    mod click_mode_and_func_integration;
    mod focus_card_preview_integration;
    mod focus_editor_and_open_integration;
    mod harness;
    mod helpers;
    mod item_decal_dnd_integration;
    mod left_pane_integration;
    mod new_item_creation_integration;
    mod rank_auto_adjust_integration;
    mod right_pane_random_and_tag_edit;
    mod stage_stack_and_tag_selection;
    mod star_scroll_repro;
    mod visual_theme_capture;
}
