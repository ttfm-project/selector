use std::rc::{Rc, Weak};
use std::time::Instant;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::dnd;
use super::chrome::ActiveDrag;
use super::model::{Snapshot, DRAG_THRESHOLD, DROP_ACTIVE, EDGE_REPEAT};
use super::{drag_delta_rows, edge_delta, Inner};
use crate::app::{LeftPaneMsg, Msg};
use crate::model::pane_layout::{
    drag_directions, drag_split, PaneAllocation, PaneArea, SplitHandle,
};
use crate::ui::set_class;

#[derive(Clone, Copy)]
pub(super) struct DragState {
    pub(super) handle: SplitHandle,
    start: PaneAllocation,
    active: bool,
    last_delta: isize,
}

pub(in crate::ui::left_pane) fn highlight(
    motion: &gtk::DropControllerMotion,
    on: bool,
) {
    let allowed = !on || dnd::is_internal_drag(motion.drop().as_ref());
    if let Some(widget) = motion.widget() {
        set_class(&widget, DROP_ACTIVE, on && allowed);
    }
}

pub(super) fn drag_begin(weak: &Weak<Inner>, x: f64, y: f64) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_begin(x, y);
    }
}

pub(super) fn drag_update(
    weak: &Weak<Inner>,
    gesture: &gtk::GestureDrag,
    dy: f64,
) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_update(gesture, dy);
    }
}

pub(super) fn drag_end(weak: &Weak<Inner>) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_end();
    }
}

pub(super) fn drag_cancel(weak: &Weak<Inner>) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_cancel();
    }
}

pub(super) fn edge_tick(weak: &Weak<Inner>) -> glib::ControlFlow {
    let Some(inner) = weak.upgrade() else {
        return glib::ControlFlow::Break;
    };
    let Some((pinned, delta)) = inner.edge_target.get() else {
        inner.edge_timer.set(false);
        return glib::ControlFlow::Break;
    };
    inner.edge_scroll(pinned, delta);
    glib::ControlFlow::Continue
}

impl Inner {
    pub(super) fn stop_edge_scroll(&self, pinned: bool) {
        if self.edge_target.get().is_some_and(|(p, _)| p == pinned) {
            self.edge_target.set(None);
        }
    }

    pub(super) fn update_edge_scroll(
        self: &Rc<Self>,
        pinned: bool,
        motion: &gtk::DropControllerMotion,
        y: f64,
    ) {
        if !dnd::is_internal_drag(motion.drop().as_ref()) {
            return;
        }
        let Some(delta) = edge_delta(motion, y) else {
            self.stop_edge_scroll(pinned);
            return;
        };
        self.edge_target.set(Some((pinned, delta)));
        self.edge_scroll(pinned, delta);
        if self.edge_timer.get() {
            return;
        }
        self.edge_timer.set(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(EDGE_REPEAT, move || edge_tick(&weak));
    }

    pub(super) fn edge_scroll(self: &Rc<Self>, pinned: bool, delta: isize) {
        let now = Instant::now();
        let last = self.edge_scrolled.get();
        if last.is_some_and(|at| now.duration_since(at) < EDGE_REPEAT) {
            return;
        }
        self.edge_scrolled.set(Some(now));
        self.scroll_area(pinned, delta);
    }

    fn pick_handle(&self, x: f64, y: f64) -> Option<SplitHandle> {
        let picked = self.scroller.pick(x, y, gtk::PickFlags::DEFAULT)?;
        let mid = self.middle.root.upcast_ref::<gtk::Widget>();
        if picked == *mid || picked.is_ancestor(mid) {
            return Some(SplitHandle::Middle);
        }
        let bot = self.bottom.root.upcast_ref::<gtk::Widget>();
        if picked == *bot || picked.is_ancestor(bot) {
            return Some(SplitHandle::Bottom);
        }
        None
    }

    pub(super) fn active_drag_for(
        &self,
        snapshot: &Snapshot,
        alloc: PaneAllocation,
    ) -> Option<ActiveDrag> {
        let handle = self.drag.get()?.handle;
        let budget = self.budget();
        let demand = self.demand(snapshot, budget);
        let dirs = drag_directions(alloc, budget, demand, handle);
        Some(ActiveDrag { handle, dirs })
    }

    fn active_drag(&self) -> Option<ActiveDrag> {
        self.drag.get()?;
        let borrowed = self.snapshot.borrow();
        let snapshot = borrowed.as_ref()?;
        let alloc = self.current_alloc(snapshot);
        self.active_drag_for(snapshot, alloc)
    }

    fn sync_header_corners(&self) {
        let focused = self.focused.get();
        let drag = self.active_drag();
        let pairs = [
            (&self.pinned_header, PaneArea::Pinned),
            (&self.fav_header, PaneArea::Favorites),
            (&self.history_header, PaneArea::History),
        ];
        for (hdr, area) in pairs {
            let corners = super::header_corners(area, focused, drag);
            super::sync_header_corner(hdr, corners);
        }
    }

    fn on_drag_begin(&self, x: f64, y: f64) {
        let Some(handle) = self.pick_handle(x, y) else {
            self.drag.set(None);
            self.sync_header_corners();
            return;
        };
        let borrowed = self.snapshot.borrow();
        let Some(snapshot) = borrowed.as_ref() else {
            return;
        };
        if handle == SplitHandle::Middle && snapshot.pinned.is_empty() {
            self.drag.set(None);
            self.sync_header_corners();
            return;
        }
        let start = self.current_alloc(snapshot);
        self.drag.set(Some(DragState {
            handle,
            start,
            active: false,
            last_delta: 0,
        }));
        self.sync_header_corners();
    }

    fn on_drag_update(self: &Rc<Self>, gesture: &gtk::GestureDrag, dy: f64) {
        let Some(mut state) = self.drag.get() else {
            return;
        };
        if !state.active && dy.abs() < DRAG_THRESHOLD {
            return;
        }
        if !state.active {
            state.active = true;
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
        let delta = drag_delta_rows(dy);
        if delta == state.last_delta {
            self.drag.set(Some(state));
            return;
        }
        state.last_delta = delta;
        self.drag.set(Some(state));
        let next = {
            let borrowed = self.snapshot.borrow();
            let Some(snapshot) = borrowed.as_ref() else {
                return;
            };
            let budget = self.budget();
            let demand = self.demand(snapshot, budget);
            drag_split(state.start, budget, demand, state.handle, delta)
        };
        self.focused.set(None);
        self.split.set(next);
        self.render();
    }

    fn on_drag_end(&self) {
        let Some(state) = self.drag.take() else {
            return;
        };
        self.sync_header_corners();
        if state.active {
            let split = self.split.get();
            self.ctx
                .tx
                .emit(Msg::LeftPane(LeftPaneMsg::SetLeftPaneSplit(split)));
        }
    }

    fn on_drag_cancel(&self) {
        if self.drag.take().is_some() {
            self.sync_header_corners();
        }
    }

    pub(super) fn connect_drag(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w_beg = Rc::downgrade(self);
        drag.connect_drag_begin(move |_, x, y| drag_begin(&w_beg, x, y));
        let w_upd = Rc::downgrade(self);
        drag.connect_drag_update(move |g, _, dy| drag_update(&w_upd, g, dy));
        let w_end = Rc::downgrade(self);
        drag.connect_drag_end(move |_, _, _| drag_end(&w_end));
        let w_can = Rc::downgrade(self);
        drag.connect_cancel(move |_, _| drag_cancel(&w_can));
        self.scroller.add_controller(drag);
    }
}
