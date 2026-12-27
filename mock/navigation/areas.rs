use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Instant;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use super::chrome::Renamer;
use super::layout::{separator_peaks, PaneAllocation, PaneArea, PeakInput};
use super::menus::{context_menu, favorite_menu, history_menu};
use super::view_model::{
    history_icon_widget, history_rows, icon_widget, replaced, AreaKey,
    FavoriteRow, HistoryRow, Snapshot, ACTIVE, DRAG_THRESHOLD, DROP_ACTIVE,
    EDGE_REPEAT, FLASHING, ICON_WIDTH, ROW_HEIGHT,
};
use super::{
    append_area_menu_from, append_pin_set_menu_from_if_hidden, set_peak, Inner,
};
use super::{drag_delta_rows, edge_delta};
use crate::app::{LeftPaneMsg, Msg};
use crate::kit::dnd::{self, Zone};
use crate::kit::{ancestor, clear, on_click, set_class};

fn row_button(
    icon: &gtk::Widget,
    text: &str,
    tooltip: &str,
    expanded: bool,
) -> gtk::Button {
    icon.set_size_request(ICON_WIDTH, -1);
    let label = gtk::Label::new(Some(text));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_visible(expanded);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(icon);
    content.append(&label);
    let button = gtk::Button::new();
    button.set_focus_on_click(false);
    button.add_css_class("flat");
    button.add_css_class("left-pane-row");
    button.set_child(Some(&content));
    button.set_size_request(-1, ROW_HEIGHT);
    button.set_tooltip_text(Some(tooltip));
    button
}

pub(super) fn end_flash(weak: &Weak<Inner>, fav_index: usize) {
    let Some(inner) = weak.upgrade() else {
        return;
    };
    if inner.flash.get() == Some(fav_index) {
        inner.flash.set(None);
        inner.render();
    }
}

pub(super) fn child_index_at(
    container: &gtk::Box,
    x: f64,
    y: f64,
) -> Option<usize> {
    let picked = container.pick(x, y, gtk::PickFlags::DEFAULT)?;
    if picked.is::<gtk::Text>() {
        return None;
    }
    let root = container.upcast_ref::<gtk::Widget>();
    let row = ancestor(&picked, |w| w.parent().as_ref() == Some(root))?;
    let mut index = 0usize;
    let mut child = container.first_child();
    while let Some(node) = child {
        if node == row {
            return Some(index);
        }
        index += 1;
        child = node.next_sibling();
    }
    None
}

fn nth_child(container: &gtk::Box, index: usize) -> Option<gtk::Widget> {
    let mut current = container.first_child();
    for _ in 0..index {
        current = current?.next_sibling();
    }
    current
}

pub(super) fn sync_flash(
    area: &gtk::Box,
    rows: &[(usize, FavoriteRow)],
    flash: Option<usize>,
) {
    let mut child = area.first_child();
    for (_, row) in rows {
        let Some(widget) = child else {
            break;
        };
        set_class(&widget, FLASHING, flash == Some(row.fav_index));
        child = widget.next_sibling();
    }
}

impl Inner {
    pub(super) fn symbol_of(&self, fav_index: usize) -> Option<String> {
        let snapshot = self.snapshot.borrow();
        let all = snapshot
            .iter()
            .flat_map(|s| s.pinned.iter().chain(&s.favorites));
        let mut rows = all.filter(|row| row.fav_index == fav_index);
        rows.find_map(|row| row.symbol.clone())
    }

    pub(super) fn query_of(&self, fav_index: usize) -> String {
        self.snapshot
            .borrow()
            .iter()
            .flat_map(|s| s.pinned.iter().chain(&s.favorites))
            .find(|row| row.fav_index == fav_index)
            .map(|row| row.query.clone())
            .unwrap_or_default()
    }

    pub(super) fn row_widget(&self, fav_index: usize) -> Option<gtk::Widget> {
        let find = |area: &gtk::Box, shown: &RefCell<Option<AreaKey>>| {
            let borrowed = shown.borrow();
            let pos = borrowed
                .as_ref()?
                .rows
                .iter()
                .position(|(_, row)| row.fav_index == fav_index)?;
            nth_child(area, pos)
        };
        find(&self.pinned, &self.shown_pinned)
            .or_else(|| find(&self.favorites, &self.shown_favorites))
    }

    pub(super) fn history_symbol_of(&self, query: &str) -> Option<String> {
        let snapshot = self.snapshot.borrow();
        let mut rows = snapshot
            .iter()
            .flat_map(|s| &s.history)
            .filter(|row| row.query == query);
        rows.find_map(|row| row.symbol.clone())
    }

    pub(super) fn history_row_widget(
        &self,
        query: &str,
    ) -> Option<gtk::Widget> {
        let shown = self.shown_history.borrow();
        let pos = shown
            .as_ref()?
            .0
            .iter()
            .position(|row| row.enabled && row.query == query)?;
        nth_child(&self.history, pos)
    }

    pub(super) fn render_area(
        self: &Rc<Self>,
        pinned: bool,
        rows: Vec<(usize, FavoriteRow)>,
    ) {
        let key = AreaKey {
            rows,
            expanded: self.expanded.get(),
            renaming: self.renaming.get(),
        };
        let shown = match pinned {
            true => &self.shown_pinned,
            false => &self.shown_favorites,
        };
        let area = self.area(pinned);
        if replaced(shown, key.clone()) {
            clear(area);
            for (slot, row) in &key.rows {
                let slot = pinned.then_some(*slot);
                let widget = self.favorite_widget(row, slot);
                area.append(&widget);
            }
        }
        sync_flash(area, &key.rows, self.flash.get());
    }

    fn favorite_widget(
        self: &Rc<Self>,
        row: &FavoriteRow,
        slot: Option<usize>,
    ) -> gtk::Widget {
        let expanded = self.expanded.get();
        if expanded && self.renaming.get() == Some(row.fav_index) {
            return self.rename_widget(row);
        }
        let icon = icon_widget(&row.icon);
        let button = row_button(&icon, &row.label, &row.query, expanded);
        set_class(&button, ACTIVE, row.active);
        let flashing = self.flash.get() == Some(row.fav_index);
        set_class(&button, FLASHING, flashing);
        on_click(&button, &self.shell.tx, Msg::SetQuery(row.query.clone()));
        if slot.is_some() {
            let zone = Zone::Pinned(slot);
            dnd::drop_target(&button, &self.shell.tx, move || zone.clone());
        }
        let area = match slot.is_some() {
            true => PaneArea::Pinned,
            false => PaneArea::Favorites,
        };
        let (shell, data, weak) =
            (self.shell.clone(), row.clone(), Rc::downgrade(self));
        let menu = move || {
            let box_ = favorite_menu(&shell, &data, expanded);
            if area == PaneArea::Pinned {
                append_pin_set_menu_from_if_hidden(&weak, &box_);
            }
            append_area_menu_from(&weak, &box_, area);
            box_
        };
        context_menu(&button, &self.shell, menu);
        button.upcast()
    }

    fn rename_widget(self: &Rc<Self>, row: &FavoriteRow) -> gtk::Widget {
        let entry = gtk::Entry::new();
        entry.set_text(&row.label);
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        let icon = icon_widget(&row.icon);
        icon.set_size_request(ICON_WIDTH, -1);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.set_size_request(-1, ROW_HEIGHT);
        content.append(&icon);
        content.append(&entry);
        let renamer = Renamer {
            inner: Rc::downgrade(self),
            index: row.fav_index,
            entry: entry.clone(),
        };
        renamer.watch();
        self.rename_entry.replace(Some(entry));
        content.upcast()
    }

    fn ensure_history_loaded(
        &self,
        snapshot: &Snapshot,
        alloc: &PaneAllocation,
    ) {
        let need = snapshot.history_scroll + alloc.history_rows;
        if need <= snapshot.history_total || !snapshot.history_has_older {
            self.requested_history.set(None);
            return;
        }
        let req = (snapshot.history_total, alloc.history_rows);
        if self.requested_history.get() != Some(req) {
            self.requested_history.set(Some(req));
            self.shell.tx.emit(Msg::LeftPane(LeftPaneMsg::ScrollHistory(
                0,
                alloc.history_rows,
            )));
        }
    }

    pub(super) fn render_history(
        self: &Rc<Self>,
        snapshot: &Snapshot,
        alloc: &PaneAllocation,
    ) {
        self.ensure_history_loaded(snapshot, alloc);
        let rows = history_rows(snapshot, alloc);
        let key = (rows, self.expanded.get());
        if !replaced(&self.shown_history, key.clone()) {
            return;
        }
        let ticks: Vec<_> = key.0.iter().map(|row| row.tick).collect();
        self.history_ticks.replace(ticks);
        self.history_scale.queue_draw();
        clear(&self.history);
        for row in &key.0 {
            let widget = self.history_widget(row, key.1);
            self.history.append(&widget);
        }
    }

    pub(super) fn connect_history_actions(
        &self,
        button: &gtk::Button,
        age: usize,
        query: &str,
    ) {
        let suppressed = Rc::new(Cell::new(false));
        let long_press = gtk::GestureLongPress::new();
        long_press.set_button(gdk::BUTTON_PRIMARY);
        let (tx, fav_query, flag) =
            (self.shell.tx.clone(), query.to_string(), suppressed.clone());
        long_press.connect_pressed(move |gesture, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            flag.set(true);
            tx.emit(Msg::LeftPane(LeftPaneMsg::ToggleFavorite(
                fav_query.clone(),
            )));
        });
        button.add_controller(long_press);
        let tx = self.shell.tx.clone();
        button.connect_clicked(move |_| {
            if suppressed.replace(false) {
                return;
            }
            tx.emit(Msg::LeftPane(LeftPaneMsg::SelectHistory(age)));
        });
    }

    fn history_widget(
        self: &Rc<Self>,
        row: &HistoryRow,
        expanded: bool,
    ) -> gtk::Button {
        let icon = history_icon_widget(row);
        let tip = match row.enabled {
            true => row.text.as_str(),
            false => "履歴はありません",
        };
        let button = row_button(&icon, &row.text, tip, expanded);
        button.set_sensitive(row.enabled);
        if let Some(tick) = row.tick {
            button.add_css_class(tick.css_class());
        }
        if row.current {
            button.set_widget_name("left-pane-current");
            set_class(&button, ACTIVE, true);
        }
        if !row.enabled {
            return button;
        }
        self.connect_history_actions(&button, row.age, &row.query);
        let (shell, data, weak) =
            (self.shell.clone(), row.clone(), Rc::downgrade(self));
        let menu = move || {
            let box_ = history_menu(&shell, &data);
            append_area_menu_from(&weak, &box_, PaneArea::History);
            box_
        };
        context_menu(&button, &self.shell, menu);
        button
    }

    pub(super) fn render_peaks(
        &self,
        snapshot: &Snapshot,
        alloc: &PaneAllocation,
    ) {
        let max_scroll =
            snapshot.history_total.saturating_sub(alloc.history_rows);
        let history_scroll = snapshot.history_scroll.min(max_scroll);
        let peaks = separator_peaks(PeakInput {
            pinned_offset: self.pinned_offset.get(),
            pinned_shown: alloc.pinned_rows,
            pinned_total: snapshot.pinned.len(),
            fav_offset: self.fav_offset.get(),
            fav_shown: alloc.fav_rows,
            fav_total: snapshot.favorites.len(),
            history_scroll,
            history_shown: alloc.history_rows,
            history_total: snapshot.history_total,
            history_has_older: snapshot.history_has_older,
        });
        set_peak(self.top.lower.as_ref(), peaks.pinned_above);
        set_peak(self.middle.upper.as_ref(), peaks.pinned_below);
        set_peak(self.middle.lower.as_ref(), peaks.fav_above);
        set_peak(self.bottom.upper.as_ref(), peaks.fav_below);
        set_peak(self.bottom.lower.as_ref(), peaks.history_above);
        set_peak(self.foot.upper.as_ref(), peaks.history_below);
    }
}

pub(super) fn history_with_scale(
    history: &gtk::Box,
    scale: &gtk::DrawingArea,
) -> gtk::Overlay {
    let wrap = gtk::Overlay::new();
    wrap.set_child(Some(history));
    wrap.add_overlay(scale);
    wrap
}

// --- drag ---

use super::chrome::ActiveDrag;
use super::layout::{drag_directions, drag_split, SplitHandle};
use relm4::gtk::glib;

#[derive(Clone, Copy)]
pub(super) struct DragState {
    pub(super) handle: SplitHandle,
    start: PaneAllocation,
    active: bool,
    last_delta: isize,
}

pub(in crate::navigation) fn highlight(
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
            self.shell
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
