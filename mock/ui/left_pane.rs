mod chrome;
mod home;
mod menus;
mod model;
mod rows;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Instant;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

#[cfg(test)]
use chrome::paint_header_band;
#[cfg(test)]
use chrome::peak_bounds;
use chrome::{
    fixed_chrome_height, set_header_icon, AreaHeader, BoundarySpec,
    PinSetRenameRow, Separator,
};
pub(crate) use chrome::{
    header_corners, ActiveDrag, HeaderCornerColor, HeaderCorners,
};
use home::HomeSection;
pub use menus::{
    append_area_menu, append_pin_set_menu, area_menu, pin_set_menu,
};
use menus::{context_menu, menu_box};
#[cfg(test)]
pub use menus::{favorite_menu, history_menu, home_menu};
#[cfg(test)]
use model::history_rows;
#[cfg(test)]
pub use model::HistoryRow;
#[cfg(not(test))]
use model::FLASH;
#[cfg(test)]
pub(crate) use model::FLASH;
use model::{
    snapshot, AreaKey, HistoryKey, Snapshot, COLLAPSED_WIDTH, DRAG_THRESHOLD,
    DROP_ACTIVE, DROP_STRIP, EDGE_REPEAT, EXPANDED_WIDTH, FALLBACK_ROWS,
    FAV_HEADER_ICON, HEADER_DRAG_DOWN, HEADER_DRAG_UP, HEADER_EMPTY,
    HEADER_FOCUSED, HISTORY_HEADER_ICON,
};
pub use model::{FavoriteRow, HomeRow, PinSetSummary, ROW_HEIGHT};
use rows::{child_index_at, end_flash, history_with_scale};

use super::dnd::{self, Payload, Zone};
use super::history_scale::{history_scale_widget, HistoryTick};
use super::icon_picker::{open_icon_picker, open_icon_picker_for, IconTarget};
use super::{scrolled, set_class, Ctx};
use crate::app::{LeftPaneMsg, Msg};
use crate::model::favorites::{
    FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON, DEFAULT_PIN_SET_NAME,
};
use crate::model::pane_layout::{
    allocate_for_focus, clamp_scroll, drag_directions, drag_split,
    reveal_offset, PaneAllocation, PaneArea, PaneDemand, PaneSplit,
    SplitHandle,
};
use crate::model::query::QueryBar;

fn area(name: &str, min_height: i32) -> gtk::Box {
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    area.set_widget_name(name);
    area.set_size_request(-1, min_height);
    area
}

fn visible(
    offset: &Cell<usize>,
    shown: usize,
    rows: &[FavoriteRow],
) -> Vec<(usize, FavoriteRow)> {
    let start = clamp_scroll(offset.get(), shown, rows.len());
    offset.set(start);
    let end = (start + shown).min(rows.len());
    (start..end).zip(rows[start..end].iter().cloned()).collect()
}

fn reveal_in(offset: &Cell<usize>, shown: usize, slot: Option<usize>) {
    let Some(slot) = slot else {
        return;
    };
    let next = reveal_offset(offset.get(), shown, slot);
    offset.set(next);
}

fn scroll(weak: &Weak<Inner>, pinned: bool, delta: isize) {
    if let Some(inner) = weak.upgrade() {
        inner.scroll_area(pinned, delta);
    }
}

fn wheel(weak: &Weak<Inner>, pinned: bool, dy: f64) -> glib::Propagation {
    if dy == 0.0 {
        return glib::Propagation::Proceed;
    }
    let delta = if dy > 0.0 { 1 } else { -1 };
    scroll(weak, pinned, delta);
    glib::Propagation::Stop
}

fn on_peak(
    button: &gtk::Button,
    weak: Weak<Inner>,
    pinned: bool,
    delta: isize,
) {
    button.connect_clicked(move |_| scroll(&weak, pinned, delta));
}

fn connect_peak(
    button: Option<&gtk::Button>,
    weak: Weak<Inner>,
    pinned: bool,
    delta: isize,
) {
    if let Some(btn) = button {
        on_peak(btn, weak, pinned, delta);
    }
}

fn on_history_peak(button: &gtk::Button, weak: Weak<Inner>, delta: isize) {
    button.connect_clicked(move |_| {
        if let Some(inner) = weak.upgrade() {
            inner.step_history(delta);
        }
    });
}

fn connect_history_peak(
    button: Option<&gtk::Button>,
    weak: Weak<Inner>,
    delta: isize,
) {
    if let Some(btn) = button {
        on_history_peak(btn, weak, delta);
    }
}

pub(super) fn set_peak(button: Option<&gtk::Button>, visible: bool) {
    if let Some(btn) = button {
        btn.set_visible(visible);
    }
}

fn drag_delta_rows(dy: f64) -> isize {
    if !dy.is_finite() {
        return 0;
    }
    (dy / f64::from(ROW_HEIGHT)).round() as isize
}

fn header_tip(title: &str, focused: bool, empty: bool) -> String {
    if empty {
        return format!("{title}（0 件・ここへドロップ）");
    }
    if focused {
        return format!("{title}（クリックで元の高さに戻す）");
    }
    format!("{title}（クリックで拡大）")
}

fn emit_focus_toggle(weak: &Weak<Inner>, area: PaneArea) {
    if let Some(inner) = weak.upgrade() {
        inner.toggle_focus(area);
    }
}

pub(crate) fn pin_set_wheel_delta(
    dy: f64,
    has_prev: bool,
    has_next: bool,
) -> Option<isize> {
    if dy > 0.0 && has_next {
        Some(1)
    } else if dy < 0.0 && has_prev {
        Some(-1)
    } else {
        None
    }
}

fn append_area_menu_from(weak: &Weak<Inner>, menu: &gtk::Box, area: PaneArea) {
    if let Some(inner) = weak.upgrade() {
        inner.append_area_menu_to(menu, area);
    }
}

fn append_pin_set_menu_from_if_hidden(weak: &Weak<Inner>, menu: &gtk::Box) {
    if let Some(inner) = weak.upgrade() {
        if !inner.show_headers.get() {
            inner.append_pin_set_menu_to(menu);
        }
    }
}

fn drag_begin(weak: &Weak<Inner>, x: f64, y: f64) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_begin(x, y);
    }
}

fn drag_update(weak: &Weak<Inner>, gesture: &gtk::GestureDrag, dy: f64) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_update(gesture, dy);
    }
}

fn drag_end(weak: &Weak<Inner>) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_end();
    }
}

fn drag_cancel(weak: &Weak<Inner>) {
    if let Some(inner) = weak.upgrade() {
        inner.on_drag_cancel();
    }
}

pub(super) fn highlight(motion: &gtk::DropControllerMotion, on: bool) {
    let allowed = !on || dnd::is_internal_drag(motion.drop().as_ref());
    if let Some(widget) = motion.widget() {
        set_class(&widget, DROP_ACTIVE, on && allowed);
    }
}

fn edge_delta(motion: &gtk::DropControllerMotion, y: f64) -> Option<isize> {
    let height = f64::from(motion.widget()?.height());
    let edge = f64::from(ROW_HEIGHT) / 2.0;
    match (y < edge, y > height - edge) {
        (true, _) => Some(-1),
        (_, true) => Some(1),
        _ => None,
    }
}

fn edge_tick(weak: &Weak<Inner>) -> glib::ControlFlow {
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

fn follow_height(weak: &Weak<Inner>) -> glib::ControlFlow {
    let Some(inner) = weak.upgrade() else {
        return glib::ControlFlow::Break;
    };
    if inner.scroller.height() != inner.height.get() {
        inner.render();
    }
    glib::ControlFlow::Continue
}

fn toggle_expanded(weak: &Weak<Inner>) {
    if let Some(inner) = weak.upgrade() {
        inner.toggle_expanded();
    }
}

#[derive(Clone, Copy)]
struct DragState {
    handle: SplitHandle,
    start: PaneAllocation,
    active: bool,
    last_delta: isize,
}

struct Inner {
    pub(in crate::ui::left_pane) ctx: Ctx,
    root: gtk::Box,
    pub(in crate::ui::left_pane) home: HomeSection,
    scroller: gtk::ScrolledWindow,
    pinned_header: AreaHeader,
    pin_set_rename: PinSetRenameRow,
    fav_header: AreaHeader,
    history_header: AreaHeader,
    pub(in crate::ui::left_pane) pinned: gtk::Box,
    pub(in crate::ui::left_pane) favorites: gtk::Box,
    pub(in crate::ui::left_pane) history: gtk::Box,
    pub(in crate::ui::left_pane) history_scale: gtk::DrawingArea,
    pub(in crate::ui::left_pane) history_ticks:
        Rc<RefCell<Vec<Option<HistoryTick>>>>,
    pub(in crate::ui::left_pane) top: Separator,
    pub(in crate::ui::left_pane) middle: Separator,
    pub(in crate::ui::left_pane) bottom: Separator,
    pub(in crate::ui::left_pane) foot: Separator,
    focused: Cell<Option<PaneArea>>,
    split: Cell<PaneSplit>,
    show_headers: Cell<bool>,
    drag: Cell<Option<DragState>>,
    pub(in crate::ui::left_pane) requested_history:
        Cell<Option<(usize, usize)>>,
    pub(in crate::ui::left_pane) expanded: Cell<bool>,
    pub(in crate::ui::left_pane) pinned_offset: Cell<usize>,
    pub(in crate::ui::left_pane) fav_offset: Cell<usize>,
    reveal: Cell<Option<usize>>,
    pub(in crate::ui::left_pane) flash: Cell<Option<usize>>,
    pub(in crate::ui::left_pane) renaming: Cell<Option<usize>>,
    pub(in crate::ui::left_pane) rename_entry: RefCell<Option<gtk::Entry>>,
    pin_set_renaming: Cell<Option<usize>>,
    shown_pin_set: Cell<usize>,
    height: Cell<i32>,
    edge_scrolled: Cell<Option<Instant>>,
    edge_target: Cell<Option<(bool, isize)>>,
    edge_timer: Cell<bool>,
    pub(in crate::ui::left_pane) snapshot: RefCell<Option<Snapshot>>,
    pub(in crate::ui::left_pane) shown_home: RefCell<Option<(HomeRow, bool)>>,
    pub(in crate::ui::left_pane) shown_pinned: RefCell<Option<AreaKey>>,
    pub(in crate::ui::left_pane) shown_favorites: RefCell<Option<AreaKey>>,
    pub(in crate::ui::left_pane) shown_history: RefCell<Option<HistoryKey>>,
}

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

fn set_arrow_visible(arrow: Option<&gtk::Button>, visible: bool) {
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

fn sync_header_corner(hdr: &AreaHeader, corners: HeaderCorners) {
    if hdr.corner.replace(corners) != corners {
        hdr.bg.queue_draw();
    }
    let up = corners.top == HeaderCornerColor::Blue;
    let down = corners.bottom == HeaderCornerColor::Blue;
    set_class(&hdr.button, HEADER_DRAG_UP, up);
    set_class(&hdr.button, HEADER_DRAG_DOWN, down);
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
    fn connect_peaks(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        connect_peak(self.top.lower.as_ref(), weak, true, -1);
        let weak = Rc::downgrade(self);
        connect_peak(self.middle.upper.as_ref(), weak, true, 1);
        let weak = Rc::downgrade(self);
        connect_peak(self.middle.lower.as_ref(), weak, false, -1);
        let weak = Rc::downgrade(self);
        connect_peak(self.bottom.upper.as_ref(), weak, false, 1);
        let bl = self.bottom.lower.as_ref();
        connect_history_peak(bl, Rc::downgrade(self), -1);
        let fu = self.foot.upper.as_ref();
        connect_history_peak(fu, Rc::downgrade(self), 1);
    }

    fn connect(self: &Rc<Self>, toggle: &gtk::Button) {
        let weak = Rc::downgrade(self);
        toggle.connect_clicked(move |_| toggle_expanded(&weak));
        self.connect_peaks();
        self.connect_headers();
        self.connect_pin_set_entry();
        self.connect_drag();
        self.connect_middle_clicks();
        self.connect_area_menus();
        self.connect_home();
        self.connect_area(true);
        self.connect_area(false);
        self.connect_history();
        let weak = Rc::downgrade(self);
        self.root
            .add_tick_callback(move |_, _| follow_height(&weak));
    }

    fn connect_history(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        dnd::drag_source_at(&self.history, move |_, x, y| {
            let inner = weak.upgrade()?;
            inner.prepare_history_drag(x, y)
        });
        let flags = gtk::EventControllerScrollFlags::VERTICAL;
        let wheeled = gtk::EventControllerScroll::new(flags);
        let weak = Rc::downgrade(self);
        wheeled.connect_scroll(move |_, _, dy| match weak.upgrade() {
            Some(inner) => inner.wheel_history(dy),
            None => glib::Propagation::Proceed,
        });
        self.history.add_controller(wheeled);
    }

    fn area(&self, pinned: bool) -> &gtk::Box {
        if pinned {
            &self.pinned
        } else {
            &self.favorites
        }
    }

    fn connect_area(self: &Rc<Self>, pinned: bool) {
        let area = self.area(pinned);
        let zone = match pinned {
            true => Zone::Pinned(None),
            false => Zone::Favorites,
        };
        dnd::drop_target(area, &self.ctx.tx, move || zone.clone());
        let weak = Rc::downgrade(self);
        dnd::drag_source_at(area, move |_, x, y| {
            let inner = weak.upgrade()?;
            inner.prepare_favorite_drag(pinned, x, y)
        });
        let flags = gtk::EventControllerScrollFlags::VERTICAL;
        let wheeled = gtk::EventControllerScroll::new(flags);
        let weak = Rc::downgrade(self);
        wheeled.connect_scroll(move |_, _, dy| wheel(&weak, pinned, dy));
        area.add_controller(wheeled);
        let motion = gtk::DropControllerMotion::new();
        motion.connect_enter(|motion, _, _| highlight(motion, true));
        let weak_leave = Rc::downgrade(self);
        motion.connect_leave(move |motion| {
            highlight(motion, false);
            if let Some(inner) = weak_leave.upgrade() {
                inner.stop_edge_scroll(pinned);
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |motion, _, y| {
            if let Some(inner) = weak.upgrade() {
                inner.update_edge_scroll(pinned, motion, y);
            }
        });
        area.add_controller(motion);
    }

    fn prepare_favorite_drag(
        &self,
        pinned: bool,
        x: f64,
        y: f64,
    ) -> Option<(String, gdk::ContentProvider)> {
        let area = self.area(pinned);
        let slot = child_index_at(area, x, y)?;
        let shown = match pinned {
            true => self.shown_pinned.borrow(),
            false => self.shown_favorites.borrow(),
        };
        let row = &shown.as_ref()?.rows.get(slot)?.1;
        let payload = Payload::Favorite(row.fav_index);
        Some((row.label.clone(), dnd::provider(payload, &[])))
    }

    fn prepare_history_drag(
        &self,
        x: f64,
        y: f64,
    ) -> Option<(String, gdk::ContentProvider)> {
        let slot = child_index_at(&self.history, x, y)?;
        let shown = self.shown_history.borrow();
        let row = shown.as_ref()?.0.get(slot).filter(|row| row.enabled)?;
        let payload = Payload::Query(row.query.clone());
        Some((row.query.clone(), dnd::provider(payload, &[])))
    }

    fn stop_edge_scroll(&self, pinned: bool) {
        if self.edge_target.get().is_some_and(|(p, _)| p == pinned) {
            self.edge_target.set(None);
        }
    }

    fn update_edge_scroll(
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

    fn finish_pending_rename(&self) {
        let Some(index) = self.renaming.take() else {
            return;
        };
        let entry = self.rename_entry.borrow_mut().take();
        if let Some(entry) = entry {
            let msg = Msg::LeftPane(LeftPaneMsg::RenameFavorite(
                index,
                entry.text().into(),
            ));
            self.ctx.tx.emit(msg);
        }
    }

    fn toggle_expanded(self: &Rc<Self>) {
        self.expanded.set(!self.expanded.get());
        self.renaming.set(None);
        self.rename_entry.take();
        self.pin_set_renaming.set(None);
        if !self.expanded.get() {
            self.cancel_home_edit();
        }
        self.render();
    }

    fn can_expand(&self, area: PaneArea) -> bool {
        if area != PaneArea::Pinned {
            return true;
        }
        self.snapshot
            .borrow()
            .as_ref()
            .is_some_and(|s| !s.pinned.is_empty())
    }

    fn toggle_focus(self: &Rc<Self>, area: PaneArea) {
        if self.focused.get() == Some(area) {
            self.focused.set(None);
            self.render();
            return;
        }
        if !self.can_expand(area) {
            return;
        }
        self.focused.set(Some(area));
        self.render();
    }

    fn append_pin_set_menu_to(&self, menu: &gtk::Box) {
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

    fn area_menu_for(&self, area: PaneArea) -> gtk::Box {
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

    fn append_area_menu_to(&self, menu: &gtk::Box, area: PaneArea) {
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

    fn connect_pin_set_wheel(self: &Rc<Self>) {
        let flags = gtk::EventControllerScrollFlags::VERTICAL;
        let wheeled = gtk::EventControllerScroll::new(flags);
        let weak = Rc::downgrade(self);
        wheeled.connect_scroll(move |_, _, dy| wheel_pin_set_weak(&weak, dy));
        self.pinned_header.button.add_controller(wheeled);
    }

    fn connect_pin_set_entry(self: &Rc<Self>) {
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

    fn active_pin_set_info(&self) -> Option<(usize, String, PinSetIcon)> {
        let borrowed = self.snapshot.borrow();
        let snap = borrowed.as_ref()?;
        let active = snap.pin_sets.get(snap.active_pin_set)?;
        Some((active.index, active.name.clone(), active.icon.clone()))
    }

    fn active_pin_set_symbol(&self) -> Option<String> {
        let borrowed = self.snapshot.borrow();
        let snap = borrowed.as_ref()?;
        snap.pin_sets.get(snap.active_pin_set)?.symbol.clone()
    }

    fn connect_pinned_header_drop(&self) {
        let hdr = &self.pinned_header.button;
        dnd::drop_target(hdr, &self.ctx.tx, || Zone::Pinned(None));
        let motion = gtk::DropControllerMotion::new();
        motion.connect_enter(|m, _, _| highlight(m, true));
        motion.connect_leave(|m| highlight(m, false));
        hdr.add_controller(motion);
    }

    fn watch_header(self: &Rc<Self>, hdr: &AreaHeader, area: PaneArea) {
        let weak = Rc::downgrade(self);
        hdr.button
            .connect_clicked(move |_| emit_focus_toggle(&weak, area));
        let weak = Rc::downgrade(self);
        let menu = move |_: &gtk::Widget| match weak.upgrade() {
            Some(inner) => inner.area_menu_for(area),
            None => menu_box(),
        };
        context_menu(&hdr.button, &self.ctx, menu);
    }

    fn connect_headers(self: &Rc<Self>) {
        self.watch_header(&self.pinned_header, PaneArea::Pinned);
        self.watch_header(&self.fav_header, PaneArea::Favorites);
        self.watch_header(&self.history_header, PaneArea::History);
        self.connect_pinned_header_drop();
        self.connect_pin_set_wheel();
        self.connect_pin_set_arrows();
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

    fn connect_pin_set_arrows(self: &Rc<Self>) {
        if let Some(prev) = &self.pinned_header.prev_arrow {
            self.watch_arrow(prev, -1);
        }
        if let Some(next) = &self.pinned_header.next_arrow {
            self.watch_arrow(next, 1);
        }
    }

    fn watch_middle(
        self: &Rc<Self>,
        widget: &impl IsA<gtk::Widget>,
        area: PaneArea,
    ) {
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_MIDDLE);
        let weak = Rc::downgrade(self);
        click.connect_released(move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            emit_focus_toggle(&weak, area);
        });
        widget.add_controller(click);
    }

    fn connect_middle_clicks(self: &Rc<Self>) {
        self.watch_middle(&self.pinned, PaneArea::Pinned);
        self.watch_middle(&self.favorites, PaneArea::Favorites);
        self.watch_middle(&self.history, PaneArea::History);
        self.watch_middle(&self.pinned_header.button, PaneArea::Pinned);
        self.watch_middle(&self.fav_header.button, PaneArea::Favorites);
        self.watch_middle(&self.history_header.button, PaneArea::History);
    }

    fn watch_area_menu(
        self: &Rc<Self>,
        widget: &impl IsA<gtk::Widget>,
        area: PaneArea,
    ) {
        let weak = Rc::downgrade(self);
        let menu = move |_: &gtk::Widget| match weak.upgrade() {
            Some(inner) => inner.area_menu_for(area),
            None => menu_box(),
        };
        context_menu(widget, &self.ctx, menu);
    }

    fn connect_area_menus(self: &Rc<Self>) {
        self.watch_area_menu(&self.pinned, PaneArea::Pinned);
        self.watch_area_menu(&self.favorites, PaneArea::Favorites);
        self.watch_area_menu(&self.history, PaneArea::History);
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

    fn active_drag_for(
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
            let corners = header_corners(area, focused, drag);
            sync_header_corner(hdr, corners);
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

    fn connect_drag(self: &Rc<Self>) {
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

    fn scroll_area(self: &Rc<Self>, pinned: bool, delta: isize) {
        self.finish_pending_rename();
        let offset = match pinned {
            true => &self.pinned_offset,
            false => &self.fav_offset,
        };
        offset.set(offset.get().saturating_add_signed(delta));
        self.render();
    }

    fn edge_scroll(self: &Rc<Self>, pinned: bool, delta: isize) {
        let now = Instant::now();
        let last = self.edge_scrolled.get();
        if last.is_some_and(|at| now.duration_since(at) < EDGE_REPEAT) {
            return;
        }
        self.edge_scrolled.set(Some(now));
        self.scroll_area(pinned, delta);
    }

    fn budget(&self) -> usize {
        let height = self.scroller.height();
        self.height.set(height);
        if height <= 0 {
            return FALLBACK_ROWS;
        }
        let fixed = fixed_chrome_height(self.show_headers.get());
        ((height - fixed).max(0) / ROW_HEIGHT) as usize
    }

    fn demand(&self, snapshot: &Snapshot, budget: usize) -> PaneDemand {
        let history = if snapshot.history_has_older {
            budget
        } else {
            snapshot.history_total.max(1)
        };
        PaneDemand {
            pinned: snapshot.pinned.len(),
            fav: snapshot.favorites.len(),
            history,
        }
    }

    fn current_alloc(&self, snapshot: &Snapshot) -> PaneAllocation {
        let empty_pin = snapshot.pinned.is_empty();
        if self.focused.get() == Some(PaneArea::Pinned) && empty_pin {
            self.focused.set(None);
        }
        let budget = self.budget();
        let demand = self.demand(snapshot, budget);
        allocate_for_focus(budget, demand, self.split.get(), self.focused.get())
    }

    fn visible_history_rows(&self) -> usize {
        let borrowed = self.snapshot.borrow();
        let Some(snapshot) = borrowed.as_ref() else {
            return 3;
        };
        self.current_alloc(snapshot).history_rows
    }

    fn step_history(&self, delta: isize) {
        let rows = self.visible_history_rows();
        self.ctx
            .tx
            .emit(Msg::LeftPane(LeftPaneMsg::ScrollHistory(delta, rows)));
    }

    fn wheel_history(&self, dy: f64) -> glib::Propagation {
        if dy == 0.0 {
            return glib::Propagation::Proceed;
        }
        let delta = if dy > 0.0 { 1 } else { -1 };
        self.step_history(delta);
        glib::Propagation::Stop
    }

    fn render(self: &Rc<Self>) {
        let Some(snapshot) = self.snapshot.borrow().clone() else {
            return;
        };
        let alloc = self.current_alloc(&snapshot);
        self.apply_reveal(&snapshot, &alloc);
        let pinned =
            visible(&self.pinned_offset, alloc.pinned_rows, &snapshot.pinned);
        let favorites =
            visible(&self.fav_offset, alloc.fav_rows, &snapshot.favorites);
        self.render_home(&snapshot.home);
        self.render_headers(&snapshot, alloc);
        self.render_area(true, pinned);
        self.render_area(false, favorites);
        self.render_history(&snapshot, &alloc);
        self.render_peaks(&snapshot, &alloc);
        let width = match self.expanded.get() {
            true => EXPANDED_WIDTH,
            false => COLLAPSED_WIDTH,
        };
        self.root.set_size_request(width, -1);
    }

    fn render_one_header(
        &self,
        hdr: &AreaHeader,
        area: PaneArea,
        title: &str,
        empty: bool,
        drag: Option<ActiveDrag>,
    ) {
        let show = self.show_headers.get();
        let focused = self.focused.get() == Some(area);
        let expanded = self.expanded.get();
        let corners = header_corners(area, self.focused.get(), drag);
        hdr.root.set_visible(show);
        hdr.button.set_visible(show);
        hdr.bottom_line.set_visible(show);
        hdr.label.set_visible(expanded);
        hdr.badge.set_visible(expanded && focused);
        sync_header_corner(hdr, corners);
        set_class(&hdr.button, HEADER_FOCUSED, focused);
        set_class(&hdr.button, HEADER_EMPTY, empty);
        let tip = header_tip(title, focused, empty);
        hdr.button.set_tooltip_text(Some(&tip));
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

    fn render_pinned_header(&self, snapshot: &Snapshot) {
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

    fn render_headers(&self, snapshot: &Snapshot, alloc: PaneAllocation) {
        let drag = self.active_drag_for(snapshot, alloc);
        self.render_pinned_header(snapshot);
        self.render_one_header(
            &self.fav_header,
            PaneArea::Favorites,
            "お気に入り",
            false,
            drag,
        );
        self.render_one_header(
            &self.history_header,
            PaneArea::History,
            "履歴",
            false,
            drag,
        );
    }

    fn apply_reveal(&self, snapshot: &Snapshot, alloc: &PaneAllocation) {
        let Some(index) = self.reveal.take() else {
            return;
        };
        let slot = |rows: &[FavoriteRow]| {
            rows.iter().position(|row| row.fav_index == index)
        };
        let pinned = slot(&snapshot.pinned);
        reveal_in(&self.pinned_offset, alloc.pinned_rows, pinned);
        let favorite = slot(&snapshot.favorites);
        reveal_in(&self.fav_offset, alloc.fav_rows, favorite);
    }
}

pub struct LeftPane {
    pub root: gtk::Box,
    inner: Rc<Inner>,
}

impl LeftPane {
    pub fn new(ctx: &Ctx) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("left-pane");
        root.set_hexpand(false);
        root.set_size_request(COLLAPSED_WIDTH, -1);
        let toggle = gtk::Button::with_label("☰");
        toggle.set_widget_name("left-pane-toggle");
        toggle.set_focus_on_click(false);
        toggle.add_css_class("flat");
        toggle.add_css_class("left-pane-toggle");
        toggle.set_size_request(-1, ROW_HEIGHT);
        toggle.set_tooltip_text(Some("左ペインの幅を切り替え"));
        let default_home = HomeRow {
            query: String::new(),
            current: String::new(),
            active: false,
            empty: true,
        };
        let home = HomeSection::build(default_home);
        let pinned_header = AreaHeader::new(
            "left-pane-header-pinned",
            DEFAULT_PIN_SET_ICON,
            DEFAULT_PIN_SET_NAME,
            true,
        );
        let pin_set_rename = PinSetRenameRow::new();
        let fav_header = AreaHeader::new(
            "left-pane-header-favorites",
            FAV_HEADER_ICON,
            "お気に入り",
            false,
        );
        let history_header = AreaHeader::new(
            "left-pane-header-history",
            HISTORY_HEADER_ICON,
            "履歴",
            false,
        );
        let top = Separator::new(BoundarySpec {
            name: "left-pane-sep-top",
            draggable: false,
            has_upper: false,
            has_lower: true,
            header: Some(&pinned_header),
            rename_row: Some(&pin_set_rename.root),
        });
        let middle = Separator::new(BoundarySpec {
            name: "left-pane-sep-middle",
            draggable: true,
            has_upper: true,
            has_lower: true,
            header: Some(&fav_header),
            rename_row: None,
        });
        let bottom = Separator::new(BoundarySpec {
            name: "left-pane-sep-bottom",
            draggable: true,
            has_upper: true,
            has_lower: true,
            header: Some(&history_header),
            rename_row: None,
        });
        let foot = Separator::new(BoundarySpec {
            name: "left-pane-sep-foot",
            draggable: false,
            has_upper: true,
            has_lower: false,
            header: None,
            rename_row: None,
        });
        let pinned = area("left-pane-pinned", DROP_STRIP);
        let favorites = area("left-pane-favorites", ROW_HEIGHT);
        let history = area("left-pane-history", ROW_HEIGHT);
        let history_ticks = Rc::new(RefCell::new(Vec::new()));
        let history_scale =
            history_scale_widget(&history, history_ticks.clone(), ROW_HEIGHT);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&top.root);
        content.append(&pinned);
        content.append(&middle.root);
        content.append(&favorites);
        content.append(&bottom.root);
        content.append(&history_with_scale(&history, &history_scale));
        content.append(&foot.root);
        let scroller = scrolled(&content, false);
        scroller.set_widget_name("left-pane-scroller");
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
        root.append(&toggle);
        root.append(&home.box_);
        root.append(&scroller);
        let inner = Inner {
            ctx: ctx.clone(),
            root: root.clone(),
            home,
            scroller,
            pinned_header,
            pin_set_rename,
            fav_header,
            history_header,
            pinned,
            favorites,
            history,
            history_scale,
            history_ticks,
            top,
            middle,
            bottom,
            foot,
            focused: Cell::new(None),
            split: Cell::new(PaneSplit::default()),
            show_headers: Cell::new(true),
            drag: Cell::new(None),
            requested_history: Cell::new(None),
            expanded: Cell::new(false),
            pinned_offset: Cell::new(0),
            fav_offset: Cell::new(0),
            reveal: Cell::new(None),
            flash: Cell::new(None),
            renaming: Cell::new(None),
            rename_entry: RefCell::default(),
            pin_set_renaming: Cell::new(None),
            shown_pin_set: Cell::new(0),
            height: Cell::new(0),
            edge_scrolled: Cell::new(None),
            edge_target: Cell::new(None),
            edge_timer: Cell::new(false),
            snapshot: RefCell::default(),
            shown_home: RefCell::default(),
            shown_pinned: RefCell::default(),
            shown_favorites: RefCell::default(),
            shown_history: RefCell::default(),
        };
        let inner = Rc::new(inner);
        inner.connect(&toggle);
        Self { root, inner }
    }

    pub fn reveal_favorite(&self, fav_index: usize) {
        self.inner.reveal.set(Some(fav_index));
    }

    pub fn flash_favorite(&self, fav_index: usize) {
        self.inner.flash.set(Some(fav_index));
        let weak = Rc::downgrade(&self.inner);
        let end = move || end_flash(&weak, fav_index);
        glib::timeout_add_local_once(FLASH, end);
    }

    pub fn begin_rename(&self, fav_index: usize) {
        if !self.inner.expanded.get() {
            return;
        }
        self.inner.pin_set_renaming.set(None);
        self.inner.renaming.set(Some(fav_index));
        self.inner.reveal.set(Some(fav_index));
        self.inner.render();
        let entry = self.inner.rename_entry.borrow().clone();
        if let Some(entry) = entry {
            entry.grab_focus();
        }
    }

    pub fn start_home_edit(&self) {
        self.inner.begin_home_edit();
    }

    pub fn begin_rename_pin_set(&self) {
        if !self.inner.expanded.get() || !self.inner.show_headers.get() {
            return;
        }
        let Some((index, name, icon)) = self.inner.active_pin_set_info() else {
            return;
        };
        self.inner.renaming.set(None);
        self.inner.rename_entry.take();
        self.inner.pin_set_renaming.set(Some(index));
        set_header_icon(
            &self.inner.pin_set_rename.icon_slot,
            &self.inner.pin_set_rename.shown_icon,
            &icon,
        );
        self.inner.pin_set_rename.entry.set_text(&name);
        self.inner.render();
        self.inner.pin_set_rename.entry.grab_focus();
    }

    pub fn open_icon_picker(&self, fav_index: usize) {
        self.reveal_favorite(fav_index);
        self.inner.render();
        let anchor = self
            .inner
            .row_widget(fav_index)
            .unwrap_or_else(|| self.inner.root.clone().upcast());
        let query = self.inner.query_of(fav_index);
        let symbol = self.inner.symbol_of(fav_index);
        open_icon_picker(&self.inner.ctx, &anchor, &query, symbol.as_deref());
    }

    pub fn open_pin_set_icon_picker(&self) {
        self.inner.render();
        let Some((index, _, _)) = self.inner.active_pin_set_info() else {
            return;
        };
        let symbol = self.inner.active_pin_set_symbol();
        let anchor: gtk::Widget = match self.inner.show_headers.get() {
            true => self.inner.pinned_header.button.clone().upcast(),
            false => self.inner.pinned.clone().upcast(),
        };
        let target = IconTarget::PinSet(index);
        let ctx = &self.inner.ctx;
        open_icon_picker_for(ctx, &anchor, &target, symbol.as_deref());
    }

    pub fn reset_pinned_scroll(&self) {
        self.inner.pinned_offset.set(0);
        self.inner.pin_set_renaming.set(None);
    }

    pub fn open_history_icon_picker(&self, query: &str) {
        self.inner.render();
        let anchor = self
            .inner
            .history_row_widget(query)
            .unwrap_or_else(|| self.inner.root.clone().upcast());
        let symbol = self.inner.history_symbol_of(query);
        open_icon_picker(&self.inner.ctx, &anchor, query, symbol.as_deref());
    }

    pub fn toggle_focus(&self, area: PaneArea) {
        self.inner.toggle_focus(area);
    }

    pub fn set_split(&self, split: PaneSplit) {
        self.inner.split.set(split);
        self.inner.focused.set(None);
        self.inner.render();
    }

    pub fn set_show_headers(&self, show: bool) {
        self.inner.show_headers.set(show);
        if !show {
            self.inner.pin_set_renaming.set(None);
        }
        self.inner.render();
    }

    pub fn show(&self, store: &FavoritesStore, query: &QueryBar) {
        let theme = gtk::IconTheme::for_display(&self.root.display());
        let has_icon = |name: &str| theme.has_icon(name);
        let snapshot = snapshot(store, query, &has_icon);
        let active = snapshot.active_pin_set;
        if self.inner.shown_pin_set.replace(active) != active {
            self.inner.pinned_offset.set(0);
            self.inner.pin_set_renaming.set(None);
        }
        self.inner.snapshot.replace(Some(snapshot));
        self.inner.render();
    }
}
