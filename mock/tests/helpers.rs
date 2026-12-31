use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{gdk, glib};
use ttfm::edit::confirm::{
    ConfirmPrompt, ConfirmSummary, ConflictChoice, HardlinkChoice,
    IncludeDirChoice, NonEmptyDirChoice, ReplaceChoice, TargetConflict,
};
use ttfm::edit::FsMove;
use ttfm::itemfile::PlannedVilla;
use ttfm::types::{ItemId, Label};
use ttfm::TagType;

use crate::app::Msg;
use crate::kit::style::MOCK_CSS;

pub(super) fn pump(duration: Duration) {
    let main = glib::MainContext::default();
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        while main.iteration(false) {}
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(super) fn pump_once() {
    let main = glib::MainContext::default();
    while main.iteration(false) {}
}

pub(super) fn pump_layout() {
    pump(Duration::from_millis(25));
}

pub(super) fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
    crate::widget_descendants(root)
}

pub(super) fn named(root: &impl IsA<gtk::Widget>, name: &str) -> gtk::Widget {
    descendants(root.upcast_ref())
        .into_iter()
        .find(|w| w.widget_name() == name)
        .unwrap_or_else(|| panic!("widget {name} must exist"))
}

pub(super) fn has_named(root: &impl IsA<gtk::Widget>, name: &str) -> bool {
    descendants(root.upcast_ref())
        .into_iter()
        .any(|w| w.widget_name() == name)
}

pub(super) async fn collect(
    rx: relm4::Receiver<Msg>,
    seen: Rc<RefCell<Vec<Msg>>>,
) {
    while let Some(msg) = rx.recv().await {
        seen.borrow_mut().push(msg);
    }
}

pub(super) fn listen(rx: relm4::Receiver<Msg>) -> Rc<RefCell<Vec<Msg>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    glib::MainContext::default().spawn_local(collect(rx, seen.clone()));
    seen
}

pub(super) fn drain(seen: &RefCell<Vec<Msg>>) -> Vec<Msg> {
    let main = glib::MainContext::default();
    while main.iteration(false) {}
    seen.take()
}

pub(super) struct ScopedCss {
    theme: Option<gtk::CssProvider>,
    app: gtk::CssProvider,
}

impl ScopedCss {
    pub(super) fn load_str(css: &str) -> Self {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(css);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        Self {
            theme: None,
            app: provider,
        }
    }

    pub(super) fn load() -> Self {
        let theme = gtk::CssProvider::new();
        let css_file = if crate::kit::style::is_dark_theme() {
            "gtk-dark.css"
        } else {
            "gtk.css"
        };
        theme.load_from_path(&crate::kit::style::theme_dir().join(css_file));
        let app = gtk::CssProvider::new();
        app.load_from_string(MOCK_CSS);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &theme,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION - 1,
            );
            gtk::style_context_add_provider_for_display(
                &display,
                &app,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        Self {
            theme: Some(theme),
            app,
        }
    }
}

impl Drop for ScopedCss {
    fn drop(&mut self) {
        if let Some(display) = gdk::Display::default() {
            if let Some(theme) = &self.theme {
                gtk::style_context_remove_provider_for_display(&display, theme);
            }
            gtk::style_context_remove_provider_for_display(&display, &self.app);
        }
    }
}

pub(super) struct AlwaysConfirm;

impl ConfirmPrompt for AlwaysConfirm {
    fn ask_confirmation(&mut self, _: &ConfirmSummary) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn ask_replace_resolution(
        &mut self,
        _: &ItemId,
        _: &TagType,
        c: &[Label],
    ) -> anyhow::Result<ReplaceChoice> {
        Ok(ReplaceChoice {
            label: c[0].clone(),
            for_all: true,
        })
    }

    fn ask_conflict_resolution(
        &mut self,
        _: &ItemId,
        _: &Path,
        _: TargetConflict,
    ) -> anyhow::Result<ConflictChoice> {
        Ok(ConflictChoice::Skip)
    }

    fn ask_hardlink_resolution(
        &mut self,
        _: &ItemId,
        _: &[FsMove],
    ) -> anyhow::Result<HardlinkChoice> {
        Ok(HardlinkChoice::All)
    }

    fn ask_mkdir_confirmation(&mut self, _: &Path) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn ask_index_confirmation(&mut self, _: &Path) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn ask_villa_confirmation(
        &mut self,
        _: &PlannedVilla,
    ) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn ask_non_empty_dir_delete(
        &mut self,
        _: &ItemId,
        _: &Path,
        _: usize,
    ) -> anyhow::Result<NonEmptyDirChoice> {
        Ok(NonEmptyDirChoice::DeleteAll)
    }

    fn ask_include_dir(
        &mut self,
        _: &[PathBuf],
    ) -> anyhow::Result<IncludeDirChoice> {
        Ok(IncludeDirChoice::Recursive)
    }
}

/// Render a laid-out GTK4 widget directly to a PNG file via
/// `gtk::WidgetPaintable` + `gsk::CairoRenderer` without X11/`import`.
pub(super) fn capture_widget_png(
    widget: &impl IsA<gtk::Widget>,
    path: &Path,
) -> Result<(i32, i32), String> {
    let widget = widget.upcast_ref::<gtk::Widget>();
    let (w, h) = (widget.width(), widget.height());
    if w <= 0 || h <= 0 {
        return Err(format!("widget is not laid out yet: {w}x{h}"));
    }
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
    let node = snapshot
        .to_node()
        .ok_or_else(|| "snapshot produced empty render node".to_string())?;
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer
        .realize(None::<&gdk::Surface>)
        .map_err(|err| format!("CairoRenderer realize failed: {err}"))?;
    let bounds = gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
    let texture = renderer.render_texture(&node, Some(&bounds));
    renderer.unrealize();
    texture
        .save_to_png(path)
        .map_err(|err| format!("save_to_png failed: {err}"))?;
    Ok((w, h))
}
