use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{cairo, gdk, gio, glib};
use ttfm::types::ItemId;

use super::super::dnd::{self, Payload};
use super::super::Tx;
use super::BuiltPreview;
use crate::app::Msg;
use crate::model::preview::{
    fit_image_scale, focus_wheel_step, format_zoom_label, is_in_side_nav_zone,
    is_near_viewer_edge, step_image_zoom, step_image_zoom_from,
    zoom_around_point, ImageZoom, HUD_HIDE_DELAY_MS,
};

pub(super) fn build_image_medium(
    path: &Path,
    drag: Option<(ItemId, String)>,
) -> Option<BuiltPreview> {
    let file = gio::File::for_path(path);
    // Unreadable or invalid image data falls back to the icon focus card.
    let texture = gdk::Texture::from_file(&file).ok()?;
    let picture = gtk::Picture::for_paintable(&texture);
    picture.set_content_fit(gtk::ContentFit::ScaleDown);
    picture.set_can_shrink(true);
    picture.set_hexpand(true);
    picture.set_vexpand(true);

    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.add_css_class("focus-preview-frame");
    frame.set_size_request(520, 310);
    frame.set_vexpand(true);
    frame.append(&picture);

    if let Some((id, title)) = drag {
        let path_owned = path.to_path_buf();
        frame.set_cursor_from_name(Some("grab"));
        dnd::drag_source(&frame, move |_| {
            let cp = dnd::image_provider(
                Payload::Items(vec![id]),
                &path_owned,
                &texture,
            );
            Some((title.clone(), cp))
        });
    }
    Some(BuiltPreview {
        body: frame.upcast(),
        toolbar: None,
        editor: None,
    })
}

fn texture_to_surface(texture: &gdk::Texture) -> Option<cairo::ImageSurface> {
    let (w, h) = (texture.width(), texture.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    // Surface creation failure falls back to the icon focus card.
    let mut surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let stride = surface.stride() as usize;
    {
        // Borrow failure on fresh surface falls back to the icon focus card.
        let mut data = surface.data().ok()?;
        texture.download(&mut data, stride);
    }
    surface.mark_dirty();
    Some(surface)
}

struct HudState {
    active: bool,
    widgets: Vec<glib::WeakRef<gtk::Widget>>,
    hover_controllers: Vec<glib::WeakRef<gtk::EventControllerMotion>>,
    side_controllers: Vec<(
        glib::WeakRef<gtk::Widget>,
        glib::WeakRef<gtk::EventControllerMotion>,
    )>,
    timer: Option<glib::SourceId>,
    hidden: bool,
}

impl Drop for HudState {
    fn drop(&mut self) {
        self.cancel_timer();
    }
}

impl HudState {
    fn cancel_timer(&mut self) {
        if let Some(id) = self.timer.take() {
            id.remove();
        }
    }

    fn any_hovered(
        &self,
        exclude: Option<&gtk::EventControllerMotion>,
    ) -> bool {
        self.hover_controllers.iter().any(|ctrl| {
            ctrl.upgrade().is_some_and(|c| {
                exclude.is_none_or(|ex| ex != &c) && c.contains_pointer()
            })
        })
    }

    fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        for widget in &self.widgets {
            let Some(widget) = widget.upgrade() else {
                continue;
            };
            if hidden {
                widget.add_css_class("focus-hud-hidden");
            } else {
                widget.remove_css_class("focus-hud-hidden");
            }
            widget.set_can_target(!hidden);
        }
    }

    fn hide_now(&mut self) {
        if !self.active {
            return;
        }
        self.cancel_timer();
        self.set_hidden(true);
    }

    fn deactivate(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        self.cancel_timer();
        self.set_hidden(false);
        for (widget, ctrl) in self.side_controllers.drain(..) {
            if let (Some(w), Some(c)) = (widget.upgrade(), ctrl.upgrade()) {
                w.remove_controller(&c);
            }
        }
        self.hover_controllers.clear();
        self.widgets.clear();
    }
}

fn show_hud(hud: &Rc<std::cell::RefCell<HudState>>) {
    let schedule = {
        let mut state = hud.borrow_mut();
        if !state.active {
            return;
        }
        state.cancel_timer();
        state.set_hidden(false);
        !state.any_hovered(None)
    };
    if !schedule {
        return;
    }
    let weak = Rc::downgrade(hud);
    let id = glib::timeout_add_local_once(
        Duration::from_millis(HUD_HIDE_DELAY_MS),
        move || {
            let Some(hud) = weak.upgrade() else {
                return;
            };
            let mut state = hud.borrow_mut();
            state.timer = None;
            if state.active && !state.any_hovered(None) {
                state.set_hidden(true);
            }
        },
    );
    hud.borrow_mut().timer = Some(id);
}

fn toggle_hud(hud: &Rc<std::cell::RefCell<HudState>>) {
    let (active, hidden) = {
        let state = hud.borrow();
        (state.active, state.hidden)
    };
    if !active {
        return;
    }
    if hidden {
        show_hud(hud);
    } else {
        hud.borrow_mut().hide_now();
    }
}

fn wire_hud_hover(
    widget: &gtk::Widget,
    hud: &Rc<std::cell::RefCell<HudState>>,
    detach_on_close: bool,
) {
    let motion = gtk::EventControllerMotion::new();
    let enter_hud = Rc::downgrade(hud);
    motion.connect_enter(move |_, _, _| {
        let Some(enter_hud) = enter_hud.upgrade() else {
            return;
        };
        let mut state = enter_hud.borrow_mut();
        if !state.active {
            return;
        }
        state.cancel_timer();
        state.set_hidden(false);
    });
    let leave_hud = Rc::downgrade(hud);
    motion.connect_leave(move |ctrl| {
        let Some(leave_hud) = leave_hud.upgrade() else {
            return;
        };
        let should_schedule = {
            let state = leave_hud.borrow();
            state.active && !state.any_hovered(Some(ctrl))
        };
        if should_schedule {
            show_hud(&leave_hud);
        }
    });
    widget.add_controller(motion.clone());
    let mut state = hud.borrow_mut();
    state.hover_controllers.push(motion.downgrade());
    if detach_on_close {
        state
            .side_controllers
            .push((widget.downgrade(), motion.downgrade()));
    }
}

struct CanvasState {
    zoom: Cell<ImageZoom>,
    pan: Cell<(f64, f64)>,
    pointer: Cell<(f64, f64)>,
    dragging: Cell<bool>,
    img_w: f64,
    img_h: f64,
}

pub(super) fn canvas_cursor_name(
    zoom: ImageZoom,
    dragging: bool,
) -> Option<&'static str> {
    match zoom {
        ImageZoom::AutoFit | ImageZoom::FitFill => None,
        ImageZoom::Scale(_) if dragging => Some("grabbing"),
        ImageZoom::Scale(_) => Some("grab"),
    }
}

fn sync_canvas_cursor(canvas: &gtk::DrawingArea, state: &CanvasState) {
    canvas.set_cursor_from_name(canvas_cursor_name(
        state.zoom.get(),
        state.dragging.get(),
    ));
}

impl CanvasState {
    fn effective_scale(&self, view_w: f64, view_h: f64) -> f64 {
        match self.zoom.get() {
            ImageZoom::AutoFit => {
                fit_image_scale(self.img_w, self.img_h, view_w, view_h, false)
            }
            ImageZoom::FitFill => {
                fit_image_scale(self.img_w, self.img_h, view_w, view_h, true)
            }
            ImageZoom::Scale(s) => s,
        }
    }
}

fn draw_image_canvas(
    cr: &cairo::Context,
    surface: &cairo::ImageSurface,
    state: &CanvasState,
    w: i32,
    h: i32,
) {
    let (vw, vh) = (w as f64, h as f64);
    cr.set_source_rgba(0.086, 0.086, 0.094, 1.0);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.paint();

    let scale = state.effective_scale(vw, vh);
    let (ox, oy) = match state.zoom.get() {
        ImageZoom::AutoFit | ImageZoom::FitFill => (0.0, 0.0),
        ImageZoom::Scale(_) => state.pan.get(),
    };
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.save();
    cr.translate(vw * 0.5 + ox, vh * 0.5 + oy);
    cr.scale(scale, scale);
    cr.translate(-state.img_w * 0.5, -state.img_h * 0.5);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.set_source_surface(surface, 0.0, 0.0);
    let filter = if scale >= 2.0 {
        cairo::Filter::Nearest
    } else {
        cairo::Filter::Good
    };
    cr.source().set_filter(filter);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.paint();
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.restore();
}

pub struct PreparedImageViewer {
    pub(super) canvas: gtk::DrawingArea,
    state: Rc<CanvasState>,
    zoom_label: gtk::Label,
    toolbar: gtk::Box,
}

impl PreparedImageViewer {
    pub fn prepare(path: &Path) -> Option<Self> {
        let file = gio::File::for_path(path);
        // Unreadable or invalid image data falls back to the icon focus card.
        let texture = gdk::Texture::from_file(&file).ok()?;
        let surface = texture_to_surface(&texture)?;
        let state = Rc::new(CanvasState {
            zoom: Cell::new(ImageZoom::AutoFit),
            pan: Cell::new((0.0, 0.0)),
            pointer: Cell::new((0.0, 0.0)),
            dragging: Cell::new(false),
            img_w: surface.width() as f64,
            img_h: surface.height() as f64,
        });
        let canvas = gtk::DrawingArea::new();
        canvas.set_widget_name("focus-image-canvas");
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        let (surf_draw, state_draw) = (surface.clone(), state.clone());
        canvas.set_draw_func(move |_, cr, w, h| {
            draw_image_canvas(cr, &surf_draw, &state_draw, w, h);
        });

        let zoom_label = gtk::Label::new(Some("自動"));
        zoom_label.set_widget_name("focus-image-zoom-label");
        zoom_label.set_width_chars(7);
        let toolbar = Self::make_toolbar(&canvas, &state, &zoom_label);
        Some(Self {
            canvas,
            state,
            zoom_label,
            toolbar,
        })
    }

    pub fn toolbar(&self) -> &gtk::Box {
        &self.toolbar
    }

    fn apply_zoom(
        canvas: &gtk::DrawingArea,
        state: &CanvasState,
        label: &gtk::Label,
        next: ImageZoom,
        anchor: Option<(f64, f64)>,
    ) {
        let (vw, vh) = (canvas.width() as f64, canvas.height() as f64);
        let old_s = state.effective_scale(vw, vh);
        state.zoom.set(next);
        match next {
            ImageZoom::AutoFit | ImageZoom::FitFill => {
                state.pan.set((0.0, 0.0))
            }
            ImageZoom::Scale(new_s) => {
                if let Some(pt) = anchor {
                    let center = (vw * 0.5, vh * 0.5);
                    let pan = zoom_around_point(
                        old_s,
                        new_s,
                        state.pan.get(),
                        pt,
                        center,
                    );
                    state.pan.set(pan);
                } else if (new_s - 1.0).abs() < 1e-9 {
                    state.pan.set((0.0, 0.0));
                }
            }
        }
        label.set_text(&format_zoom_label(next));
        sync_canvas_cursor(canvas, state);
        canvas.queue_draw();
    }

    fn make_toolbar(
        canvas: &gtk::DrawingArea,
        state: &Rc<CanvasState>,
        label: &gtk::Label,
    ) -> gtk::Box {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let out_btn = gtk::Button::with_label("−");
        out_btn.set_widget_name("focus-image-zoom-out");
        let in_btn = gtk::Button::with_label("＋");
        in_btn.set_widget_name("focus-image-zoom-in");
        let one_btn = gtk::Button::with_label("100%");
        one_btn.set_widget_name("focus-image-zoom-100");
        let fit_btn = gtk::Button::with_label("フィット");
        fit_btn.set_widget_name("focus-image-zoom-fit");

        let (c, s, l) = (canvas.clone(), state.clone(), label.clone());
        out_btn.connect_clicked(move |_| {
            let next = step_image_zoom(s.zoom.get(), 0.8);
            Self::apply_zoom(&c, &s, &l, next, None);
        });
        let (c, s, l) = (canvas.clone(), state.clone(), label.clone());
        in_btn.connect_clicked(move |_| {
            let next = step_image_zoom(s.zoom.get(), 1.25);
            Self::apply_zoom(&c, &s, &l, next, None);
        });
        let (c, s, l) = (canvas.clone(), state.clone(), label.clone());
        one_btn.connect_clicked(move |_| {
            Self::apply_zoom(&c, &s, &l, ImageZoom::Scale(1.0), None);
        });
        let (c, s, l) = (canvas.clone(), state.clone(), label.clone());
        fit_btn.connect_clicked(move |_| {
            Self::apply_zoom(&c, &s, &l, ImageZoom::FitFill, None);
        });

        bar.append(&out_btn);
        bar.append(label);
        bar.append(&in_btn);
        bar.append(&one_btn);
        bar.append(&fit_btn);
        bar
    }

    fn wire_canvas_gestures(
        &self,
        hud: &Rc<std::cell::RefCell<HudState>>,
        nav_tx: Option<Tx>,
    ) {
        let scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL,
        );
        let (c_weak, s, l) = (
            self.canvas.downgrade(),
            self.state.clone(),
            self.zoom_label.clone(),
        );
        scroll.connect_scroll(move |_, _, dy| {
            let Some(c) = c_weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let (vw, vh) = (c.width() as f64, c.height() as f64);
            let (px, py) = s.pointer.get();
            if let Some(tx) = &nav_tx {
                if is_in_side_nav_zone(px, py, vw, vh) {
                    if let Some(delta) = focus_wheel_step(dy) {
                        tx.emit(Msg::StepFocus(delta));
                    }
                    return glib::Propagation::Stop;
                }
            }
            let fit_s = s.effective_scale(vw, vh);
            let factor = if dy < 0.0 { 1.25 } else { 0.8 };
            let next = step_image_zoom_from(s.zoom.get(), fit_s, factor);
            Self::apply_zoom(&c, &s, &l, next, Some((px, py)));
            glib::Propagation::Stop
        });
        self.canvas.add_controller(scroll);

        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let start_pan = Rc::new(Cell::new((0.0_f64, 0.0_f64)));
        let moved = Rc::new(Cell::new(false));
        let (c_b, s_b, sp_b, mv_b) = (
            self.canvas.downgrade(),
            self.state.clone(),
            start_pan.clone(),
            moved.clone(),
        );
        drag.connect_drag_begin(move |_, _, _| {
            sp_b.set(s_b.pan.get());
            mv_b.set(false);
            s_b.dragging.set(true);
            if let Some(c) = c_b.upgrade() {
                sync_canvas_cursor(&c, &s_b);
            }
        });
        let (c_weak, s_u, mv_u) =
            (self.canvas.downgrade(), self.state.clone(), moved.clone());
        drag.connect_drag_update(move |_, dx, dy| {
            let Some(c_u) = c_weak.upgrade() else {
                return;
            };
            if !c_u.drag_check_threshold(0, 0, dx as i32, dy as i32) {
                return;
            }
            mv_u.set(true);
            if matches!(s_u.zoom.get(), ImageZoom::AutoFit | ImageZoom::FitFill)
            {
                return;
            }
            let (sx, sy) = start_pan.get();
            s_u.pan.set((sx + dx, sy + dy));
            c_u.queue_draw();
        });
        let (c_e, s_e, h_end) = (
            self.canvas.downgrade(),
            self.state.clone(),
            Rc::downgrade(hud),
        );
        drag.connect_drag_end(move |_, _, _| {
            s_e.dragging.set(false);
            if let Some(c) = c_e.upgrade() {
                sync_canvas_cursor(&c, &s_e);
            }
            if !moved.get() {
                if let Some(h_end) = h_end.upgrade() {
                    toggle_hud(&h_end);
                }
            }
        });
        let (c_c, s_c) = (self.canvas.downgrade(), self.state.clone());
        drag.connect_cancel(move |_, _| {
            s_c.dragging.set(false);
            if let Some(c) = c_c.upgrade() {
                sync_canvas_cursor(&c, &s_c);
            }
        });
        self.canvas.add_controller(drag);
    }

    pub fn build_overlay(
        self,
        top_bar: &gtk::Box,
        actions_bar: &gtk::Box,
        side_navs: &[&gtk::Button],
        nav_tx: Option<Tx>,
    ) -> gtk::Overlay {
        let overlay = gtk::Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        overlay.set_child(Some(&self.canvas));

        top_bar.set_valign(gtk::Align::Start);
        top_bar.set_halign(gtk::Align::Fill);
        actions_bar.set_valign(gtk::Align::End);
        actions_bar.set_halign(gtk::Align::Center);
        overlay.add_overlay(top_bar);
        overlay.add_overlay(actions_bar);

        let inner_bars: [gtk::Widget; 2] =
            [top_bar.clone().upcast(), actions_bar.clone().upcast()];
        let mut widgets: Vec<glib::WeakRef<gtk::Widget>> =
            inner_bars.iter().map(|w| w.downgrade()).collect();
        for btn in side_navs {
            widgets.push(btn.upcast_ref::<gtk::Widget>().downgrade());
        }
        let hud = Rc::new(std::cell::RefCell::new(HudState {
            active: true,
            widgets,
            hover_controllers: Vec::new(),
            side_controllers: Vec::new(),
            timer: None,
            hidden: false,
        }));
        for bar in &inner_bars {
            wire_hud_hover(bar, &hud, false);
        }
        for btn in side_navs {
            wire_hud_hover(btn.upcast_ref(), &hud, true);
        }
        self.wire_canvas_gestures(&hud, nav_tx);

        let motion = gtk::EventControllerMotion::new();
        let s_enter = self.state.clone();
        motion.connect_enter(move |_, x, y| {
            s_enter.pointer.set((x, y));
        });
        let (ov_weak, s_m, h_m) =
            (overlay.downgrade(), self.state, hud.clone());
        motion.connect_motion(move |_, x, y| {
            let Some(ov_m) = ov_weak.upgrade() else {
                return;
            };
            s_m.pointer.set((x, y));
            let (w, h) = (ov_m.width() as f64, ov_m.height() as f64);
            if is_near_viewer_edge(x, y, w, h) {
                show_hud(&h_m);
            }
        });
        overlay.add_controller(motion);

        let h_unparent = hud.clone();
        overlay.connect_notify_local(Some("parent"), move |ov, _| {
            if ov.parent().is_none() {
                h_unparent.borrow_mut().deactivate();
            }
        });
        let h_drop = hud.clone();
        overlay.connect_destroy(move |_| {
            h_drop.borrow_mut().deactivate();
        });
        show_hud(&hud);
        overlay
    }
}
