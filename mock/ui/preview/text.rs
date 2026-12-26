use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::prelude::*;
use relm4::gtk::{cairo, gdk, glib, pango};
use ttfm::types::ItemId;

use super::super::Tx;
use super::BuiltPreview;
use crate::app::Msg;
use crate::model::drafts::{content_hash, DraftStore};
use crate::model::preview::{
    clamp_text_font_size, default_large_text_wrap, highlight_source_text,
    line_number_digits, read_text_preview, step_text_font_size,
    FocusPreviewMode, HighlightSpan, PreviewContent, TEXT_FONT_SIZE_DEFAULT,
    TEXT_STEP_BYTES,
};

const DRAFT_DEBOUNCE_MS: u64 = 350;

pub struct TextEditInit {
    pub item_id: ItemId,
    pub base_text: String,
    pub restored_draft: Option<String>,
    pub draft_store: DraftStore,
    pub dirty_dot: gtk::Box,
}

#[derive(Clone)]
pub struct ActiveTextEditor {
    pub item_id: ItemId,
    pub base_text: String,
    pub base_hash: u64,
    pub buffer: gtk::TextBuffer,
    pub draft_store: DraftStore,
    pub draft_timer: Rc<RefCell<Option<glib::SourceId>>>,
}

impl ActiveTextEditor {
    pub fn current_text(&self) -> String {
        let (start, end) = (self.buffer.start_iter(), self.buffer.end_iter());
        self.buffer.text(&start, &end, false).to_string()
    }

    pub fn cancel_timer(&self) {
        if let Some(source) = self.draft_timer.borrow_mut().take() {
            source.remove();
        }
    }

    pub fn flush_draft(&self) -> Result<bool, String> {
        self.cancel_timer();
        let current = self.current_text();
        if current == self.base_text {
            self.draft_store.remove(self.item_id)?;
            return Ok(false);
        }
        self.draft_store
            .save(self.item_id, self.base_hash, &current)?;
        Ok(true)
    }
}

pub(super) struct TextPreviewSpec<'a> {
    pub(super) text: &'a str,
    pub(super) source_path: Option<&'a Path>,
    pub(super) loaded_bytes: usize,
    pub(super) total_bytes: usize,
    pub(super) truncated: bool,
    pub(super) mode: FocusPreviewMode,
    pub(super) font_size: &'a Rc<Cell<u16>>,
    pub(super) tx: &'a Tx,
    pub(super) edit: Option<TextEditInit>,
}

struct TextToolbarSpec<'a> {
    tv: &'a gtk::TextView,
    gutter: &'a gtk::DrawingArea,
    source_path: Option<&'a Path>,
    loaded_bytes: usize,
    truncated: bool,
    initial_wrap: bool,
    font_size: &'a Rc<Cell<u16>>,
    tx: &'a Tx,
    editing: bool,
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

fn append_undo_redo_buttons(bar: &gtk::Box, buffer: &gtk::TextBuffer) {
    let undo_btn = gtk::Button::from_icon_name("edit-undo-symbolic");
    undo_btn.set_widget_name("focus-text-undo");
    undo_btn.set_tooltip_text(Some("元に戻す (Ctrl+Z)"));
    undo_btn.set_sensitive(buffer.can_undo());
    let buf_u = buffer.downgrade();
    undo_btn.connect_clicked(move |_| {
        if let Some(buf) = buf_u.upgrade() {
            buf.undo();
        }
    });
    let btn_u = undo_btn.downgrade();
    buffer.connect_can_undo_notify(move |buf| {
        if let Some(btn) = btn_u.upgrade() {
            btn.set_sensitive(buf.can_undo());
        }
    });

    let redo_btn = gtk::Button::from_icon_name("edit-redo-symbolic");
    redo_btn.set_widget_name("focus-text-redo");
    redo_btn.set_tooltip_text(Some("やり直す (Ctrl+Shift+Z / Ctrl+Y)"));
    redo_btn.set_sensitive(buffer.can_redo());
    let buf_r = buffer.downgrade();
    redo_btn.connect_clicked(move |_| {
        if let Some(buf) = buf_r.upgrade() {
            buf.redo();
        }
    });
    let btn_r = redo_btn.downgrade();
    buffer.connect_can_redo_notify(move |buf| {
        if let Some(btn) = btn_r.upgrade() {
            btn.set_sensitive(buf.can_redo());
        }
    });

    bar.append(&undo_btn);
    bar.append(&redo_btn);
}

fn build_font_size_controls(
    tv: &gtk::TextView,
    gutter: Option<&gtk::DrawingArea>,
    font_size: &Rc<Cell<u16>>,
    tx: &Tx,
    editing: bool,
) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if editing {
        append_undo_redo_buttons(&bar, &tv.buffer());
    }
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

fn build_text_toolbar(spec: TextToolbarSpec<'_>) -> gtk::Box {
    let bar = build_font_size_controls(
        spec.tv,
        Some(spec.gutter),
        spec.font_size,
        spec.tx,
        spec.editing,
    );

    let wrap = gtk::ToggleButton::with_label("折り返し");
    wrap.set_widget_name("focus-text-wrap");
    wrap.set_active(spec.initial_wrap);
    let (tv_wrap, g_wrap) = (spec.tv.downgrade(), spec.gutter.downgrade());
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
    more.set_visible(
        !spec.editing && spec.truncated && spec.source_path.is_some(),
    );
    if !spec.editing {
        if let Some(path) = spec.source_path.map(Path::to_path_buf) {
            let limit = Rc::new(Cell::new(spec.loaded_bytes));
            let (tv_more, g_more, btn_ref, fs_more) = (
                spec.tv.downgrade(),
                spec.gutter.downgrade(),
                more.downgrade(),
                spec.font_size.clone(),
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
    }
    bar.append(&more);
    bar
}

fn wire_edit_buffer(
    tv: &gtk::TextView,
    gutter: Option<&gtk::DrawingArea>,
    font_size: &Rc<Cell<u16>>,
    source_path: Option<&Path>,
    init: TextEditInit,
) -> ActiveTextEditor {
    let buffer = tv.buffer();
    let base_hash = content_hash(&init.base_text);
    buffer.set_enable_undo(true);
    buffer.begin_irreversible_action();
    apply_text_buffer_content(
        &buffer,
        &init.base_text,
        source_path,
        font_size.get(),
    );
    buffer.end_irreversible_action();

    if let Some(draft) = init
        .restored_draft
        .as_deref()
        .filter(|draft| *draft != init.base_text)
    {
        buffer.begin_user_action();
        let (mut start, mut end) = (buffer.start_iter(), buffer.end_iter());
        buffer.delete(&mut start, &mut end);
        buffer.insert(&mut start, draft);
        buffer.end_user_action();
        apply_syntax_highlight(&buffer, draft, source_path);
        apply_font_size_tag(&buffer, font_size.get());
        init.dirty_dot.set_visible(true);
    } else {
        init.dirty_dot.set_visible(false);
    }

    let timer: Rc<RefCell<Option<glib::SourceId>>> =
        Rc::new(RefCell::new(None));
    let active = ActiveTextEditor {
        item_id: init.item_id,
        base_text: init.base_text.clone(),
        base_hash,
        buffer: buffer.clone(),
        draft_store: init.draft_store,
        draft_timer: timer,
    };

    let (dot_weak, fs_chg, gutter_weak) = (
        init.dirty_dot.downgrade(),
        font_size.clone(),
        gutter.map(|g| g.downgrade()),
    );
    let active_chg = active.clone();
    buffer.connect_changed(move |buf| {
        let cur = {
            let (s, e) = (buf.start_iter(), buf.end_iter());
            buf.text(&s, &e, false).to_string()
        };
        let dirty = cur != active_chg.base_text;
        if let Some(dot) = dot_weak.upgrade() {
            dot.set_visible(dirty);
        }
        apply_font_size_tag(buf, fs_chg.get());
        if let Some(g) = gutter_weak.as_ref().and_then(|g| g.upgrade()) {
            update_gutter_width(&g, buf, fs_chg.get());
            g.queue_draw();
        }
        active_chg.cancel_timer();
        if !dirty {
            // Best-effort cleanup inside GTK signal; flush_draft reports errors.
            let _ = active_chg.draft_store.remove(active_chg.item_id);
            return;
        }
        let timer_slot = active_chg.draft_timer.clone();
        let timer_cb = timer_slot.clone();
        let store = active_chg.draft_store.clone();
        let item_id = active_chg.item_id;
        let base_hash = active_chg.base_hash;
        let source = glib::timeout_add_local_once(
            Duration::from_millis(DRAFT_DEBOUNCE_MS),
            move || {
                timer_cb.borrow_mut().take();
                // Best-effort debounced autosave; flush_draft reports errors.
                let _ = store.save(item_id, base_hash, &cur);
            },
        );
        timer_slot.borrow_mut().replace(source);
    });
    active
}

pub(super) fn build_text_preview(spec: TextPreviewSpec<'_>) -> BuiltPreview {
    let editing = spec.edit.is_some();
    let displayed = spec
        .edit
        .as_ref()
        .and_then(|e| e.restored_draft.as_deref())
        .unwrap_or(spec.text);
    let initial_wrap = spec.mode == FocusPreviewMode::Large
        && default_large_text_wrap(displayed);
    let tv = gtk::TextView::new();
    tv.set_widget_name("focus-preview-text");
    tv.add_css_class("focus-preview-text");
    tv.set_editable(editing);
    tv.set_cursor_visible(editing);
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

    let scroller = gtk::ScrolledWindow::new();
    scroller.add_css_class("focus-preview-frame");
    if editing {
        scroller.add_css_class("focus-preview-frame-editing");
    }
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&tv));

    if spec.mode == FocusPreviewMode::Medium {
        let editor = match spec.edit {
            Some(init) => Some(wire_edit_buffer(
                &tv,
                None,
                spec.font_size,
                spec.source_path,
                init,
            )),
            None => {
                apply_text_buffer_content(
                    &tv.buffer(),
                    spec.text,
                    spec.source_path,
                    spec.font_size.get(),
                );
                None
            }
        };
        let toolbar = build_font_size_controls(
            &tv,
            None,
            spec.font_size,
            spec.tx,
            editing,
        );
        scroller.set_size_request(520, -1);
        if editing {
            tv.grab_focus();
        }
        if !spec.truncated || editing {
            return BuiltPreview {
                body: scroller.upcast(),
                toolbar: Some(toolbar),
                editor,
            };
        }
        let box_col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        box_col.set_vexpand(true);
        box_col.append(&scroller);
        let msg = if spec.source_path.is_some() {
            format!(
                "先頭 {} / {} B 表示中（大で続き読込可）",
                spec.loaded_bytes, spec.total_bytes
            )
        } else {
            format!(
                "先頭 {} / {} B 表示中",
                spec.loaded_bytes, spec.total_bytes
            )
        };
        let note = gtk::Label::new(Some(&msg));
        note.add_css_class("dim-label");
        note.set_halign(gtk::Align::End);
        box_col.append(&note);
        return BuiltPreview {
            body: box_col.upcast(),
            toolbar: Some(toolbar),
            editor: None,
        };
    }

    let gutter = attach_line_gutter(&tv, &scroller, spec.font_size);
    let editor = match spec.edit {
        Some(init) => {
            let active = wire_edit_buffer(
                &tv,
                Some(&gutter),
                spec.font_size,
                spec.source_path,
                init,
            );
            update_gutter_width(&gutter, &tv.buffer(), spec.font_size.get());
            gutter.queue_draw();
            tv.grab_focus();
            Some(active)
        }
        None => {
            apply_text_buffer_content(
                &tv.buffer(),
                spec.text,
                spec.source_path,
                spec.font_size.get(),
            );
            update_gutter_width(&gutter, &tv.buffer(), spec.font_size.get());
            None
        }
    };
    let toolbar = build_text_toolbar(TextToolbarSpec {
        tv: &tv,
        gutter: &gutter,
        source_path: spec.source_path,
        loaded_bytes: spec.loaded_bytes,
        truncated: spec.truncated,
        initial_wrap,
        font_size: spec.font_size,
        tx: spec.tx,
        editing,
    });
    BuiltPreview {
        body: scroller.upcast(),
        toolbar: Some(toolbar),
        editor,
    }
}
