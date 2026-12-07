use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::dnd::{self, Zone};
use super::super::{focused_within, set_class, Tx};
use crate::app::Msg;
use crate::model::db::TagFilter;
use crate::model::side_mode::finder_pin_visual;

#[derive(Clone)]
pub(super) struct GhostEntry {
    pub(super) entry: gtk::Entry,
    ghost: Rc<RefCell<Option<String>>>,
    focused: Rc<Cell<bool>>,
    suppress_ghost_once: Rc<Cell<bool>>,
    focus_gen: Rc<Cell<u64>>,
    suppress_change: Rc<Cell<bool>>,
    pending: Rc<RefCell<Option<glib::SourceId>>>,
    tx: Tx,
}

#[derive(Clone)]
struct WeakGhostEntry {
    entry: glib::WeakRef<gtk::Entry>,
    ghost: Weak<RefCell<Option<String>>>,
    focused: Weak<Cell<bool>>,
    suppress_ghost_once: Weak<Cell<bool>>,
    focus_gen: Weak<Cell<u64>>,
    suppress_change: Weak<Cell<bool>>,
    pending: Weak<RefCell<Option<glib::SourceId>>>,
    tx: Tx,
}

impl WeakGhostEntry {
    fn upgrade(&self) -> Option<GhostEntry> {
        Some(GhostEntry {
            entry: self.entry.upgrade()?,
            ghost: self.ghost.upgrade()?,
            focused: self.focused.upgrade()?,
            suppress_ghost_once: self.suppress_ghost_once.upgrade()?,
            focus_gen: self.focus_gen.upgrade()?,
            suppress_change: self.suppress_change.upgrade()?,
            pending: self.pending.upgrade()?,
            tx: self.tx.clone(),
        })
    }
}

#[derive(Clone)]
pub(super) struct Finder {
    pub(super) root: gtk::Box,
    pub(super) input: GhostEntry,
    pub(super) pin: gtk::ToggleButton,
    pending: Rc<RefCell<Option<glib::SourceId>>>,
    tx: Tx,
}

#[derive(Clone)]
struct WeakFinder {
    root: glib::WeakRef<gtk::Box>,
    input: WeakGhostEntry,
    pin: glib::WeakRef<gtk::ToggleButton>,
    pending: Weak<RefCell<Option<glib::SourceId>>>,
    tx: Tx,
}

impl WeakFinder {
    fn upgrade(&self) -> Option<Finder> {
        Some(Finder {
            root: self.root.upgrade()?,
            input: self.input.upgrade()?,
            pin: self.pin.upgrade()?,
            pending: self.pending.upgrade()?,
            tx: self.tx.clone(),
        })
    }
}

const TYPING_PAUSE: Duration = Duration::from_millis(250);

fn cancel_pending(pending: &Rc<RefCell<Option<glib::SourceId>>>) {
    if let Some(waiting) = pending.take() {
        waiting.remove();
    }
}

fn schedule_refresh(tx: &Tx, pending: &Rc<RefCell<Option<glib::SourceId>>>) {
    cancel_pending(pending);
    let (typed, done) = (tx.clone(), pending.clone());
    let waiting = glib::timeout_add_local_once(TYPING_PAUSE, move || {
        done.take();
        typed.emit(Msg::Refresh);
    });
    pending.replace(Some(waiting));
}

impl GhostEntry {
    pub(super) fn new(
        tx: &Tx,
        pending: &Rc<RefCell<Option<glib::SourceId>>>,
        tooltip: &str,
    ) -> Self {
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("*"));
        entry.set_hexpand(true);
        entry.add_css_class("finder-entry");
        entry.set_tooltip_text(Some(tooltip));
        let ge = Self {
            entry: entry.clone(),
            ghost: Rc::default(),
            focused: Rc::new(Cell::new(false)),
            suppress_ghost_once: Rc::new(Cell::new(false)),
            focus_gen: Rc::new(Cell::new(0)),
            suppress_change: Rc::new(Cell::new(false)),
            pending: pending.clone(),
            tx: tx.clone(),
        };

        let changed_ge = ge.downgrade();
        entry.connect_changed(move |e| {
            let Some(changed_ge) = changed_ge.upgrade() else {
                return;
            };
            if changed_ge.suppress_change.get() {
                return;
            }
            if !e.text().is_empty() {
                changed_ge.ghost.borrow_mut().take();
                e.set_placeholder_text(Some("*"));
            }
            schedule_refresh(&changed_ge.tx, &changed_ge.pending);
        });

        let state_ge = ge.downgrade();
        entry.connect_state_flags_changed(move |e, _| {
            let Some(state_ge) = state_ge.upgrade() else {
                return;
            };
            if focused_within(e) {
                state_ge.on_focus_in();
            } else {
                state_ge.on_focus_out();
            }
        });

        let focus = gtk::EventControllerFocus::new();
        let enter_ge = ge.downgrade();
        focus.connect_enter(move |_| {
            if let Some(enter_ge) = enter_ge.upgrade() {
                enter_ge.on_focus_in();
            }
        });
        let leave_ge = ge.downgrade();
        focus.connect_leave(move |_| {
            if let Some(leave_ge) = leave_ge.upgrade() {
                leave_ge.on_focus_out();
            }
        });
        entry.add_controller(focus);

        let act_ge = ge.downgrade();
        entry.connect_activate(move |e| {
            let Some(act_ge) = act_ge.upgrade() else {
                return;
            };
            cancel_pending(&act_ge.pending);
            act_ge.tx.emit(Msg::Refresh);
            clear_window_focus(e);
        });

        let keys = gtk::EventControllerKey::new();
        let key_ge = ge.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(key_ge) = key_ge.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let erase = matches!(key, gdk::Key::BackSpace | gdk::Key::Delete);
            if erase && key_ge.clear_ghost_if_empty() {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(keys);

        ge
    }

    fn downgrade(&self) -> WeakGhostEntry {
        WeakGhostEntry {
            entry: self.entry.downgrade(),
            ghost: Rc::downgrade(&self.ghost),
            focused: Rc::downgrade(&self.focused),
            suppress_ghost_once: Rc::downgrade(&self.suppress_ghost_once),
            focus_gen: Rc::downgrade(&self.focus_gen),
            suppress_change: Rc::downgrade(&self.suppress_change),
            pending: Rc::downgrade(&self.pending),
            tx: self.tx.clone(),
        }
    }

    pub(super) fn on_focus_in(&self) {
        if self.focused.replace(true) {
            return;
        }
        if self.suppress_ghost_once.replace(false) {
            return;
        }
        let cur = self.entry.text().trim().to_string();
        if cur.is_empty() || cur == "*" {
            return;
        }
        self.ghost.replace(Some(cur.clone()));
        self.entry.set_placeholder_text(Some(&cur));
        self.suppress_change.set(true);
        self.entry.set_text("");
        self.suppress_change.set(false);
    }

    pub(super) fn on_focus_out(&self) {
        self.suppress_ghost_once.set(false);
        if !self.focused.replace(false) {
            return;
        }
        if !self.entry.text().is_empty() {
            return;
        }
        let Some(prev) = self.ghost.borrow_mut().take() else {
            return;
        };
        self.entry.set_placeholder_text(Some("*"));
        self.suppress_change.set(true);
        self.entry.set_text(&prev);
        self.suppress_change.set(false);
    }

    pub(super) fn clear_ghost_if_empty(&self) -> bool {
        if self.entry.text().is_empty() && self.ghost.borrow().is_some() {
            self.ghost.borrow_mut().take();
            self.entry.set_placeholder_text(Some("*"));
            cancel_pending(&self.pending);
            self.tx.emit(Msg::Refresh);
            return true;
        }
        false
    }

    pub(super) fn set_value(&self, text: &str, immediate: bool) {
        self.focus_gen.set(self.focus_gen.get().wrapping_add(1));
        self.suppress_ghost_once.set(false);
        self.ghost.borrow_mut().take();
        self.entry.set_placeholder_text(Some("*"));
        if immediate {
            cancel_pending(&self.pending);
            self.suppress_change.set(true);
            self.entry.set_text(text);
            self.suppress_change.set(false);
        } else {
            self.entry.set_text(text);
        }
    }

    fn focus_for_edit(&self) {
        self.suppress_ghost_once.set(!self.focused.get());
        self.entry.grab_focus_without_selecting();
        self.entry.set_position(-1);
    }

    pub(super) fn set_value_for_edit(&self, text: &str) {
        self.set_value(text, true);
        if text.is_empty() {
            return;
        }
        self.focus_for_edit();
        let gen = self.focus_gen.get();
        let ge = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(ge) = ge.upgrade() else {
                return;
            };
            if ge.focus_gen.get() == gen && !focused_within(&ge.entry) {
                ge.focus_for_edit();
            }
        });
    }

    pub(super) fn effective_text(&self) -> String {
        let raw = if !self.entry.text().is_empty() {
            self.entry.text().trim().to_string()
        } else {
            self.ghost
                .borrow()
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_string()
        };
        if raw == "*" {
            String::new()
        } else {
            raw
        }
    }

    fn has_value(&self) -> bool {
        !self.effective_text().is_empty()
    }
}

fn is_widget_inside(
    widget: &gtk::Widget,
    container: &impl IsA<gtk::Widget>,
) -> bool {
    *widget == *container.upcast_ref::<gtk::Widget>()
        || widget.is_ancestor(container)
}

pub(super) fn should_clear_finder_focus(
    picked: Option<&gtk::Widget>,
    input: &gtk::Entry,
) -> bool {
    !picked.is_some_and(|w| is_widget_inside(w, input))
}

pub(super) fn clear_window_focus(widget: &impl IsA<gtk::Widget>) {
    if let Some(window) = widget.root().and_downcast::<gtk::Window>() {
        gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
    }
}

pub(super) fn finder_has_focus(input: &gtk::Entry) -> bool {
    focused_within(input)
}

fn apply_finder_pin_visual(pin: &gtk::ToggleButton, pinned: bool) {
    let (icon, tooltip) = finder_pin_visual(pinned);
    pin.set_icon_name(icon);
    pin.set_tooltip_text(Some(tooltip));
    set_class(pin, "finder-pinned", pinned);
}

impl Finder {
    pub(super) fn new(tx: &Tx) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("finder-box");
        root.set_tooltip_text(Some(
            "絞り込み (無ければ追加できます / タグ・Type ドロップで絞込)",
        ));
        let lens = gtk::Image::from_icon_name("system-search-symbolic");
        lens.add_css_class("finder-lens");
        let pending = Rc::new(RefCell::new(None));
        let input = GhostEntry::new(
            tx,
            &pending,
            "絞り込み (例: todo / status:todo / status:)",
        );
        let pin = gtk::ToggleButton::new();
        pin.set_widget_name("finder-pin");
        pin.add_css_class("flat");
        pin.add_css_class("finder-pin");
        apply_finder_pin_visual(&pin, false);
        pin.set_opacity(0.45);
        root.append(&lens);
        root.append(&input.entry);
        root.append(&pin);
        dnd::drop_target(&root, tx, || Zone::SideFinder);

        let finder = Self {
            root,
            input,
            pin,
            pending,
            tx: tx.clone(),
        };

        let pin_finder = finder.downgrade();
        finder.pin.connect_toggled(move |btn| {
            let pinned = btn.is_active();
            apply_finder_pin_visual(btn, pinned);
            if !pinned {
                if let Some(pin_finder) = pin_finder.upgrade() {
                    pin_finder.reset_now();
                }
            } else {
                btn.set_opacity(1.0);
            }
        });

        let esc_finder = finder.downgrade();
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            let Some(esc_finder) = esc_finder.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !esc_finder.is_pinned() && esc_finder.has_any_filter() {
                esc_finder.reset_now();
                clear_window_focus(&esc_finder.root);
                return glib::Propagation::Stop;
            }
            if finder_has_focus(&esc_finder.input.entry) {
                clear_window_focus(&esc_finder.root);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        finder.root.add_controller(keys);

        finder
    }

    fn downgrade(&self) -> WeakFinder {
        WeakFinder {
            root: self.root.downgrade(),
            input: self.input.downgrade(),
            pin: self.pin.downgrade(),
            pending: Rc::downgrade(&self.pending),
            tx: self.tx.clone(),
        }
    }

    pub(super) fn reset_quiet(&self) {
        cancel_pending(&self.pending);
        self.input.set_value("", true);
        set_class(&self.root, "finder-active", false);
    }

    fn reset_now(&self) {
        self.reset_quiet();
        self.tx.emit(Msg::Refresh);
    }

    pub(super) fn reset(&self) {
        self.reset_quiet();
    }

    pub(super) fn set_filter(&self, query: &str) {
        self.input.set_value_for_edit(query);
    }

    pub(super) fn filter(&self) -> TagFilter {
        TagFilter::parse(&self.input.effective_text())
    }

    pub(super) fn raw_text(&self) -> String {
        self.input.effective_text()
    }

    pub(super) fn has_any_filter(&self) -> bool {
        self.input.has_value()
    }

    pub(super) fn is_pinned(&self) -> bool {
        self.pin.is_active()
    }

    #[cfg(test)]
    pub(super) fn set_pinned(&self, pinned: bool) {
        self.pin.set_active(pinned);
    }

    pub(super) fn sync(&self) {
        let active = !self.filter().is_empty();
        let pinned = self.pin.is_active();
        set_class(&self.root, "finder-active", active);
        apply_finder_pin_visual(&self.pin, pinned);
        self.pin
            .set_opacity(if active || pinned { 1.0 } else { 0.45 });
    }
}
