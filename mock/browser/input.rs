use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use relm4::gtk::prelude::*;
use ttfm::Item;

use super::state::{Shared, HANDLE};
use super::Items;
use crate::app::Msg;
use crate::kit::{ancestor, set_class};
use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;

fn push_children(stack: &mut Vec<gtk::Widget>, parent: &gtk::Widget) {
    let mut child = parent.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        stack.push(c);
    }
}

fn handle_for_widget(widget: &gtk::Widget) -> Option<gtk::Widget> {
    if let Some(handle) = ancestor(widget, |w| w.has_css_class(HANDLE)) {
        return Some(handle);
    }
    let cb = ancestor(widget, |w| w.widget_name() == "trash-checkbox")?;
    let overlay = cb.parent().and_downcast::<gtk::Overlay>()?;
    overlay.child().filter(|w| w.has_css_class(HANDLE))
}

pub(in crate::browser) fn sync_checkbox_subtree(
    root: &gtk::Widget,
    trash_mode: bool,
    selected: &HashSet<String>,
) {
    let mut stack = vec![root.clone()];
    while let Some(widget) = stack.pop() {
        push_children(&mut stack, &widget);
        if widget.widget_name() != "trash-checkbox" {
            continue;
        }
        widget.set_visible(trash_mode);
        let handle = handle_for_widget(&widget);
        let checked =
            handle.is_some_and(|w| selected.contains(w.widget_name().as_str()));
        set_class(&widget, "trash-checkbox-checked", checked);
    }
}

fn item_at_handle(
    shared: &Shared,
    handle: Option<gtk::Widget>,
) -> Option<Item> {
    let name = handle?.widget_name();
    shared.items().find(|item| item.id.to_string() == *name)
}

pub(in crate::browser) fn should_merge_trash_rubberband(
    trash: bool,
    drags: bool,
    mods: gdk::ModifierType,
) -> bool {
    let has_mod = mods.intersects(
        gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK,
    );
    trash && !drags && !has_mod
}

fn handle_at(
    gesture: &gtk::GestureClick,
    x: f64,
    y: f64,
) -> Option<Option<gtk::Widget>> {
    let picked = gesture.widget()?.pick(x, y, gtk::PickFlags::DEFAULT)?;
    let is_chrome = |widget: &gtk::Widget| {
        ["header", "scrollbar"].contains(&widget.css_name().as_str())
            || widget.widget_name() == "items-columns-btn"
    };
    let is_tag = |widget: &gtk::Widget| {
        widget.has_css_class("tag-chip")
            || widget.has_css_class("tag-chip-forbidden")
            || widget.has_css_class("card-tag-icon")
            || widget.has_css_class("item-id-tab")
    };
    if ancestor(&picked, is_chrome).is_some()
        || ancestor(&picked, is_tag).is_some()
    {
        return None;
    }
    Some(handle_for_widget(&picked))
}

pub(in crate::browser) fn schedule_rubberband_reset(shared: &Rc<Shared>) {
    let gen = shared.rubberband_gen.get();
    let rb_gen = shared.non_trash_rb_gen.get();
    let shared_idle = shared.clone();
    glib::idle_add_local_once(move || {
        if shared_idle.rubberband_gen.get() == gen {
            shared_idle.clear_rubberband_base();
        }
        if shared_idle.non_trash_rb_gen.get() == rb_gen {
            shared_idle.non_trash_rubberband.set(false);
        }
    });
}

// A press decides between dragging and rubberband selection by its position:
// on a drag handle without Ctrl the item is dragged, anywhere else the
// rubberband runs. GTK would otherwise start both from the same press.
pub(in crate::browser) fn route_presses(stack: &gtk::Stack, items: &Items) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (grid, column) = (items.grid.clone(), items.column.clone());
    let pressed_at = Rc::new(Cell::new((0, 0)));
    let (pressed, shared_press) = (pressed_at.clone(), items.shared.clone());
    click.connect_pressed(move |gesture, _, x, y| {
        pressed.set((x as i32, y as i32));
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        let shift = gdk::ModifierType::SHIFT_MASK;
        let mods = gesture.current_event_state();
        let handle = handle_at(gesture, x, y);
        let on_handle = matches!(handle, Some(Some(_)));
        let trash = shared_press.trash_mode.get();
        let drags = !trash && on_handle && !mods.contains(ctrl);
        grid.set_enable_rubberband(!drags);
        column.set_enable_rubberband(!drags);
        shared_press.clear_rubberband_base();
        let rb_gen = shared_press.non_trash_rb_gen.get().wrapping_add(1);
        shared_press.non_trash_rb_gen.set(rb_gen);
        let merge = should_merge_trash_rubberband(trash, drags, mods);
        shared_press.non_trash_rubberband.set(
            !trash
                && !drags
                && handle.is_some()
                && !mods.intersects(ctrl | shift),
        );
        if merge {
            let base = shared_press.selection.selection().copy();
            *shared_press.rubberband_base.borrow_mut() = Some(base);
        }
        if !trash {
            if let Some(item) =
                handle.and_then(|found| item_at_handle(&shared_press, found))
            {
                let ids = shared_press.drag_targets(item.id);
                shared_press.shell.tx.emit(Msg::StageTempItems(ids));
            }
        }
    });
    let shared = items.shared.clone();
    click.connect_released(move |gesture, _, x, y| {
        shared.clear_rubberband_base();
        let (from_x, from_y) = pressed_at.get();
        let stack = gesture.widget();
        let moved = stack.is_some_and(|stack| {
            stack.drag_check_threshold(from_x, from_y, x as i32, y as i32)
        });
        let Some(handle) = handle_at(gesture, x, y).filter(|_| !moved) else {
            return;
        };
        shared.non_trash_rubberband.set(false);
        let state = gesture.current_event_state();
        let clicked = item_at_handle(&shared, handle);
        gesture.set_state(gtk::EventSequenceState::Claimed);
        shared.shell.tx.emit(match clicked {
            Some(item) => Msg::ClickItem {
                id: item.id,
                ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
                shift: state.contains(gdk::ModifierType::SHIFT_MASK),
            },
            None => Msg::ClickBackground,
        });
    });
    stack.add_controller(click);
    let secondary = gtk::GestureClick::new();
    secondary.set_button(gdk::BUTTON_SECONDARY);
    secondary.set_propagation_phase(gtk::PropagationPhase::Capture);
    let shared_sec = items.shared.clone();
    secondary.connect_pressed(move |gesture, _, x, y| {
        if shared_sec.trash_mode.get() {
            return;
        }
        if matches!(handle_at(gesture, x, y), Some(None)) {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            shared_sec.shell.tx.emit(Msg::OpenCreateMenu { x, y });
        }
    });
    stack.add_controller(secondary);
    let legacy = gtk::EventControllerLegacy::new();
    legacy.set_propagation_phase(gtk::PropagationPhase::Capture);
    let shared_end = items.shared.clone();
    legacy.connect_event(move |_, event| {
        let ended = matches!(
            event.event_type(),
            gdk::EventType::ButtonRelease | gdk::EventType::GrabBroken
        );
        if !ended {
            return glib::Propagation::Proceed;
        }
        let had_base = shared_end.rubberband_base.borrow().is_some();
        let had_rb = shared_end.non_trash_rubberband.get();
        if !had_base && !had_rb {
            return glib::Propagation::Proceed;
        }
        schedule_rubberband_reset(&shared_end);
        glib::Propagation::Proceed
    });
    stack.add_controller(legacy);
}

pub(in crate::browser) fn merge_rubberband_selection(
    sel: &gtk::MultiSelection,
    shared: &Shared,
) {
    let Some(base) = shared.rubberband_base.borrow().clone() else {
        return;
    };
    let current = sel.selection();
    let missing = base.copy();
    missing.subtract(&current);
    if missing.is_empty() {
        return;
    }
    let merged = current.copy();
    merged.union(&base);
    shared.merging_selection.set(true);
    sel.set_selection(&merged, &missing);
    shared.merging_selection.set(false);
}

// --- trash_cursor ---

use std::rc::Weak;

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
