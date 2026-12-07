use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use crate::model::identicon::{
    is_always_icon_label, should_compact_single, CompactSlot, Identicon,
    LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
};

pub const IDENTICON_SIZE: i32 = 20;
pub const LABEL_ICON_CELL: i32 = 4;
pub const LABEL_ICON_WIDTH: i32 = LABEL_ICON_COLS as i32 * LABEL_ICON_CELL;
pub const LABEL_ICON_HEIGHT: i32 = LABEL_ICON_ROWS as i32 * LABEL_ICON_CELL;

fn draw_grid_cells<const ROWS: usize, const COLS: usize>(
    cr: &gtk::cairo::Context,
    origin: (f64, f64),
    cell: f64,
    fg: gdk::RGBA,
    cells: &[[bool; COLS]; ROWS],
    underline: bool,
) {
    cr.set_source_rgba(
        f64::from(fg.red()),
        f64::from(fg.green()),
        f64::from(fg.blue()),
        f64::from(fg.alpha()),
    );
    let line_h = if underline { 1.0_f64.min(cell) } else { 0.0 };
    for (row, line) in cells.iter().enumerate() {
        let cell_h = if row + 1 == ROWS {
            (cell - line_h).max(0.0)
        } else {
            cell
        };
        for (col, _) in line.iter().enumerate().filter(|(_, on)| **on) {
            let x = origin.0 + col as f64 * cell;
            let y = origin.1 + row as f64 * cell;
            cr.rectangle(x, y, cell, cell_h);
        }
    }
    if underline && line_h > 0.0 {
        let width = COLS as f64 * cell;
        let y = origin.1 + ROWS as f64 * cell - line_h;
        cr.rectangle(origin.0, y, width, line_h);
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
    draw_grid_cells(cr, (ox, oy), cell, fg, &icon.cells, false);
}

pub(crate) fn paint_label_identicon(
    cr: &gtk::cairo::Context,
    size: (i32, i32),
    fg: gdk::RGBA,
    icon: LabelIdenticon,
) {
    let cw = f64::from(size.0) / LABEL_ICON_COLS as f64;
    let ch = f64::from(size.1) / LABEL_ICON_ROWS as f64;
    let cell = cw.min(ch);
    let ox = (f64::from(size.0) - cell * LABEL_ICON_COLS as f64) / 2.0;
    let oy = (f64::from(size.1) - cell * LABEL_ICON_ROWS as f64) / 2.0;
    draw_grid_cells(cr, (ox, oy), cell, fg, &icon.cells, true);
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

/// Build a small horizontal 3x5 identicon widget representing a long label.
pub fn label_identicon_widget(text: &str) -> gtk::DrawingArea {
    let icon = LabelIdenticon::for_text(text);
    let area = gtk::DrawingArea::new();
    area.add_css_class("identicon");
    area.add_css_class("label-identicon");
    area.set_content_width(LABEL_ICON_WIDTH);
    area.set_content_height(LABEL_ICON_HEIGHT);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.set_draw_func(move |area, cr, w, h| {
        paint_label_identicon(cr, (w, h), area.color(), icon)
    });
    area
}

/// Tag or item chip switching between full text and a compact identicon view.
#[derive(Clone)]
pub struct CompactTagChip {
    pub root: gtk::Box,
    full_label: gtk::Label,
    compact_box: gtk::Box,
    pub slot: CompactSlot,
}

impl CompactTagChip {
    /// Build a chip showing full text unless constrained to compact identicon.
    pub fn new(
        prefix: Option<&str>,
        label_text: &str,
        suffix: Option<&str>,
        full_display: &str,
        tooltip: &str,
        base_class: &str,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class(base_class);
        root.set_tooltip_text(Some(tooltip));

        let full_label = gtk::Label::new(Some(full_display));
        full_label.set_ellipsize(gtk::pango::EllipsizeMode::None);

        let compact_box = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        compact_box.set_valign(gtk::Align::Center);
        if let Some(prefix) = prefix {
            compact_box.append(&gtk::Label::new(Some(prefix)));
        }
        compact_box.append(&label_identicon_widget(label_text));
        if let Some(suffix) = suffix {
            compact_box.append(&gtk::Label::new(Some(suffix)));
        }
        root.append(&full_label);
        root.append(&compact_box);

        full_label.set_visible(true);
        compact_box.set_visible(false);
        let (_, full_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        full_label.set_visible(false);
        compact_box.set_visible(true);
        let (_, compact_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        let always_compact =
            prefix.is_some_and(|p| is_always_icon_label(p, label_text));
        full_label.set_visible(!always_compact);
        compact_box.set_visible(always_compact);

        let slot = CompactSlot {
            full_width,
            compact_width,
            label_chars: label_text.chars().count(),
            compactable: true,
            always_compact,
        };
        Self {
            root,
            full_label,
            compact_box,
            slot,
        }
    }

    /// Toggle between full text and the compact identicon representation.
    pub fn set_compacted(&self, compact: bool) {
        let show_full = !compact;
        if self.full_label.is_visible() != show_full {
            self.full_label.set_visible(show_full);
        }
        if self.compact_box.is_visible() != compact {
            self.compact_box.set_visible(compact);
        }
    }

    /// Compact the chip when its full width exceeds `max_width`.
    pub fn apply_max_width(&self, max_width: i32) {
        self.set_compacted(should_compact_single(self.slot, max_width));
    }

    /// Update displayed text and tooltip when a function wrapper is toggled.
    pub fn set_display(&self, display: &str, tooltip: &str) {
        self.full_label.set_label(display);
        self.root.set_tooltip_text(Some(tooltip));
    }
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
    use relm4::gtk::prelude::*;
    use relm4::gtk::{cairo, gdk};

    use super::{
        label_identicon_widget, paint_identicon, paint_label_identicon,
        CompactTagChip, IDENTICON_SIZE, LABEL_ICON_CELL, LABEL_ICON_HEIGHT,
        LABEL_ICON_WIDTH,
    };
    use crate::model::identicon::{
        Identicon, LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
    };

    fn render_pixels(
        w: i32,
        h: i32,
        draw: impl FnOnce(&cairo::Context),
    ) -> Vec<u8> {
        let mut surface =
            cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        draw(&cr);
        drop(cr);
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    fn pixel_argb(
        data: &[u8],
        width: usize,
        px: usize,
        py: usize,
    ) -> (u8, u8, u8, u8) {
        let off = (py * width + px) * 4;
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

    fn cell_argb(
        data: &[u8],
        width: usize,
        cell: usize,
        row: usize,
        col: usize,
    ) -> (u8, u8, u8, u8) {
        let px = col * cell + cell / 2;
        let py = row * cell + cell / 2;
        pixel_argb(data, width, px, py)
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
        let px1 = render_pixels(IDENTICON_SIZE, IDENTICON_SIZE, |cr| {
            paint_identicon(cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg1, icon)
        });
        let px2 = render_pixels(IDENTICON_SIZE, IDENTICON_SIZE, |cr| {
            paint_identicon(cr, (IDENTICON_SIZE, IDENTICON_SIZE), fg2, icon)
        });
        let cell = IDENTICON_SIZE as usize / GRID;
        for row in 0..GRID {
            for col in 0..GRID {
                let c1 =
                    cell_argb(&px1, IDENTICON_SIZE as usize, cell, row, col);
                let c2 =
                    cell_argb(&px2, IDENTICON_SIZE as usize, cell, row, col);
                assert_cell_pair(icon.cells[row][col], c1, c2);
            }
        }
    }

    #[test]
    fn paint_label_identicon_draws_3x5_foreground_on_transparent() {
        let icon = LabelIdenticon::for_text("2305843009213693952");
        let fg1 = gdk::RGBA::new(0.2, 0.4, 0.6, 1.0);
        let fg2 = gdk::RGBA::new(0.9, 0.8, 0.7, 1.0);
        let (w, h) = (LABEL_ICON_WIDTH, LABEL_ICON_HEIGHT);
        let px1 = render_pixels(w, h, |cr| {
            paint_label_identicon(cr, (w, h), fg1, icon)
        });
        let px2 = render_pixels(w, h, |cr| {
            paint_label_identicon(cr, (w, h), fg2, icon)
        });
        let cell = LABEL_ICON_CELL as usize;
        for row in 0..LABEL_ICON_ROWS {
            for col in 0..LABEL_ICON_COLS {
                let c1 = cell_argb(&px1, w as usize, cell, row, col);
                let c2 = cell_argb(&px2, w as usize, cell, row, col);
                assert_cell_pair(icon.cells[row][col], c1, c2);
            }
        }
        let bottom_y = h as usize - 1;
        for px in 0..w as usize {
            let c1 = pixel_argb(&px1, w as usize, px, bottom_y);
            let c2 = pixel_argb(&px2, w as usize, px, bottom_y);
            assert_cell_pair(true, c1, c2);
        }
    }

    fn run_compact_tag_chip_unit() {
        let icon = label_identicon_widget("long_label_value");
        assert!(icon.has_css_class("label-identicon"));
        assert!(icon.has_css_class("identicon"));
        assert_eq!(icon.content_width(), LABEL_ICON_WIDTH);
        assert_eq!(icon.content_height(), LABEL_ICON_HEIGHT);

        let chip = CompactTagChip::new(
            Some("parentdir:"),
            "/very/long/directory/path/for/chip/test",
            None,
            "parentdir:/very/long/directory/path/for/chip/test",
            "parentdir:/very/long/directory/path/for/chip/test",
            "tag-chip",
        );
        assert!(chip.full_label.is_visible());
        assert!(!chip.compact_box.is_visible());
        assert!(chip.slot.compact_width < chip.slot.full_width);

        chip.apply_max_width(chip.slot.full_width + 20);
        assert!(chip.full_label.is_visible());
        assert!(!chip.compact_box.is_visible());

        chip.apply_max_width(chip.slot.full_width - 10);
        assert!(!chip.full_label.is_visible());
        assert!(chip.compact_box.is_visible());

        for kind in ["item_id:", "file_id:"] {
            let id_chip = CompactTagChip::new(
                Some(kind),
                "12345",
                None,
                &format!("{kind}12345"),
                &format!("{kind}12345"),
                "tag-chip",
            );
            assert!(id_chip.slot.always_compact);
            assert!(!id_chip.full_label.is_visible());
            assert!(id_chip.compact_box.is_visible());
            id_chip.apply_max_width(1000);
            assert!(!id_chip.full_label.is_visible());
            assert!(id_chip.compact_box.is_visible());

            let wild_chip = CompactTagChip::new(
                Some(kind),
                "*",
                None,
                &format!("{kind}*"),
                &format!("{kind}*"),
                "tag-chip",
            );
            assert!(!wild_chip.slot.always_compact);
            assert!(wild_chip.full_label.is_visible());
            assert!(!wild_chip.compact_box.is_visible());
        }
    }

    #[test]
    fn compact_tag_chip_switches_between_full_and_identicon_by_width() {
        crate::on_gtk_thread(run_compact_tag_chip_unit);
    }
}
