use std::cell::RefCell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

pub const SCALE_WIDTH: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryTick {
    Medium,
    Minor,
}

impl HistoryTick {
    pub fn css_class(self) -> &'static str {
        match self {
            Self::Medium => "history-tick-medium",
            Self::Minor => "history-tick-minor",
        }
    }
}

pub fn history_tick(age: usize, enabled: bool) -> Option<HistoryTick> {
    if !enabled {
        return None;
    }
    match age % 4 {
        0 => Some(HistoryTick::Medium),
        2 => Some(HistoryTick::Minor),
        _ => None,
    }
}

fn shape_opacity(tick: HistoryTick) -> f64 {
    match tick {
        HistoryTick::Medium => 0.75,
        HistoryTick::Minor => 0.45,
    }
}

fn set_tick_color(cr: &gtk::cairo::Context, fg: gdk::RGBA, opacity: f64) {
    cr.set_source_rgba(
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        f64::from(fg.alpha()) * opacity,
    );
}

fn fill_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    cr.rectangle(x, y, w, h);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.fill();
}

pub(crate) fn paint_history_tick(
    cr: &gtk::cairo::Context,
    cy: f64,
    fg: gdk::RGBA,
    tick: HistoryTick,
) {
    let cy = cy.floor();
    set_tick_color(cr, fg, shape_opacity(tick));
    match tick {
        HistoryTick::Medium => fill_rect(cr, 1.0, cy - 1.0, 5.0, 2.0),
        HistoryTick::Minor => fill_rect(cr, 1.0, cy, 3.0, 1.0),
    }
}

fn row_center_y(
    history: &gtk::Box,
    child: Option<&gtk::Widget>,
    index: usize,
    row_height: i32,
) -> f64 {
    let fallback = (index as f64 + 0.5) * f64::from(row_height);
    let Some(row) = child else {
        return fallback;
    };
    let Some(bounds) = row.compute_bounds(history) else {
        return fallback;
    };
    f64::from(bounds.y()) + f64::from(bounds.height()) / 2.0
}

fn draw_scale(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    history: Option<gtk::Box>,
    ticks: &[Option<HistoryTick>],
    row_height: i32,
) {
    let Some(history) = history else {
        return;
    };
    let fg = area.color();
    let mut child = history.first_child();
    for (index, maybe) in ticks.iter().enumerate() {
        let row = child;
        child = row.as_ref().and_then(WidgetExt::next_sibling);
        let Some(tick) = maybe else {
            continue;
        };
        let cy = row_center_y(&history, row.as_ref(), index, row_height);
        paint_history_tick(cr, cy, fg, *tick);
    }
}

pub fn history_scale_widget(
    history: &gtk::Box,
    ticks: Rc<RefCell<Vec<Option<HistoryTick>>>>,
    row_height: i32,
) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_widget_name("left-pane-history-scale");
    area.add_css_class("left-pane-history-scale");
    area.set_content_width(SCALE_WIDTH);
    area.set_halign(gtk::Align::Start);
    area.set_valign(gtk::Align::Fill);
    area.set_can_target(false);
    let weak = history.downgrade();
    area.set_draw_func(move |area, cr, _, _| {
        let ticks = ticks.borrow();
        draw_scale(area, cr, weak.upgrade(), &ticks, row_height);
    });
    area
}

#[cfg(test)]
mod tests {
    use relm4::gtk::{cairo, gdk};

    use super::{history_tick, paint_history_tick, HistoryTick, SCALE_WIDTH};

    const HEIGHT: i32 = 32;
    const CY: f64 = 16.0;

    fn render_tick(fg: gdk::RGBA, tick: HistoryTick) -> Vec<u8> {
        let mut surface = cairo::ImageSurface::create(
            cairo::Format::ARgb32,
            SCALE_WIDTH,
            HEIGHT,
        )
        .unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        paint_history_tick(&cr, CY, fg, tick);
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    fn pixel_argb(data: &[u8], x: usize, y: usize) -> (u8, u8, u8, u8) {
        let off = (y * SCALE_WIDTH as usize + x) * 4;
        let val = u32::from_ne_bytes([
            data[off],
            data[off + 1],
            data[off + 2],
            data[off + 3],
        ]);
        (
            (val >> 24) as u8,
            (val >> 16) as u8,
            (val >> 8) as u8,
            val as u8,
        )
    }

    fn row_alpha(data: &[u8], y: usize) -> u32 {
        (0..SCALE_WIDTH as usize)
            .map(|x| u32::from(pixel_argb(data, x, y).0))
            .sum()
    }

    fn total_alpha(data: &[u8]) -> u32 {
        (0..HEIGHT as usize).map(|y| row_alpha(data, y)).sum()
    }

    fn center_pixel(data: &[u8]) -> (u8, u8, u8, u8) {
        pixel_argb(data, 3, CY as usize)
    }

    #[test]
    fn history_tick_follows_scale_rules_and_priorities() {
        assert_eq!(history_tick(0, false), None);
        assert_eq!(history_tick(2, false), None);
        assert_eq!(history_tick(4, false), None);

        let cycle: Vec<_> =
            (0..=8).map(|age| history_tick(age, true)).collect();
        assert_eq!(
            cycle,
            [
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
            ]
        );
        assert_eq!(HistoryTick::Medium.css_class(), "history-tick-medium");
        assert_eq!(HistoryTick::Minor.css_class(), "history-tick-minor");
    }

    #[test]
    fn paint_history_tick_draws_distinct_shapes_in_foreground_color() {
        let fg_blue = gdk::RGBA::new(0.1, 0.3, 0.9, 1.0);
        let fg_red = gdk::RGBA::new(0.9, 0.3, 0.1, 1.0);

        let medium = render_tick(fg_blue, HistoryTick::Medium);
        let minor = render_tick(fg_blue, HistoryTick::Minor);

        assert_eq!(pixel_argb(&medium, 0, 0), (0, 0, 0, 0));
        assert_eq!(pixel_argb(&medium, 7, CY as usize), (0, 0, 0, 0));
        assert!(row_alpha(&medium, 15) > 0 && row_alpha(&medium, 16) > 0);
        assert_eq!(row_alpha(&minor, 15), 0);
        assert!(row_alpha(&minor, 16) > 0);
        assert!(total_alpha(&medium) > total_alpha(&minor));

        let c_blue = center_pixel(&medium);
        let c_red = center_pixel(&render_tick(fg_red, HistoryTick::Medium));
        assert!(c_blue.3 > c_blue.1 && c_red.1 > c_red.3);
        assert_ne!(c_blue, c_red);
    }
}
