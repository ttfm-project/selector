use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use crate::model::identicon::{Identicon, GRID};

pub const IDENTICON_SIZE: i32 = 20;

fn draw_cells(
    cr: &gtk::cairo::Context,
    origin: (f64, f64),
    cell: f64,
    fg: gdk::RGBA,
    icon: Identicon,
) {
    cr.set_source_rgba(
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        f64::from(fg.alpha()),
    );
    for (row, line) in icon.cells.iter().enumerate() {
        for (col, _) in line.iter().enumerate().filter(|(_, on)| **on) {
            let x = origin.0 + col as f64 * cell;
            let y = origin.1 + row as f64 * cell;
            cr.rectangle(x, y, cell, cell);
        }
    }
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.fill();
}

pub(crate) fn paint_identicon(
    cr: &gtk::cairo::Context,
    size: (i32, i32),
    fg: gdk::RGBA,
    icon: Identicon,
) {
    let side = f64::from(size.0.min(size.1));
    let cell = side / GRID as f64;
    let ox = (f64::from(size.0) - side) / 2.0;
    let oy = (f64::from(size.1) - side) / 2.0;
    draw_cells(cr, (ox, oy), cell, fg, icon);
}

fn draw_fav_corner(cr: &gtk::cairo::Context, width: i32, height: i32) {
    let (w, h) = (f64::from(width), f64::from(height));
    let leg = 8.0_f64.min(w.min(h));
    cr.move_to(w, h);
    cr.line_to(w - leg, h);
    cr.line_to(w, h - leg);
    cr.close_path();
    cr.set_source_rgb(0.961, 0.761, 0.067);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.fill();
    cr.move_to(w - leg, h);
    cr.line_to(w, h - leg);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.45);
    cr.set_line_width(1.0);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.stroke();
}

pub fn identicon_widget(icon: Identicon, size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.add_css_class("identicon");
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.set_draw_func(move |area, cr, w, h| {
        paint_identicon(cr, (w, h), area.color(), icon)
    });
    area
}

pub fn fav_corner_badge(size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.add_css_class("left-pane-fav-corner");
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_can_target(false);
    area.set_draw_func(move |_, cr, w, h| draw_fav_corner(cr, w, h));
    area
}

#[cfg(test)]
mod tests {
    use relm4::gtk::{cairo, gdk};

    use super::{paint_identicon, IDENTICON_SIZE};
    use crate::model::identicon::{Identicon, GRID};

    fn render_pixels(fg: gdk::RGBA, icon: Identicon) -> Vec<u8> {
        let mut surface = cairo::ImageSurface::create(
            cairo::Format::ARgb32,
            IDENTICON_SIZE,
            IDENTICON_SIZE,
        )
        .unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        paint_identicon(&cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg, icon);
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    fn cell_argb(data: &[u8], row: usize, col: usize) -> (u8, u8, u8, u8) {
        let cell = IDENTICON_SIZE as usize / GRID;
        let px = col * cell + cell / 2;
        let py = row * cell + cell / 2;
        let off = (py * IDENTICON_SIZE as usize + px) * 4;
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

    fn assert_rgb_close(actual: (u8, u8, u8, u8), expected: (u8, u8, u8)) {
        assert_eq!(actual.0, 255);
        assert!((i16::from(actual.1) - i16::from(expected.0)).abs() <= 1);
        assert!((i16::from(actual.2) - i16::from(expected.1)).abs() <= 1);
        assert!((i16::from(actual.3) - i16::from(expected.2)).abs() <= 1);
    }

    fn assert_cell_pair(
        filled: bool,
        c1: (u8, u8, u8, u8),
        c2: (u8, u8, u8, u8),
    ) {
        if filled {
            assert_rgb_close(c1, (51, 102, 153));
            assert_rgb_close(c2, (230, 204, 179));
            assert_ne!(c1, c2);
        } else {
            assert_eq!(c1, (0, 0, 0, 0));
            assert_eq!(c2, (0, 0, 0, 0));
        }
    }

    #[test]
    fn paint_identicon_uses_foreground_color_on_transparent_background() {
        let icon = Identicon::for_query("status:todo");
        let fg1 = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
        let fg2 = gdk::RGBA::new(0.9, 0.8, 0.7, 1.0);
        let px1 = render_pixels(fg1, icon);
        let px2 = render_pixels(fg2, icon);
        for row in 0..GRID {
            for col in 0..GRID {
                let c1 = cell_argb(&px1, row, col);
                let c2 = cell_argb(&px2, row, col);
                assert_cell_pair(icon.cells[row][col], c1, c2);
            }
        }
    }
}
