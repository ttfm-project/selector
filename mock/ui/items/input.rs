use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::Item;

use super::super::{ancestor, set_class};
use super::shared::{Shared, HANDLE};
use super::Items;
use crate::app::Msg;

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

pub(in crate::ui::items) fn sync_checkbox_subtree(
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

pub(in crate::ui::items) fn should_merge_trash_rubberband(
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

pub(in crate::ui::items) fn schedule_rubberband_reset(shared: &Rc<Shared>) {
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
pub(in crate::ui::items) fn route_presses(stack: &gtk::Stack, items: &Items) {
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
                shared_press.ctx.tx.emit(Msg::StageTempItems(ids));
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
        shared.ctx.tx.emit(match clicked {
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
            shared_sec.ctx.tx.emit(Msg::OpenCreateMenu { x, y });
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

pub(in crate::ui::items) fn merge_rubberband_selection(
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
