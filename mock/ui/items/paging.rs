use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::cards::{refresh_bound_cards, refresh_bound_name_rows};
use super::columns::{refresh_bound_column_cells, sync_list_column_widths};
use super::shared::Shared;
use super::view_menu::ViewMenu;
use crate::app::Msg;
use crate::model::view_prefs::{compute_grid_layout, step_view_and_size};

pub(in crate::ui::items) fn step_page_check_wait(wait: u8) -> (u8, bool) {
    match wait {
        0 => (0, false),
        1 => (0, true),
        n => (n - 1, false),
    }
}

pub(in crate::ui::items) fn should_handle_scroller_page(
    is_list: bool,
    active_list_view: bool,
) -> bool {
    is_list == active_list_view
}

pub(in crate::ui::items) fn should_page_near_end(
    can_page: bool,
    value: f64,
    page: f64,
    upper: f64,
) -> bool {
    let remaining = upper - value - page;
    can_page && page > 0.0 && remaining <= page
}

fn page_near_end(
    scroller: &gtk::ScrolledWindow,
    is_list: bool,
    shared: &Rc<Shared>,
) {
    let weak = Rc::downgrade(shared);
    let check = move |adjustment: &gtk::Adjustment| {
        let Some(sh) = weak.upgrade() else {
            return;
        };
        if !should_handle_scroller_page(is_list, sh.list_view.get()) {
            return;
        }
        sh.try_emit_next_page(adjustment);
    };
    scroller.vadjustment().connect_value_changed(check.clone());
    scroller.vadjustment().connect_changed(check);
}

pub(in crate::ui::items) fn list_page(
    view: &impl IsA<gtk::Widget>,
    is_list: bool,
    shared: &Rc<Shared>,
) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_child(Some(view));
    page_near_end(&scroller, is_list, shared);
    scroller
}

pub(in crate::ui::items) fn apply_grid_layout(
    grid: &gtk::GridView,
    shared: &Shared,
) {
    let (pw, ph) = shared.pane_size.get();
    let layout = compute_grid_layout(shared.grid_size.get(), pw, ph);
    grid.set_min_columns(layout.min_columns);
    grid.set_max_columns(layout.max_columns);
}

pub(in crate::ui::items) fn wire_scroller_events(
    scroller: &gtk::ScrolledWindow,
    is_list: bool,
    shared: &Rc<Shared>,
) {
    let (sh, sc) = (Rc::downgrade(shared), scroller.downgrade());
    scroller.vadjustment().connect_value_changed(move |_| {
        let (Some(sh), Some(sc)) = (sh.upgrade(), sc.upgrade()) else {
            return;
        };
        if sh.list_view.get() != is_list {
            return;
        }
        sh.thumbs.update_visible_range(&sc);
    });
}

fn wheel_zoom_delta(dy: f64) -> i32 {
    if dy < 0.0 {
        1
    } else if dy > 0.0 {
        -1
    } else {
        0
    }
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ui::items) fn step_card_size_by_wheel(
    shared: &Shared,
    stack: &gtk::Stack,
    grid: &gtk::GridView,
    column: &gtk::ColumnView,
    grid_scroller: &gtk::ScrolledWindow,
    column_scroller: &gtk::ScrolledWindow,
    column_page: &gtk::Overlay,
    view_menu: &ViewMenu,
    delta: i32,
) -> bool {
    let prev_list = shared.list_view.get();
    let Some((next_list, next_size)) = step_view_and_size(
        prev_list,
        shared.grid_size.get(),
        shared.list_size.get(),
        delta,
    ) else {
        return false;
    };
    let mode_changed = next_list != prev_list;
    shared.list_view.set(next_list);
    if next_list {
        shared.list_size.set(next_size);
    } else {
        shared.grid_size.set(next_size);
        apply_grid_layout(grid, shared);
    }
    if mode_changed {
        let scroller = if next_list {
            column_scroller
        } else {
            grid_scroller
        };
        *shared.active_scroller.borrow_mut() = Some(scroller.downgrade());
        if next_list {
            stack.set_visible_child(column_page);
        } else {
            stack.set_visible_child(grid_scroller);
        }
        shared.ctx.tx.emit(Msg::ToggleView);
    }
    shared.thumbs.reset_generation();
    if next_list {
        refresh_bound_name_rows(shared);
        refresh_bound_column_cells(shared);
        sync_list_column_widths(column, shared);
        shared.ctx.tx.emit(Msg::SetListCardSize(next_size));
    } else {
        refresh_bound_cards(shared);
        shared.ctx.tx.emit(Msg::SetGridCardSize(next_size));
    }
    view_menu.sync(
        next_list,
        shared.grid_size.get(),
        shared.list_size.get(),
        &shared.list_columns.borrow(),
        shared.thumb_text_font_size.get(),
    );
    shared.schedule_visible_sync();
    shared.schedule_page_check();
    true
}

#[allow(clippy::too_many_arguments)]
pub(in crate::ui::items) fn wire_ctrl_wheel_zoom(
    stack: &gtk::Stack,
    shared: &Rc<Shared>,
    grid: &gtk::GridView,
    column: &gtk::ColumnView,
    grid_scroller: &gtk::ScrolledWindow,
    column_scroller: &gtk::ScrolledWindow,
    column_page: &gtk::Overlay,
    view_menu: &Rc<ViewMenu>,
) {
    let scroll = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL,
    );
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (st, sh, g, col, gs, cs, cp, vm) = (
        stack.downgrade(),
        Rc::downgrade(shared),
        grid.downgrade(),
        column.downgrade(),
        grid_scroller.downgrade(),
        column_scroller.downgrade(),
        column_page.downgrade(),
        Rc::downgrade(view_menu),
    );
    scroll.connect_scroll(move |ec, _, dy| {
        if !ec
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }
        let (
            Some(st),
            Some(sh),
            Some(g),
            Some(col),
            Some(gs),
            Some(cs),
            Some(cp),
            Some(vm),
        ) = (
            st.upgrade(),
            sh.upgrade(),
            g.upgrade(),
            col.upgrade(),
            gs.upgrade(),
            cs.upgrade(),
            cp.upgrade(),
            vm.upgrade(),
        )
        else {
            return glib::Propagation::Proceed;
        };
        step_card_size_by_wheel(
            &sh,
            &st,
            &g,
            &col,
            &gs,
            &cs,
            &cp,
            &vm,
            wheel_zoom_delta(dy),
        );
        glib::Propagation::Stop
    });
    stack.add_controller(scroll);
}

pub(in crate::ui::items) fn watch_pane_resize(
    overlay: &gtk::Overlay,
    grid: &gtk::GridView,
    column: &gtk::ColumnView,
    shared: &Rc<Shared>,
) {
    let (ov_w, g_w, col_w, sh_w) = (
        overlay.downgrade(),
        grid.downgrade(),
        column.downgrade(),
        Rc::downgrade(shared),
    );
    overlay.add_tick_callback(move |_, _| {
        let (Some(ov), Some(grid), Some(col), Some(sh)) = (
            ov_w.upgrade(),
            g_w.upgrade(),
            col_w.upgrade(),
            sh_w.upgrade(),
        ) else {
            return glib::ControlFlow::Break;
        };
        let (w, h) = (ov.width(), ov.height());
        if w <= 0 || h <= 0 || (w, h) == sh.pane_size.get() {
            sh.tick_page_check();
            return glib::ControlFlow::Continue;
        }
        sh.pane_size.set((w, h));
        apply_grid_layout(&grid, &sh);
        let in_list = sh.list_view.get();
        let thumb_active = if in_list {
            sh.list_size.get().clamp_for_list().is_thumbnail()
        } else {
            sh.grid_size.get().is_thumbnail()
        };
        if thumb_active {
            sh.thumbs.reset_generation();
            if in_list {
                refresh_bound_name_rows(&sh);
                refresh_bound_column_cells(&sh);
                sync_list_column_widths(&col, &sh);
            } else {
                refresh_bound_cards(&sh);
            }
            sh.schedule_visible_sync();
        }
        sh.schedule_page_check();
        glib::ControlFlow::Continue
    });
}
