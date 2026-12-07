use std::cell::Cell;
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::Shared;

#[cfg(test)]
pub(super) const SHIFT_CURSOR_SIZE: i32 = 32;
#[cfg(test)]
pub(super) const SHIFT_CURSOR_HOTSPOT_X: i32 = 2;
#[cfg(test)]
pub(super) const SHIFT_CURSOR_HOTSPOT_Y: i32 = 12;
#[cfg(not(test))]
const SHIFT_CURSOR_SIZE: i32 = 32;
#[cfg(not(test))]
const SHIFT_CURSOR_HOTSPOT_X: i32 = 2;
#[cfg(not(test))]
const SHIFT_CURSOR_HOTSPOT_Y: i32 = 12;

#[derive(Clone)]
pub(super) struct TrashShiftCursor {
    stack: glib::WeakRef<gtk::Stack>,
    grid: glib::WeakRef<gtk::GridView>,
    column: glib::WeakRef<gtk::ColumnView>,
    shared: Weak<Shared>,
    cursor: gdk::Cursor,
    shift_held: Rc<Cell<bool>>,
}

pub(super) fn column_listview(column: &gtk::ColumnView) -> Option<gtk::Widget> {
    let mut child = column.first_child();
    while let Some(w) = child {
        if w.css_name() == "listview" {
            return Some(w);
        }
        child = w.next_sibling();
    }
    None
}

fn trace_pointer_arrow(cr: &gtk::cairo::Context) {
    cr.move_to(2.0, 12.0);
    cr.line_to(2.0, 26.0);
    cr.line_to(5.5, 22.8);
    cr.line_to(8.2, 28.0);
    cr.line_to(10.3, 26.9);
    cr.line_to(7.6, 21.7);
    cr.line_to(12.2, 21.7);
    cr.close_path();
}

pub(super) fn paint_shift_deselect_cursor(
    cr: &gtk::cairo::Context,
    size: i32,
) -> Result<(), gtk::cairo::Error> {
    let scale = f64::from(size) / 32.0;
    cr.save()?;
    cr.scale(scale, scale);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    cr.set_line_cap(gtk::cairo::LineCap::Round);

    trace_pointer_arrow(cr);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.set_line_width(2.2);
    cr.stroke_preserve()?;
    cr.set_source_rgba(0.07, 0.07, 0.07, 1.0);
    cr.fill()?;

    // Small dashed square (□) upper-right of the pointer arrow.
    cr.set_line_cap(gtk::cairo::LineCap::Butt);
    cr.set_line_join(gtk::cairo::LineJoin::Miter);
    cr.rectangle(12.5, 7.5, 10.0, 10.0);
    cr.set_dash(&[3.0, 2.0], 1.5);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.set_line_width(2.6);
    cr.stroke_preserve()?;
    cr.set_dash(&[2.4, 2.6], 1.2);
    cr.set_source_rgba(0.07, 0.07, 0.07, 1.0);
    cr.set_line_width(1.3);
    cr.stroke()?;
    cr.set_dash(&[], 0.0);

    // Small minus (-) upper-right of the dashed square.
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.move_to(24.0, 4.0);
    cr.line_to(30.0, 4.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.set_line_width(3.2);
    cr.stroke_preserve()?;
    cr.set_source_rgba(0.07, 0.07, 0.07, 1.0);
    cr.set_line_width(1.8);
    cr.stroke()?;
    cr.restore()
}

fn build_shift_deselect_texture() -> Option<gdk::MemoryTexture> {
    let size = SHIFT_CURSOR_SIZE;
    // Cursor construction in widget init cannot propagate errors; on
    // offscreen surface failure we fall back to a named system cursor.
    let mut surface = gtk::cairo::ImageSurface::create(
        gtk::cairo::Format::ARgb32,
        size,
        size,
    )
    .ok()?;
    let cr = gtk::cairo::Context::new(&surface).ok()?;
    paint_shift_deselect_cursor(&cr, size).ok()?;
    drop(cr);
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let bytes = glib::Bytes::from(&*data);
    #[cfg(target_endian = "little")]
    let fmt = gdk::MemoryFormat::B8g8r8a8Premultiplied;
    #[cfg(target_endian = "big")]
    let fmt = gdk::MemoryFormat::A8r8g8b8Premultiplied;
    Some(gdk::MemoryTexture::new(size, size, fmt, &bytes, stride))
}

pub(super) fn build_shift_deselect_cursor() -> gdk::Cursor {
    if let Some(texture) = build_shift_deselect_texture() {
        return gdk::Cursor::from_texture(
            &texture,
            SHIFT_CURSOR_HOTSPOT_X,
            SHIFT_CURSOR_HOTSPOT_Y,
            None,
        );
    }
    // Fallback when offscreen cursor texture creation fails.
    gdk::Cursor::from_name("crosshair", None)
        .unwrap_or_else(|| gdk::Cursor::from_name("default", None).unwrap())
}

pub(super) fn shift_after_key(
    key: gdk::Key,
    mods: gdk::ModifierType,
    pressed: bool,
) -> bool {
    if matches!(key, gdk::Key::Shift_L | gdk::Key::Shift_R) {
        return pressed;
    }
    mods.contains(gdk::ModifierType::SHIFT_MASK)
}

impl TrashShiftCursor {
    pub(super) fn new(
        stack: &gtk::Stack,
        grid: &gtk::GridView,
        column: &gtk::ColumnView,
        shared: &Rc<Shared>,
    ) -> Self {
        Self {
            stack: stack.downgrade(),
            grid: grid.downgrade(),
            column: column.downgrade(),
            shared: Rc::downgrade(shared),
            cursor: build_shift_deselect_cursor(),
            shift_held: Rc::new(Cell::new(false)),
        }
    }

    pub(super) fn set_shift(&self, shift: bool) {
        if self.shift_held.replace(shift) != shift {
            self.sync();
        }
    }

    pub(super) fn sync(&self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let active = shared.trash_mode.get() && self.shift_held.get();
        let cur = active.then_some(&self.cursor);
        if let Some(stack) = self.stack.upgrade() {
            stack.set_cursor(cur);
        }
        if let Some(grid) = self.grid.upgrade() {
            grid.set_cursor(cur);
        }
        if let Some(column) = self.column.upgrade() {
            column.set_cursor(cur);
            if let Some(listview) = column_listview(&column) {
                listview.set_cursor(cur);
            }
        }
    }
}
