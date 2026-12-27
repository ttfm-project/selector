use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::dnd::{self, Zone};
use super::chrome::{set_header_icon, AreaHeader};
use super::drag::highlight;
use super::menus::{
    append_area_menu, append_pin_set_menu, area_menu, context_menu, menu_box,
    pin_set_menu,
};
use super::model::{PinSetSummary, Snapshot};
use super::{pin_set_wheel_delta, Inner};
use crate::app::{LeftPaneMsg, Msg};
use crate::model::favorites::{
    PinSetIcon, DEFAULT_PIN_SET_ICON, DEFAULT_PIN_SET_NAME,
};
use crate::model::pane_layout::PaneArea;
use crate::ui::Ctx;

fn finish_pin_set_rename_weak(weak: &Weak<Inner>, save: bool) {
    if let Some(inner) = weak.upgrade() {
        inner.finish_pin_set_rename(save);
    }
}

fn pin_set_key_weak(weak: &Weak<Inner>, key: gdk::Key) -> glib::Propagation {
    match weak.upgrade() {
        Some(inner) => inner.pin_set_key(key),
        None => glib::Propagation::Proceed,
    }
}

fn wheel_pin_set_weak(weak: &Weak<Inner>, dy: f64) -> glib::Propagation {
    match weak.upgrade() {
        Some(inner) => inner.wheel_pin_set(dy),
        None => glib::Propagation::Proceed,
    }
}

pub(super) fn set_arrow_visible(arrow: Option<&gtk::Button>, visible: bool) {
    if let Some(button) = arrow {
        button.set_visible(visible);
    }
}

fn step_pin_set_weak(weak: &Weak<Inner>, delta: isize) {
    if let Some(inner) = weak.upgrade() {
        inner
            .ctx
            .tx
            .emit(Msg::LeftPane(LeftPaneMsg::StepPinSet(delta)));
    }
}

fn build_pinned_area_menu(
    ctx: &Ctx,
    snapshot: Option<&Snapshot>,
    expanded: bool,
    show_headers: bool,
) -> gtk::Box {
    let sets = snapshot.map_or(&[][..], |snap| snap.pin_sets.as_slice());
    pin_set_menu(ctx, sets, expanded, show_headers)
}

impl Inner {
    pub(super) fn append_pin_set_menu_to(&self, menu: &gtk::Box) {
        let borrowed = self.snapshot.borrow();
        let sets = borrowed.as_ref().map_or(&[][..], |s| s.pin_sets.as_slice());
        append_pin_set_menu(
            menu,
            &self.ctx,
            sets,
            self.expanded.get(),
            self.show_headers.get(),
        );
    }

    pub(super) fn area_menu_for(&self, area: PaneArea) -> gtk::Box {
        if area != PaneArea::Pinned {
            return area_menu(
                &self.ctx,
                area,
                self.focused.get(),
                self.can_expand(area),
                self.split.get().is_custom(),
            );
        }
        let borrowed = self.snapshot.borrow();
        let menu = build_pinned_area_menu(
            &self.ctx,
            borrowed.as_ref(),
            self.expanded.get(),
            self.show_headers.get(),
        );
        self.append_area_menu_to(&menu, PaneArea::Pinned);
        menu
    }

    pub(super) fn append_area_menu_to(&self, menu: &gtk::Box, area: PaneArea) {
        append_area_menu(
            menu,
            &self.ctx,
            area,
            self.focused.get(),
            self.can_expand(area),
            self.split.get().is_custom(),
        );
    }

    fn pin_set_neighbors(&self) -> (bool, bool) {
        let borrowed = self.snapshot.borrow();
        let Some(snap) = borrowed.as_ref() else {
            return (false, false);
        };
        let has_prev = snap.active_pin_set > 0;
        let has_next = snap.active_pin_set + 1 < snap.pin_sets.len();
        (has_prev, has_next)
    }

    fn wheel_pin_set(&self, dy: f64) -> glib::Propagation {
        if dy == 0.0 {
            return glib::Propagation::Proceed;
        }
        let (has_prev, has_next) = self.pin_set_neighbors();
        if let Some(delta) = pin_set_wheel_delta(dy, has_prev, has_next) {
            self.ctx
                .tx
                .emit(Msg::LeftPane(LeftPaneMsg::StepPinSet(delta)));
        }
        glib::Propagation::Stop
    }

    pub(super) fn connect_pin_set_wheel(self: &Rc<Self>) {
        let flags = gtk::EventControllerScrollFlags::VERTICAL;
        let wheeled = gtk::EventControllerScroll::new(flags);
        let weak = Rc::downgrade(self);
        wheeled.connect_scroll(move |_, _, dy| wheel_pin_set_weak(&weak, dy));
        self.pinned_header.button.add_controller(wheeled);
    }

    pub(super) fn connect_pin_set_entry(self: &Rc<Self>) {
        let entry = &self.pin_set_rename.entry;
        let weak = Rc::downgrade(self);
        entry.connect_activate(move |_| {
            finish_pin_set_rename_weak(&weak, true);
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            pin_set_key_weak(&weak, key)
        });
        entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            finish_pin_set_rename_weak(&weak, true);
        });
        entry.add_controller(focus);
    }

    fn pin_set_key(&self, key: gdk::Key) -> glib::Propagation {
        if key != gdk::Key::Escape || self.pin_set_renaming.get().is_none() {
            return glib::Propagation::Proceed;
        }
        self.finish_pin_set_rename(false);
        glib::Propagation::Stop
    }

    fn finish_pin_set_rename(&self, save: bool) {
        let Some(index) = self.pin_set_renaming.take() else {
            return;
        };
        let text = self.pin_set_rename.entry.text().to_string();
        if let Some(snap) = self.snapshot.borrow().as_ref() {
            self.render_pinned_header(snap);
        }
        if save {
            self.ctx
                .tx
                .emit(Msg::LeftPane(LeftPaneMsg::RenamePinSet(index, text)));
        }
    }

    pub(super) fn active_pin_set_info(
        &self,
    ) -> Option<(usize, String, PinSetIcon)> {
        let borrowed = self.snapshot.borrow();
        let snap = borrowed.as_ref()?;
        let active = snap.pin_sets.get(snap.active_pin_set)?;
        Some((active.index, active.name.clone(), active.icon.clone()))
    }

    pub(super) fn active_pin_set_symbol(&self) -> Option<String> {
        let borrowed = self.snapshot.borrow();
        let snap = borrowed.as_ref()?;
        snap.pin_sets.get(snap.active_pin_set)?.symbol.clone()
    }

    pub(super) fn connect_pinned_header_drop(&self) {
        let hdr = &self.pinned_header.button;
        dnd::drop_target(hdr, &self.ctx.tx, || Zone::Pinned(None));
        let motion = gtk::DropControllerMotion::new();
        motion.connect_enter(|m, _, _| highlight(m, true));
        motion.connect_leave(|m| highlight(m, false));
        hdr.add_controller(motion);
    }

    fn watch_arrow(self: &Rc<Self>, button: &gtk::Button, delta: isize) {
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| step_pin_set_weak(&weak, delta));
        let flags = gtk::EventControllerScrollFlags::VERTICAL;
        let wheeled = gtk::EventControllerScroll::new(flags);
        let weak = Rc::downgrade(self);
        wheeled.connect_scroll(move |_, _, dy| wheel_pin_set_weak(&weak, dy));
        button.add_controller(wheeled);
        let weak = Rc::downgrade(self);
        let menu = move |_: &gtk::Widget| match weak.upgrade() {
            Some(inner) => inner.area_menu_for(PaneArea::Pinned),
            None => menu_box(),
        };
        context_menu(button, &self.ctx, menu);
        self.watch_middle(button, PaneArea::Pinned);
        dnd::drop_target(button, &self.ctx.tx, || Zone::Pinned(None));
    }

    pub(super) fn connect_pin_set_arrows(self: &Rc<Self>) {
        if let Some(prev) = &self.pinned_header.prev_arrow {
            self.watch_arrow(prev, -1);
        }
        if let Some(next) = &self.pinned_header.next_arrow {
            self.watch_arrow(next, 1);
        }
    }

    pub(super) fn watch_header(
        self: &Rc<Self>,
        hdr: &AreaHeader,
        area: PaneArea,
    ) {
        let weak = Rc::downgrade(self);
        hdr.button
            .connect_clicked(move |_| super::emit_focus_toggle(&weak, area));
        let weak = Rc::downgrade(self);
        let menu = move |_: &gtk::Widget| match weak.upgrade() {
            Some(inner) => inner.area_menu_for(area),
            None => menu_box(),
        };
        context_menu(&hdr.button, &self.ctx, menu);
    }

    fn active_pin_set(&self, snapshot: &Snapshot) -> PinSetSummary {
        snapshot
            .pin_sets
            .get(snapshot.active_pin_set)
            .cloned()
            .unwrap_or_else(|| PinSetSummary {
                index: 0,
                name: DEFAULT_PIN_SET_NAME.to_string(),
                icon: PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.to_string()),
                symbol: None,
                active: true,
            })
    }

    pub(super) fn render_pinned_header(&self, snapshot: &Snapshot) {
        let active = self.active_pin_set(snapshot);
        let empty_pin = snapshot.pinned.is_empty();
        let show = self.show_headers.get();
        let expanded = self.expanded.get();
        let has_renaming = self.pin_set_renaming.get().is_some();
        let renaming = show && expanded && has_renaming;
        let has_prev = snapshot.active_pin_set > 0;
        let has_next = snapshot.active_pin_set + 1 < snapshot.pin_sets.len();
        let hdr = &self.pinned_header;
        hdr.label.set_text(&active.name);
        set_header_icon(&hdr.icon_slot, &hdr.shown_icon, &active.icon);
        set_arrow_visible(hdr.prev_arrow.as_ref(), has_prev);
        set_arrow_visible(hdr.next_arrow.as_ref(), has_next);
        self.render_one_header(
            hdr,
            PaneArea::Pinned,
            &active.name,
            empty_pin,
            None,
        );
        hdr.root.set_visible(show && !renaming);
        hdr.button.set_visible(show && !renaming);
        self.pin_set_rename.root.set_visible(renaming);
        hdr.bottom_line.set_visible(show);
    }
}
