use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use super::MenuState;
use crate::model::view_prefs::CardSize;

#[cfg(test)]
pub fn slider_long_mark_index() -> usize {
    CardSize::IconLarge.slider_index()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::items) enum MiniIndicatorShape {
    Circle,
    DownTriangle,
}

pub(in crate::ui::items) fn mini_indicator_shape(
    list_view: bool,
) -> MiniIndicatorShape {
    if list_view {
        MiniIndicatorShape::DownTriangle
    } else {
        MiniIndicatorShape::Circle
    }
}

pub(in crate::ui::items) fn mini_tick_height(is_long: bool) -> f64 {
    if is_long {
        4.0
    } else {
        2.5
    }
}

pub(in crate::ui::items) fn mini_indicator_center_y() -> f64 {
    2.2
}

pub(in crate::ui::items) fn badge_anchor_ratio(list_view: bool) -> f64 {
    if list_view {
        4.0 / 7.0
    } else {
        4.5 / 8.0
    }
}

pub(in crate::ui::items) fn compute_badge_x(
    ov_width: i32,
    badge_width: i32,
    ratio: f64,
) -> i32 {
    let track_start = 10.0;
    let track_span = (f64::from(ov_width) - 20.0).max(1.0);
    let center_x = track_start + track_span * ratio;
    let raw_x = (center_x - f64::from(badge_width) * 0.5).round() as i32;
    let max_x = (ov_width - badge_width).max(0);
    raw_x.clamp(0, max_x)
}

pub(in crate::ui::items) fn mini_slider_right_reserve(
    show_thumb_font: bool,
) -> i32 {
    let base = 52;
    if show_thumb_font {
        base + 76
    } else {
        base
    }
}

pub(in crate::ui::items) fn chevron_is_hovered(
    collapsed: bool,
    btn_prelight: bool,
    bar_hovered: bool,
) -> bool {
    btn_prelight || (collapsed && bar_hovered)
}

fn stroke_chevron_path(
    cr: &gtk::cairo::Context,
    width: i32,
    height: i32,
    collapsed: bool,
) {
    let w = f64::from(width);
    let h = f64::from(height);
    let pad_y = if collapsed { 1.4 } else { 2.0 };
    let (x0, x_mid, x1) = (4.0, w * 0.5, (w - 4.0).max(4.0));
    let (y_start, y_tip) = if collapsed {
        (pad_y, (h - pad_y).max(pad_y))
    } else {
        ((h - pad_y).max(pad_y), pad_y)
    };
    cr.move_to(x0, y_start);
    cr.line_to(x_mid, y_tip);
    cr.line_to(x1, y_start);
}

fn draw_toggle_chevron(
    cr: &gtk::cairo::Context,
    fg: gdk::RGBA,
    width: i32,
    height: i32,
    collapsed: bool,
    hovered: bool,
) {
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    if hovered {
        for (alpha, line_w) in [(0.22, 4.2), (0.42, 2.8), (0.98, 1.7)] {
            cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
            cr.set_line_width(line_w);
            stroke_chevron_path(cr, width, height, collapsed);
            // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
            let _ = cr.stroke();
        }
        return;
    }
    cr.set_source_rgba(
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        0.72 * f64::from(fg.alpha()),
    );
    cr.set_line_width(1.8);
    stroke_chevron_path(cr, width, height, collapsed);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.stroke();
}

pub(super) fn build_chevron_widget(
    toggle_btn: &gtk::Button,
    state: &Rc<MenuState>,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_widget_name("items-view-menu-chevron");
    area.set_content_width(32);
    area.set_content_height(10);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    let btn_weak = toggle_btn.downgrade();
    let st = state.clone();
    area.set_draw_func(move |area, cr, w, h| {
        let btn_prelight = btn_weak.upgrade().is_some_and(|b| {
            b.state_flags().contains(gtk::StateFlags::PRELIGHT)
        });
        let hovered = chevron_is_hovered(
            st.collapsed.get(),
            btn_prelight,
            st.bar_hovered.get(),
        );
        draw_toggle_chevron(
            cr,
            area.color(),
            w,
            h,
            st.collapsed.get(),
            hovered,
        );
    });
    let area_weak = area.downgrade();
    toggle_btn.connect_state_flags_changed(move |_, _| {
        if let Some(a) = area_weak.upgrade() {
            a.queue_draw();
        }
    });
    area
}

#[allow(clippy::too_many_arguments)]
fn draw_mini_slider(
    cr: &gtk::cairo::Context,
    fg: gdk::RGBA,
    width: i32,
    height: i32,
    steps: usize,
    active_idx: usize,
    long_idx: usize,
    list_view: bool,
) {
    let start = 10.0;
    let span = (f64::from(width) - 20.0).max(1.0);
    let y_bot = f64::from(height);
    let (r, g, b, base_a) = (
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        f64::from(fg.alpha()),
    );
    cr.set_line_width(1.0);
    for idx in 0..=steps {
        let frac = if steps == 0 {
            0.0
        } else {
            idx as f64 / steps as f64
        };
        let x = (start + span * frac).round() + 0.5;
        let tick_h = mini_tick_height(idx == long_idx);
        let alpha = if idx == long_idx { 0.36 } else { 0.22 } * base_a;
        cr.set_source_rgba(r, g, b, alpha);
        cr.move_to(x, y_bot);
        cr.line_to(x, (y_bot - tick_h).max(0.0));
        // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
        let _ = cr.stroke();
    }
    let active_frac = if steps == 0 {
        0.0
    } else {
        active_idx.min(steps) as f64 / steps as f64
    };
    let dot_x = start + span * active_frac;
    cr.set_source_rgba(r, g, b, 0.62 * base_a);
    match mini_indicator_shape(list_view) {
        MiniIndicatorShape::Circle => {
            let dot_y = mini_indicator_center_y();
            cr.arc(dot_x, dot_y, 1.9, 0.0, std::f64::consts::TAU);
        }
        MiniIndicatorShape::DownTriangle => {
            cr.move_to(dot_x - 2.3, 0.5);
            cr.line_to(dot_x + 2.3, 0.5);
            cr.line_to(dot_x, 4.3);
            cr.close_path();
        }
    }
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.fill();
}

pub(super) fn build_mini_slider_widget(
    state: &Rc<MenuState>,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_widget_name("items-view-menu-mini-slider");
    area.set_hexpand(true);
    area.set_valign(gtk::Align::End);
    area.set_content_height(7);
    area.set_can_target(false);
    area.set_visible(false);
    area.set_margin_end(mini_slider_right_reserve(false));
    let st = state.clone();
    area.set_draw_func(move |area, cr, w, h| {
        let list_view = st.list_view.get();
        let steps = if list_view {
            CardSize::LIST_ALL.len() - 1
        } else {
            CardSize::GRID_ALL.len() - 1
        };
        let active = if list_view {
            st.list_size.get().slider_index()
        } else {
            st.grid_size.get().slider_index()
        };
        let long_idx = CardSize::IconLarge.slider_index();
        draw_mini_slider(
            cr,
            area.color(),
            w,
            h,
            steps,
            active,
            long_idx,
            list_view,
        );
    });
    area
}
