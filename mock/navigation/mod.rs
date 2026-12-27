mod areas;
mod build;
mod chrome;
pub mod favorites;
pub mod history;
mod home;
pub mod layout;
mod menus;
mod pin_sets;
mod render;
#[cfg(test)]
mod tests;
mod view_model;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Instant;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

pub(in crate::navigation) use areas::highlight;
use areas::DragState;
use areas::{child_index_at, end_flash};
#[cfg(test)]
use chrome::{fixed_chrome_height, paint_header_band, peak_bounds};
pub(crate) use chrome::{
    header_corners, ActiveDrag, HeaderCornerColor, HeaderCorners,
};
use chrome::{set_header_icon, AreaHeader, PinSetRenameRow, Separator};
use home::HomeSection;
#[cfg(test)]
pub use menus::{area_menu, pin_set_menu};
use menus::{context_menu, menu_box};
#[cfg(test)]
pub use menus::{favorite_menu, history_menu, home_menu};
#[cfg(test)]
use view_model::history_rows;
#[cfg(test)]
pub use view_model::HistoryRow;
#[cfg(test)]
pub use view_model::PinSetSummary;
#[cfg(not(test))]
use view_model::FLASH;
#[cfg(test)]
pub(crate) use view_model::FLASH;
use view_model::{
    snapshot, AreaKey, HistoryKey, Snapshot, HEADER_DRAG_DOWN, HEADER_DRAG_UP,
};
pub use view_model::{FavoriteRow, HomeRow, ROW_HEIGHT};

use self::favorites::FavoritesStore;
use self::layout::{clamp_scroll, reveal_offset, PaneArea, PaneSplit};
use crate::app::{LeftPaneMsg, Msg};
use crate::domain::QueryCompleter;
use crate::kit::dnd::{self, Payload, Zone};
use crate::kit::history_scale::HistoryTick;
use crate::kit::icon_picker::{
    open_icon_picker, open_icon_picker_for, IconTarget,
};
use crate::kit::{set_class, UiShell};
use crate::query_bar::QueryBar;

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

fn edge_delta(motion: &gtk::DropControllerMotion, y: f64) -> Option<isize> {
    let height = f64::from(motion.widget()?.height());
    let edge = f64::from(ROW_HEIGHT) / 2.0;
    match (y < edge, y > height - edge) {
        (true, _) => Some(-1),
        (_, true) => Some(1),
        _ => None,
    }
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

struct Inner {
    pub(in crate::navigation) shell: UiShell,
    pub(in crate::navigation) completer: Rc<dyn QueryCompleter>,
    root: gtk::Box,
    pub(in crate::navigation) toggle: gtk::Button,
    pub(in crate::navigation) home: HomeSection,
    scroller: gtk::ScrolledWindow,
    pinned_header: AreaHeader,
    pin_set_rename: PinSetRenameRow,
    fav_header: AreaHeader,
    history_header: AreaHeader,
    pub(in crate::navigation) pinned: gtk::Box,
    pub(in crate::navigation) favorites: gtk::Box,
    pub(in crate::navigation) history: gtk::Box,
    pub(in crate::navigation) history_scale: gtk::DrawingArea,
    pub(in crate::navigation) history_ticks:
        Rc<RefCell<Vec<Option<HistoryTick>>>>,
    pub(in crate::navigation) top: Separator,
    pub(in crate::navigation) middle: Separator,
    pub(in crate::navigation) bottom: Separator,
    pub(in crate::navigation) foot: Separator,
    focused: Cell<Option<PaneArea>>,
    split: Cell<PaneSplit>,
    show_headers: Cell<bool>,
    drag: Cell<Option<DragState>>,
    pub(in crate::navigation) requested_history: Cell<Option<(usize, usize)>>,
    pub(in crate::navigation) expanded: Cell<bool>,
    pub(in crate::navigation) pinned_offset: Cell<usize>,
    pub(in crate::navigation) fav_offset: Cell<usize>,
    reveal: Cell<Option<usize>>,
    pub(in crate::navigation) flash: Cell<Option<usize>>,
    pub(in crate::navigation) renaming: Cell<Option<usize>>,
    pub(in crate::navigation) rename_entry: RefCell<Option<gtk::Entry>>,
    pin_set_renaming: Cell<Option<usize>>,
    shown_pin_set: Cell<usize>,
    height: Cell<i32>,
    edge_scrolled: Cell<Option<Instant>>,
    edge_target: Cell<Option<(bool, isize)>>,
    edge_timer: Cell<bool>,
    pub(in crate::navigation) snapshot: RefCell<Option<Snapshot>>,
    pub(in crate::navigation) shown_home: RefCell<Option<(HomeRow, bool)>>,
    pub(in crate::navigation) shown_pinned: RefCell<Option<AreaKey>>,
    pub(in crate::navigation) shown_favorites: RefCell<Option<AreaKey>>,
    pub(in crate::navigation) shown_history: RefCell<Option<HistoryKey>>,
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
        dnd::drop_target(area, &self.shell.tx, move || zone.clone());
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
            self.shell.tx.emit(msg);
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

    fn connect_headers(self: &Rc<Self>) {
        self.watch_header(&self.pinned_header, PaneArea::Pinned);
        self.watch_header(&self.fav_header, PaneArea::Favorites);
        self.watch_header(&self.history_header, PaneArea::History);
        self.connect_pinned_header_drop();
        self.connect_pin_set_wheel();
        self.connect_pin_set_arrows();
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
        let menu = move || match weak.upgrade() {
            Some(inner) => inner.area_menu_for(area),
            None => menu_box(),
        };
        context_menu(widget, &self.shell, menu);
    }

    fn connect_area_menus(self: &Rc<Self>) {
        self.watch_area_menu(&self.pinned, PaneArea::Pinned);
        self.watch_area_menu(&self.favorites, PaneArea::Favorites);
        self.watch_area_menu(&self.history, PaneArea::History);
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
}

pub struct LeftPane {
    pub root: gtk::Box,
    inner: Rc<Inner>,
}

impl LeftPane {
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
        open_icon_picker(&self.inner.shell, &anchor, &query, symbol.as_deref());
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
        let shell = &self.inner.shell;
        open_icon_picker_for(shell, &anchor, &target, symbol.as_deref());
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
        open_icon_picker(&self.inner.shell, &anchor, query, symbol.as_deref());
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
