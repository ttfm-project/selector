use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{cairo, gdk, gio, glib, pango};
use ttfm::types::ItemId;

use super::dnd::{self, Payload};
use super::Tx;
use crate::app::Msg;
use crate::model::preview::{
    clamp_text_font_size, default_large_text_wrap, fit_image_scale,
    focus_wheel_step, format_zoom_label, highlight_source_text,
    is_in_side_nav_zone, is_near_viewer_edge, line_number_digits,
    read_text_preview, step_image_zoom, step_image_zoom_from,
    step_text_font_size, zoom_around_point, DirEntryPreview, FocusNav,
    FocusPreviewMode, HighlightSpan, ImageZoom, PreviewContent, PreviewKind,
    HUD_HIDE_DELAY_MS, TEXT_FONT_SIZE_DEFAULT, TEXT_STEP_BYTES,
};

pub struct BuiltPreview {
    pub body: gtk::Widget,
    pub toolbar: Option<gtk::Box>,
}

fn draw_mode_icon(
    mode: FocusPreviewMode,
    cr: &cairo::Context,
    fg: gdk::RGBA,
    w: i32,
    h: i32,
) {
    cr.set_source_rgba(
        fg.red() as f64,
        fg.green() as f64,
        fg.blue() as f64,
        fg.alpha() as f64,
    );
    let (cx, cy) = (w as f64 * 0.5, h as f64 * 0.5);
    let side = match mode {
        FocusPreviewMode::Medium => 7.0,
        FocusPreviewMode::Large => 11.0,
    };
    cr.set_line_width(1.5);
    cr.rectangle(cx - side * 0.5, cy - side * 0.5, side, side);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.stroke();
}

fn mode_icon_widget(mode: FocusPreviewMode) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(14);
    area.set_content_height(14);
    area.set_draw_func(move |widget, cr, w, h| {
        draw_mode_icon(mode, cr, widget.color(), w, h);
    });
    area
}

pub fn build_mode_switcher(
    kind: PreviewKind,
    active: FocusPreviewMode,
    tx: &Tx,
) -> gtk::Box {
    let box_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    box_row.set_widget_name("focus-preview-modes");
    box_row.add_css_class("focus-preview-modes");
    let target = active.toggled();
    let btn = gtk::Button::new();
    btn.set_child(Some(&mode_icon_widget(target)));
    btn.set_widget_name(target.widget_name());
    btn.set_tooltip_text(Some(target.tooltip()));
    let tx = tx.clone();
    btn.connect_clicked(move |_| {
        tx.emit(Msg::SetFocusPreviewMode(kind, target));
    });
    box_row.append(&btn);
    box_row
}

pub fn build_close_button(tx: &Tx) -> gtk::Button {
    let btn = gtk::Button::from_icon_name("window-close-symbolic");
    btn.set_widget_name("focus-close-btn");
    btn.add_css_class("focus-close-btn");
    btn.set_tooltip_text(Some("閉じる (Esc)"));
    let tx = tx.clone();
    btn.connect_clicked(move |_| tx.emit(Msg::ClickBackground));
    btn
}

pub fn build_nav_pos_label(nav: FocusNav) -> gtk::Label {
    let pos = gtk::Label::new(Some(&nav.format_pos()));
    pos.set_widget_name("focus-nav-pos");
    pos.add_css_class("dim-label");
    pos
}

fn build_image_medium(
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
    widgets: Vec<gtk::Widget>,
    hover_controllers: Vec<gtk::EventControllerMotion>,
    side_controllers: Vec<(gtk::Widget, gtk::EventControllerMotion)>,
    timer: Option<glib::SourceId>,
    hidden: bool,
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
            exclude.is_none_or(|ex| ex != ctrl) && ctrl.contains_pointer()
        })
    }

    fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        for widget in &self.widgets {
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
            widget.remove_controller(&ctrl);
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
    let enter_hud = hud.clone();
    motion.connect_enter(move |_, _, _| {
        let mut state = enter_hud.borrow_mut();
        if !state.active {
            return;
        }
        state.cancel_timer();
        state.set_hidden(false);
    });
    let leave_hud = hud.clone();
    motion.connect_leave(move |ctrl| {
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
    state.hover_controllers.push(motion.clone());
    if detach_on_close {
        state.side_controllers.push((widget.clone(), motion));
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

fn canvas_cursor_name(zoom: ImageZoom, dragging: bool) -> Option<&'static str> {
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
    surface: cairo::ImageSurface,
    canvas: gtk::DrawingArea,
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
            surface,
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
        let (c_e, s_e, h_end) =
            (self.canvas.downgrade(), self.state.clone(), hud.clone());
        drag.connect_drag_end(move |_, _, _| {
            s_e.dragging.set(false);
            if let Some(c) = c_e.upgrade() {
                sync_canvas_cursor(&c, &s_e);
            }
            if !moved.get() {
                toggle_hud(&h_end);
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
        let _keep = &self.surface;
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
        let mut widgets = inner_bars.to_vec();
        for btn in side_navs {
            widgets.push((*btn).clone().upcast());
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

const FONT_SIZE_TAG: &str = "focus-text-font-size";

fn apply_font_size_tag(buffer: &gtk::TextBuffer, font_size: u16) {
    let table = buffer.tag_table();
    let tag = table.lookup(FONT_SIZE_TAG).unwrap_or_else(|| {
        let created = gtk::TextTag::new(Some(FONT_SIZE_TAG));
        table.add(&created);
        created
    });
    tag.set_size_points(clamp_text_font_size(font_size) as f64);
    let (start, end) = (buffer.start_iter(), buffer.end_iter());
    buffer.apply_tag(&tag, &start, &end);
}

fn highlight_tag(
    buffer: &gtk::TextBuffer,
    span: HighlightSpan,
) -> gtk::TextTag {
    let (r, g, b, a) = span.fg;
    let name = format!(
        "hl-{r:02x}{g:02x}{b:02x}{a:02x}-{}-{}",
        u8::from(span.bold),
        u8::from(span.italic)
    );
    let table = buffer.tag_table();
    if let Some(existing) = table.lookup(&name) {
        return existing;
    }
    let tag = gtk::TextTag::new(Some(&name));
    let rgba = gdk::RGBA::new(
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    );
    tag.set_foreground_rgba(Some(&rgba));
    if span.bold {
        tag.set_weight(700);
    }
    if span.italic {
        tag.set_style(pango::Style::Italic);
    }
    table.add(&tag);
    tag
}

fn apply_syntax_highlight(
    buffer: &gtk::TextBuffer,
    text: &str,
    source_path: Option<&Path>,
) {
    let spans = highlight_source_text(text, source_path);
    for span in spans {
        let tag = highlight_tag(buffer, span);
        let start = buffer.iter_at_offset(span.start_char as i32);
        let end = buffer.iter_at_offset(span.end_char as i32);
        buffer.apply_tag(&tag, &start, &end);
    }
}

fn apply_text_buffer_content(
    buffer: &gtk::TextBuffer,
    text: &str,
    source_path: Option<&Path>,
    font_size: u16,
) {
    buffer.set_text(text);
    apply_syntax_highlight(buffer, text, source_path);
    apply_font_size_tag(buffer, font_size);
}

fn update_gutter_width(
    gutter: &gtk::DrawingArea,
    buffer: &gtk::TextBuffer,
    font_size: u16,
) {
    let digits = line_number_digits(buffer.line_count().max(1) as usize);
    let char_w = (clamp_text_font_size(font_size) as f64 * 0.65).ceil() as i32;
    gutter.set_content_width((digits as i32) * char_w.max(6) + 14);
}

fn draw_text_gutter(
    _area: &gtk::DrawingArea,
    cr: &cairo::Context,
    w: i32,
    tv: &gtk::TextView,
    font_size: u16,
) {
    let vis = tv.visible_rect();
    let (mut iter, _) = tv.line_at_y(vis.y());
    let bottom = vis.y() + vis.height();
    cr.select_font_face(
        "monospace",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    cr.set_font_size((clamp_text_font_size(font_size) as f64 - 1.0).max(8.0));
    cr.set_source_rgba(0.75, 0.76, 0.80, 0.72);
    loop {
        let loc = tv.iter_location(&iter);
        if loc.y() > bottom {
            break;
        }
        let (_, wy) =
            tv.buffer_to_window_coords(gtk::TextWindowType::Left, 0, loc.y());
        let num = format!("{}", iter.line() + 1);
        // Cairo draw_func は戻り値を持たないため計測失敗時は左寄せ幅 0 とする。
        let tw = cr.text_extents(&num).map(|e| e.x_advance()).unwrap_or(0.0);
        let x = ((w - 8) as f64 - tw).max(2.0);
        let y = wy as f64 + (loc.height() as f64 * 0.76);
        cr.move_to(x, y);
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.show_text(&num);
        if !iter.forward_line() {
            break;
        }
    }
}

fn attach_line_gutter(
    tv: &gtk::TextView,
    scroller: &gtk::ScrolledWindow,
    font_size: &Rc<Cell<u16>>,
) -> gtk::DrawingArea {
    let gutter = gtk::DrawingArea::new();
    gutter.set_widget_name("focus-text-gutter");
    gutter.add_css_class("focus-text-gutter");
    update_gutter_width(&gutter, &tv.buffer(), font_size.get());

    let (tv_weak, fs_draw) = (tv.downgrade(), font_size.clone());
    gutter.set_draw_func(move |area, cr, w, _| {
        if let Some(tv_draw) = tv_weak.upgrade() {
            draw_text_gutter(area, cr, w, &tv_draw, fs_draw.get());
        }
    });
    tv.set_gutter(gtk::TextWindowType::Left, Some(&gutter));

    let g_val = gutter.downgrade();
    scroller.vadjustment().connect_value_changed(move |_| {
        if let Some(g) = g_val.upgrade() {
            g.queue_draw();
        }
    });
    let g_chg = gutter.downgrade();
    scroller.vadjustment().connect_changed(move |_| {
        if let Some(g) = g_chg.upgrade() {
            g.queue_draw();
        }
    });
    gutter
}

#[derive(Clone)]
struct TextFontControl {
    tv: glib::WeakRef<gtk::TextView>,
    gutter: Option<glib::WeakRef<gtk::DrawingArea>>,
    size_btn: Option<glib::WeakRef<gtk::Button>>,
    font_size: Rc<Cell<u16>>,
    tx: Tx,
}

impl TextFontControl {
    fn set(&self, next: u16) {
        let clamped = clamp_text_font_size(next);
        if clamped == self.font_size.get() {
            return;
        }
        self.font_size.set(clamped);
        if let Some(tv) = self.tv.upgrade() {
            apply_font_size_tag(&tv.buffer(), clamped);
            if let Some(gutter) = self.gutter.as_ref().and_then(|g| g.upgrade())
            {
                update_gutter_width(&gutter, &tv.buffer(), clamped);
                gutter.queue_draw();
            }
        }
        if let Some(btn) = self.size_btn.as_ref().and_then(|b| b.upgrade()) {
            btn.set_label(&format!("{clamped}px"));
        }
        self.tx.emit(Msg::SetFocusTextFontSize(clamped));
    }

    fn step(&self, delta: i16) {
        self.set(step_text_font_size(self.font_size.get(), delta));
    }
}

fn wire_text_font_wheel(tv: &gtk::TextView, ctrl: TextFontControl) {
    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    scroll.connect_scroll(move |ec, _, dy| {
        if !ec
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }
        let delta = if dy < 0.0 {
            1
        } else if dy > 0.0 {
            -1
        } else {
            0
        };
        if delta != 0 {
            ctrl.step(delta);
        }
        glib::Propagation::Stop
    });
    tv.add_controller(scroll);
}

fn build_font_size_controls(
    tv: &gtk::TextView,
    gutter: Option<&gtk::DrawingArea>,
    font_size: &Rc<Cell<u16>>,
    tx: &Tx,
) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let dec = gtk::Button::with_label("A−");
    dec.set_widget_name("focus-text-font-dec");
    let reset = gtk::Button::with_label(&format!("{}px", font_size.get()));
    reset.set_widget_name("focus-text-font-reset");
    reset.set_tooltip_text(Some("標準サイズに戻す"));
    let inc = gtk::Button::with_label("A＋");
    inc.set_widget_name("focus-text-font-inc");
    let font_ctrl = TextFontControl {
        tv: tv.downgrade(),
        gutter: gutter.map(|g| g.downgrade()),
        size_btn: Some(reset.downgrade()),
        font_size: font_size.clone(),
        tx: tx.clone(),
    };
    let c_dec = font_ctrl.clone();
    dec.connect_clicked(move |_| c_dec.step(-1));
    let c_rst = font_ctrl.clone();
    reset.connect_clicked(move |_| c_rst.set(TEXT_FONT_SIZE_DEFAULT));
    let c_inc = font_ctrl.clone();
    inc.connect_clicked(move |_| c_inc.step(1));
    wire_text_font_wheel(tv, font_ctrl);
    bar.append(&dec);
    bar.append(&reset);
    bar.append(&inc);
    bar
}

fn build_text_toolbar(
    tv: &gtk::TextView,
    gutter: &gtk::DrawingArea,
    source_path: Option<&Path>,
    loaded_bytes: usize,
    truncated: bool,
    initial_wrap: bool,
    font_size: &Rc<Cell<u16>>,
    tx: &Tx,
) -> gtk::Box {
    let bar = build_font_size_controls(tv, Some(gutter), font_size, tx);

    let wrap = gtk::ToggleButton::with_label("折り返し");
    wrap.set_widget_name("focus-text-wrap");
    wrap.set_active(initial_wrap);
    let (tv_wrap, g_wrap) = (tv.downgrade(), gutter.downgrade());
    wrap.connect_toggled(move |btn| {
        let mode = if btn.is_active() {
            gtk::WrapMode::WordChar
        } else {
            gtk::WrapMode::None
        };
        if let Some(tv) = tv_wrap.upgrade() {
            tv.set_wrap_mode(mode);
        }
        if let Some(g) = g_wrap.upgrade() {
            g.queue_draw();
        }
    });
    bar.append(&wrap);

    let more = gtk::Button::with_label("続きを読み込む");
    more.set_widget_name("focus-text-load-more");
    more.set_visible(truncated && source_path.is_some());
    if let Some(path) = source_path.map(Path::to_path_buf) {
        let limit = Rc::new(Cell::new(loaded_bytes));
        let (tv_more, g_more, btn_ref, fs_more) = (
            tv.downgrade(),
            gutter.downgrade(),
            more.downgrade(),
            font_size.clone(),
        );
        more.connect_clicked(move |_| {
            let next_limit = limit.get().saturating_add(TEXT_STEP_BYTES);
            let Some(PreviewContent::Text {
                text,
                loaded_bytes: now_loaded,
                truncated: still_truncated,
                ..
            }) = read_text_preview(&path, next_limit)
            else {
                if let Some(btn) = btn_ref.upgrade() {
                    btn.set_visible(false);
                }
                return;
            };
            limit.set(now_loaded);
            let cur_size = fs_more.get();
            if let Some(tv) = tv_more.upgrade() {
                apply_text_buffer_content(
                    &tv.buffer(),
                    &text,
                    Some(&path),
                    cur_size,
                );
                if let Some(g) = g_more.upgrade() {
                    update_gutter_width(&g, &tv.buffer(), cur_size);
                    g.queue_draw();
                }
            }
            if let Some(btn) = btn_ref.upgrade() {
                btn.set_visible(still_truncated);
            }
        });
    }
    bar.append(&more);
    bar
}

fn build_text_preview(
    text: &str,
    source_path: Option<&Path>,
    loaded_bytes: usize,
    total_bytes: usize,
    truncated: bool,
    mode: FocusPreviewMode,
    font_size: &Rc<Cell<u16>>,
    tx: &Tx,
) -> BuiltPreview {
    let initial_wrap =
        mode == FocusPreviewMode::Large && default_large_text_wrap(text);
    let tv = gtk::TextView::new();
    tv.set_widget_name("focus-preview-text");
    tv.add_css_class("focus-preview-text");
    tv.set_editable(false);
    tv.set_cursor_visible(false);
    tv.set_monospace(true);
    tv.set_wrap_mode(if initial_wrap {
        gtk::WrapMode::WordChar
    } else {
        gtk::WrapMode::None
    });
    tv.set_top_margin(8);
    tv.set_bottom_margin(8);
    tv.set_left_margin(8);
    tv.set_right_margin(8);
    apply_text_buffer_content(&tv.buffer(), text, source_path, font_size.get());

    let scroller = gtk::ScrolledWindow::new();
    scroller.add_css_class("focus-preview-frame");
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&tv));

    if mode == FocusPreviewMode::Medium {
        let toolbar = build_font_size_controls(&tv, None, font_size, tx);
        scroller.set_size_request(520, -1);
        if !truncated {
            return BuiltPreview {
                body: scroller.upcast(),
                toolbar: Some(toolbar),
            };
        }
        let box_col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        box_col.set_vexpand(true);
        box_col.append(&scroller);
        let msg = if source_path.is_some() {
            format!(
                "先頭 {loaded_bytes} / {total_bytes} B 表示中（大で続き読込可）"
            )
        } else {
            format!("先頭 {loaded_bytes} / {total_bytes} B 表示中")
        };
        let note = gtk::Label::new(Some(&msg));
        note.add_css_class("dim-label");
        note.set_halign(gtk::Align::End);
        box_col.append(&note);
        return BuiltPreview {
            body: box_col.upcast(),
            toolbar: Some(toolbar),
        };
    }

    let gutter = attach_line_gutter(&tv, &scroller, font_size);
    let toolbar = build_text_toolbar(
        &tv,
        &gutter,
        source_path,
        loaded_bytes,
        truncated,
        initial_wrap,
        font_size,
        tx,
    );
    BuiltPreview {
        body: scroller.upcast(),
        toolbar: Some(toolbar),
    }
}

fn build_directory_preview(
    entries: &[DirEntryPreview],
    truncated: bool,
    mode: FocusPreviewMode,
) -> BuiltPreview {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    list.set_widget_name("focus-preview-dir");
    list.add_css_class("focus-preview-dir");
    if entries.is_empty() {
        let empty = gtk::Label::new(Some("空のディレクトリ"));
        empty.add_css_class("dim-label");
        empty.set_halign(gtk::Align::Start);
        list.append(&empty);
    } else {
        for entry in entries {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let icon_name = if entry.is_dir {
                "folder-symbolic"
            } else {
                "text-x-generic-symbolic"
            };
            let icon = gtk::Image::from_icon_name(icon_name);
            icon.set_pixel_size(16);
            let label = gtk::Label::new(Some(&entry.name));
            label.set_halign(gtk::Align::Start);
            label.set_ellipsize(pango::EllipsizeMode::Middle);
            row.append(&icon);
            row.append(&label);
            list.append(&row);
        }
        if truncated {
            let more = gtk::Label::new(Some("… さらに項目があります"));
            more.add_css_class("dim-label");
            more.set_halign(gtk::Align::Start);
            list.append(&more);
        }
    }

    let scroller = super::scrolled(&list, false);
    scroller.add_css_class("focus-preview-frame");
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    if mode == FocusPreviewMode::Medium {
        scroller.set_size_request(520, -1);
    }
    BuiltPreview {
        body: scroller.upcast(),
        toolbar: None,
    }
}

pub fn build_preview_body(
    content: &PreviewContent,
    mode: FocusPreviewMode,
    image_drag: Option<(ItemId, String)>,
    text_font_size: &Rc<Cell<u16>>,
    tx: &Tx,
) -> Option<BuiltPreview> {
    match content {
        PreviewContent::Image { path } if mode == FocusPreviewMode::Medium => {
            build_image_medium(path, image_drag)
        }
        PreviewContent::Image { .. } => None,
        PreviewContent::Text {
            text,
            source_path,
            loaded_bytes,
            total_bytes,
            truncated,
        } => Some(build_text_preview(
            text,
            source_path.as_deref(),
            *loaded_bytes,
            *total_bytes,
            *truncated,
            mode,
            text_font_size,
            tx,
        )),
        PreviewContent::Directory { entries, truncated } => {
            Some(build_directory_preview(entries, *truncated, mode))
        }
        PreviewContent::None => None,
    }
}

#[cfg(test)]
mod tests {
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
            let mut cur = modes.first_child();
            while let Some(child) = cur {
                if let Ok(b) = child.clone().downcast::<gtk::Button>() {
                    names.push(b.widget_name().to_string());
                }
                cur = child.next_sibling();
            }
            assert_eq!(names, vec!["focus-mode-large"]);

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
            let overlay = viewer.build_overlay(
                &top,
                &actions,
                &[&nav_prev, &nav_next],
                None,
            );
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

            let viewer2 =
                PreparedImageViewer::prepare(&img).expect("valid png");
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
}
