use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::style;
use super::tag_shape::{
    wrap_in_func_bracket, TagShape, TagShapeKind, TagShapeStyle,
};
use crate::domain::identicon::{
    is_always_icon_label, origin_icon_name, parse_always_icon_tag_text,
    parse_origin_id_label, should_compact_single, CompactSlot, Identicon,
    LabelIdenticon, GRID, LABEL_ICON_COLS, LABEL_ICON_ROWS,
};
use crate::navigation::favorites::FavoriteIcon;
use crate::query_bar::QueryFunc;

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

/// Build an inline `prefix` + `label_identicon_widget(label)` box.
pub fn always_icon_tag_widget(
    prefix: &str,
    label: &str,
    halign: gtk::Align,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 3);
    row.add_css_class("always-icon-tag-label");
    row.set_halign(halign);
    row.set_valign(gtk::Align::Center);
    let head = gtk::Label::new(Some(prefix));
    head.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&head);
    row.append(&label_identicon_widget(label));
    row
}

/// Build an inline `prefix` + identicon box for `file_id:<label>` tag text.
pub fn always_icon_tag_widget_for_text(
    text: &str,
    halign: gtk::Align,
) -> Option<gtk::Box> {
    let (prefix, label) = parse_always_icon_tag_text(text)?;
    Some(always_icon_tag_widget(prefix, label, halign))
}

/// Build an inline symbolic origin icon followed by the local ID offset.
pub fn origin_id_widget(origin: ttfm::Origin, offset: i64) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.add_css_class("origin-id-label");
    row.set_valign(gtk::Align::Center);
    let icon = gtk::Image::from_icon_name(origin_icon_name(origin));
    icon.set_pixel_size(13);
    icon.set_valign(gtk::Align::Center);
    icon.add_css_class("origin-id-icon");
    let num = gtk::Label::new(Some(&offset.to_string()));
    num.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&icon);
    row.append(&num);
    row
}

fn build_card_id_icon(
    item: &ttfm::Item,
    origin: Option<ttfm::Origin>,
    icon_px: i32,
) -> gtk::Image {
    use crate::focus::model::{card_id_icon, CardIdIcon};

    let icon = match card_id_icon(item, origin) {
        CardIdIcon::Theme(name) => {
            let img = gtk::Image::from_icon_name(name);
            img.set_pixel_size(icon_px);
            img
        }
        CardIdIcon::Resource(file) => {
            super::resource_icon_image(file, "origin-id-icon", icon_px)
        }
    };
    icon.set_valign(gtk::Align::Center);
    icon.add_css_class("origin-id-icon");
    icon
}

/// Build the icon-only tab content for item cards.
/// Unregistered (`Volatile`) items receive the `origin-id-volatile` class.
pub fn item_card_tab_content(item: &ttfm::Item, icon_px: i32) -> gtk::Box {
    use crate::focus::model::stored_origin_offset;

    let origin = stored_origin_offset(item.id).map(|(origin, _)| origin);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.add_css_class("origin-id-label");
    if origin.is_none() {
        row.add_css_class("origin-id-volatile");
    }
    row.set_valign(gtk::Align::Center);
    row.append(&build_card_id_icon(item, origin, icon_px));
    row
}

/// Build the ID badge content (category/origin icon + styled offset or `~` + `...`)
/// for focus cards and viewer HUD.
pub fn item_id_badge_content(
    item: &ttfm::Item,
    stacked: bool,
    icon_px: i32,
) -> gtk::Box {
    use crate::focus::model::{origin_id_num_css_class, stored_origin_offset};

    let stored = stored_origin_offset(item.id);
    let origin = stored.map(|(origin, _)| origin);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.add_css_class("origin-id-label");
    if origin.is_none() {
        row.add_css_class("origin-id-volatile");
    }
    row.set_valign(gtk::Align::Center);
    let icon = build_card_id_icon(item, origin, icon_px);
    let num_text = stored
        .map(|(_, offset)| offset.to_string())
        .unwrap_or_else(|| "~".to_string());
    let num = gtk::Label::new(Some(&num_text));
    num.add_css_class("origin-id-num");
    if let Some(cls) = origin.and_then(origin_id_num_css_class) {
        num.add_css_class(cls);
    }
    num.set_ellipsize(gtk::pango::EllipsizeMode::None);
    row.append(&icon);
    row.append(&num);
    if stacked {
        let ell = gtk::Label::new(Some("..."));
        ell.add_css_class("origin-id-ellipsis");
        ell.set_ellipsize(gtk::pango::EllipsizeMode::None);
        row.append(&ell);
    }
    row
}

#[derive(Clone)]
enum FullChipView {
    Text(gtk::Label),
    OriginId {
        container: gtk::Box,
        head: gtk::Label,
        tail: gtk::Label,
        base_display: String,
        base_prefix: String,
        base_suffix: String,
    },
}

impl FullChipView {
    fn widget(&self) -> &gtk::Widget {
        match self {
            Self::Text(label) => label.upcast_ref(),
            Self::OriginId { container, .. } => container.upcast_ref(),
        }
    }
}

/// Tag or item chip switching between full text and a compact identicon view.
#[derive(Clone)]
pub struct CompactTagChip {
    pub root: gtk::Box,
    inner_slot: gtk::Box,
    pub shape: TagShape,
    func_state: Rc<Cell<QueryFunc>>,
    active_frame: Rc<RefCell<Option<super::tag_shape::BracketFrame>>>,
    full_view: FullChipView,
    #[cfg(test)]
    pub(super) compact_box: gtk::Box,
    #[cfg(not(test))]
    compact_box: gtk::Box,
    pub slot: CompactSlot,
}

#[derive(Clone)]
pub struct WeakCompactTagChip {
    root: glib::WeakRef<gtk::Box>,
    inner_slot: glib::WeakRef<gtk::Box>,
}

impl WeakCompactTagChip {
    pub fn clear_inline_editor(&self) {
        let (Some(root), Some(inner_slot)) =
            (self.root.upgrade(), self.inner_slot.upgrade())
        else {
            return;
        };
        let mut child = root.first_child();
        while let Some(w) = child {
            child = w.next_sibling();
            if w != *inner_slot.upcast_ref::<gtk::Widget>() {
                root.remove(&w);
            }
        }
        root.remove_css_class("tag-chip-editing");
        inner_slot.set_visible(true);
    }
}

impl CompactTagChip {
    pub fn downgrade(&self) -> WeakCompactTagChip {
        WeakCompactTagChip {
            root: self.root.downgrade(),
            inner_slot: self.inner_slot.downgrade(),
        }
    }

    pub fn set_shape_style(&self, st: TagShapeStyle) {
        self.shape.set_style(st);
    }

    pub fn set_bold(&self, bold: bool) {
        super::set_class(&self.shape, "tag-shape-bold", bold);
    }

    pub fn set_func_wrapper(&self, func: QueryFunc) {
        if self.func_state.get() == func {
            return;
        }
        if let Some(parent) = self.shape.parent() {
            if let Ok(bx) = parent.downcast::<gtk::Box>() {
                bx.remove(&self.shape);
            }
        }
        super::clear(&self.inner_slot);
        self.active_frame.replace(None);
        if func == QueryFunc::Id {
            self.inner_slot.append(&self.shape);
        } else {
            let pal = style::tag_palette();
            let frame = wrap_in_func_bracket(
                func.button_label(),
                func.menu_label(),
                pal.calm_teal,
                &self.shape,
            );
            self.inner_slot.append(&frame);
            self.active_frame.replace(Some(frame));
        }
        self.func_state.set(func);
    }

    #[cfg(test)]
    pub(super) fn full_widget(&self) -> &gtk::Widget {
        self.full_view.widget()
    }

    /// Build a chip showing full text unless constrained to compact identicon.
    #[cfg(test)]
    pub fn new(
        prefix: Option<&str>,
        label_text: &str,
        suffix: Option<&str>,
        full_display: &str,
        tooltip: &str,
        base_class: &str,
    ) -> Self {
        Self::build(
            prefix.unwrap_or(""),
            prefix,
            label_text,
            suffix,
            full_display,
            tooltip,
            base_class,
            false,
        )
    }

    /// Build a chip that wraps long text instead of auto-iconizing on overflow,
    /// while still iconizing `always_compact` identifier types such as `file_id`.
    pub fn new_wrapping(
        tag_type: &str,
        prefix: Option<&str>,
        label_text: &str,
        suffix: Option<&str>,
        full_display: &str,
        tooltip: &str,
        base_class: &str,
    ) -> Self {
        Self::build(
            tag_type,
            prefix,
            label_text,
            suffix,
            full_display,
            tooltip,
            base_class,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        tag_type: &str,
        prefix: Option<&str>,
        label_text: &str,
        suffix: Option<&str>,
        full_display: &str,
        tooltip: &str,
        base_class: &str,
        wrapping: bool,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class(base_class);
        root.add_css_class("tag-shape-host");
        if wrapping {
            root.add_css_class("tag-chip-wrap");
        }
        root.set_tooltip_text(Some(tooltip));

        let inner_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        inner_slot.set_valign(gtk::Align::Center);
        let pal = style::tag_palette();
        let is_tag = prefix.is_some();
        let shape = TagShape::new(
            if is_tag {
                TagShapeKind::Tag
            } else {
                TagShapeKind::Label
            },
            26.0,
        );
        shape.add_css_class("tag-shape-md");
        shape.set_style(if base_class == "tag-chip-forbidden" {
            pal.forbidden()
        } else {
            pal.outline_default()
        });

        let origin_id = parse_origin_id_label(tag_type, label_text);
        let full_view = if let Some((origin, offset)) = origin_id {
            let base_prefix = if is_tag {
                String::new()
            } else {
                prefix.unwrap_or_default().to_string()
            };
            let base_suffix = suffix.unwrap_or_default().to_string();
            let container = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            container.set_valign(gtk::Align::Center);
            let head = gtk::Label::new(Some(&base_prefix));
            head.set_ellipsize(gtk::pango::EllipsizeMode::None);
            head.set_visible(!base_prefix.is_empty());
            let tail = gtk::Label::new(Some(&base_suffix));
            tail.add_css_class("tag-shape-suffix");
            tail.set_ellipsize(gtk::pango::EllipsizeMode::None);
            tail.set_visible(!base_suffix.is_empty());
            container.append(&head);
            container.append(&origin_id_widget(origin, offset));
            container.append(&tail);
            FullChipView::OriginId {
                container,
                head,
                tail,
                base_display: full_display.to_string(),
                base_prefix,
                base_suffix,
            }
        } else {
            let shown_lbl = if is_tag {
                match suffix {
                    Some(s) => format!("{label_text}{s}"),
                    None => label_text.to_string(),
                }
            } else {
                full_display.to_string()
            };
            let full_label = gtk::Label::new(Some(&shown_lbl));
            full_label.add_css_class("tag-shape-label");
            full_label.set_ellipsize(gtk::pango::EllipsizeMode::None);
            if wrapping {
                full_label.set_wrap(true);
                full_label.set_wrap_mode(gtk::pango::WrapMode::Char);
                full_label.set_xalign(0.0);
            }
            FullChipView::Text(full_label)
        };

        let compact_box = gtk::Box::new(gtk::Orientation::Horizontal, 3);
        compact_box.set_valign(gtk::Align::Center);
        compact_box.append(&label_identicon_widget(label_text));
        if let Some(suffix) = suffix {
            let sfx = gtk::Label::new(Some(suffix));
            sfx.add_css_class("tag-shape-suffix");
            compact_box.append(&sfx);
        }

        let label_holder = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        label_holder.set_valign(gtk::Align::Center);
        let full_w = full_view.widget();
        label_holder.append(full_w);
        label_holder.append(&compact_box);

        if is_tag {
            let ty_name = prefix.unwrap_or(tag_type).trim_end_matches(':');
            let ty_lbl = gtk::Label::new(Some(ty_name));
            ty_lbl.add_css_class("tag-shape-type");
            shape.set_type_child(Some(&ty_lbl));
            shape.set_label_child(Some(&label_holder));
        } else {
            shape.set_single_child(Some(&label_holder));
        }
        inner_slot.append(&shape);
        root.append(&inner_slot);

        full_w.set_visible(true);
        compact_box.set_visible(false);
        let (_, full_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        full_w.set_visible(false);
        compact_box.set_visible(true);
        let (_, compact_width, _, _) =
            root.measure(gtk::Orientation::Horizontal, -1);
        let always_compact = is_always_icon_label(tag_type, label_text);
        full_w.set_visible(!always_compact);
        compact_box.set_visible(always_compact);

        let slot = CompactSlot {
            full_width,
            compact_width,
            label_chars: label_text.chars().count(),
            compactable: !wrapping,
            always_compact,
        };
        Self {
            root,
            inner_slot,
            shape,
            func_state: Rc::new(Cell::new(QueryFunc::Id)),
            active_frame: Rc::new(RefCell::new(None)),
            full_view,
            compact_box,
            slot,
        }
    }

    /// Toggle between full text and the compact identicon representation.
    pub fn set_compacted(&self, compact: bool) {
        if self.root.has_css_class("tag-chip-editing") {
            return;
        }
        let show_full = !compact;
        let full_w = self.full_view.widget();
        if full_w.is_visible() != show_full {
            full_w.set_visible(show_full);
        }
        if self.compact_box.is_visible() != compact {
            self.compact_box.set_visible(compact);
        }
    }

    pub fn set_inline_editor(&self, editor: Option<&gtk::Widget>) {
        let mut child = self.root.first_child();
        while let Some(w) = child {
            child = w.next_sibling();
            if w != *self.inner_slot.upcast_ref::<gtk::Widget>() {
                self.root.remove(&w);
            }
        }
        if let Some(editor) = editor {
            self.root.add_css_class("tag-chip-editing");
            self.inner_slot.set_visible(false);
            self.root.append(editor);
        } else {
            self.root.remove_css_class("tag-chip-editing");
            self.inner_slot.set_visible(true);
            self.set_compacted(self.slot.always_compact);
        }
    }

    /// Compact the chip when its full width exceeds `max_width`.
    pub fn apply_max_width(&self, max_width: i32) {
        self.set_compacted(should_compact_single(self.slot, max_width));
    }

    /// Update displayed text and tooltip when a function wrapper is toggled.
    pub fn set_display(&self, display: &str, tooltip: &str) {
        match &self.full_view {
            FullChipView::Text(label) => {
                if self.shape.kind() == TagShapeKind::Label {
                    label.set_label(display);
                }
            }
            FullChipView::OriginId {
                head,
                tail,
                base_display,
                base_prefix,
                base_suffix,
                ..
            } => {
                if self.shape.kind() == TagShapeKind::Label {
                    if let Some(start) = display.find(base_display.as_str()) {
                        let end = start + base_display.len();
                        let pre = format!("{}{base_prefix}", &display[..start]);
                        let post = format!("{base_suffix}{}", &display[end..]);
                        head.set_label(&pre);
                        head.set_visible(!pre.is_empty());
                        tail.set_label(&post);
                        tail.set_visible(!post.is_empty());
                    } else {
                        head.set_label(display);
                        head.set_visible(!display.is_empty());
                        tail.set_label("");
                        tail.set_visible(false);
                    }
                }
            }
        }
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

/// Render a 5x5 `Identicon` into an RGBA `gdk::MemoryTexture` of `size`x`size`.
pub fn identicon_texture(
    icon: Identicon,
    size: i32,
    fg: gdk::RGBA,
) -> gdk::Texture {
    let side = size.max(GRID as i32) as usize;
    let mut pixels = vec![0_u8; side * side * 4];
    let r = (fg.red().clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (fg.green().clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (fg.blue().clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (fg.alpha().clamp(0.0, 1.0) * 255.0).round() as u8;
    for y in 0..side {
        let row = (y * GRID) / side;
        for x in 0..side {
            let col = (x * GRID) / side;
            if icon.cells[row][col] {
                let off = (y * side + x) * 4;
                pixels[off] = r;
                pixels[off + 1] = g;
                pixels[off + 2] = b;
                pixels[off + 3] = a;
            }
        }
    }
    let bytes = relm4::gtk::glib::Bytes::from_owned(pixels);
    gdk::MemoryTexture::new(
        side as i32,
        side as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        side * 4,
    )
    .upcast()
}

pub fn symbol_font_px(size: i32) -> i32 {
    ((size * 4) / 5).max(11)
}

/// Build a widget for a resolved `FavoriteIcon` at `size` pixels.
pub fn favorite_icon_widget(icon: &FavoriteIcon, size: i32) -> gtk::Widget {
    match icon {
        FavoriteIcon::Theme(name) => {
            let image = gtk::Image::from_icon_name(name);
            image.set_pixel_size(size);
            image.upcast()
        }
        FavoriteIcon::Symbol(symbol) => {
            let label = gtk::Label::new(Some(symbol));
            let attrs = gtk::pango::AttrList::new();
            let font_px = symbol_font_px(size);
            attrs.insert(gtk::pango::AttrSize::new_size_absolute(
                font_px * gtk::pango::SCALE,
            ));
            label.set_attributes(Some(&attrs));
            label.set_halign(gtk::Align::Center);
            label.set_valign(gtk::Align::Center);
            label.set_size_request(size, size);
            label.upcast()
        }
        FavoriteIcon::Auto(identicon) => {
            identicon_widget(*identicon, size).upcast()
        }
    }
}
