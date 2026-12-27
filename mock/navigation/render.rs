use std::rc::Rc;

use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::chrome::{fixed_chrome_height, AreaHeader};
use super::layout::{allocate_for_focus, PaneAllocation, PaneArea, PaneDemand};
use super::view_model::{
    FavoriteRow, Snapshot, COLLAPSED_WIDTH, EXPANDED_WIDTH, FALLBACK_ROWS,
    HEADER_EMPTY, HEADER_FOCUSED,
};
use super::{
    header_corners, header_tip, reveal_in, sync_header_corner, visible,
    ActiveDrag, Inner, ROW_HEIGHT,
};
use crate::app::{LeftPaneMsg, Msg};
use crate::kit::set_class;

impl Inner {
    pub(super) fn budget(&self) -> usize {
        let height = self.scroller.height();
        self.height.set(height);
        if height <= 0 {
            return FALLBACK_ROWS;
        }
        let fixed = fixed_chrome_height(self.show_headers.get());
        ((height - fixed).max(0) / ROW_HEIGHT) as usize
    }

    pub(super) fn demand(
        &self,
        snapshot: &Snapshot,
        budget: usize,
    ) -> PaneDemand {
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

    pub(super) fn current_alloc(&self, snapshot: &Snapshot) -> PaneAllocation {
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

    pub(super) fn step_history(&self, delta: isize) {
        let rows = self.visible_history_rows();
        self.shell
            .tx
            .emit(Msg::LeftPane(LeftPaneMsg::ScrollHistory(delta, rows)));
    }

    pub(super) fn wheel_history(&self, dy: f64) -> glib::Propagation {
        if dy == 0.0 {
            return glib::Propagation::Proceed;
        }
        let delta = if dy > 0.0 { 1 } else { -1 };
        self.step_history(delta);
        glib::Propagation::Stop
    }

    pub(super) fn render(self: &Rc<Self>) {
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
        let (width, icon, tip) = match self.expanded.get() {
            true => (
                EXPANDED_WIDTH,
                "go-previous-symbolic",
                "左ペインを折りたたむ",
            ),
            false => (COLLAPSED_WIDTH, "go-next-symbolic", "左ペインを広げる"),
        };
        self.toggle.set_icon_name(icon);
        self.toggle.set_tooltip_text(Some(tip));
        self.root.set_size_request(width, -1);
    }

    pub(super) fn render_one_header(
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
