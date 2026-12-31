use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::favorites::PinSetIcon;
use super::layout::{DragDirections, PaneArea, SplitHandle};
use super::view_model::{
    ARROW_HEIGHT, ARROW_WIDTH, DROP_STRIP, HEADER_BAND_ALPHA, HEADER_CORNER,
    HEADER_DRAG_BLUE, HEADER_FOCUS_WHITE, HEADER_HEIGHT, HEADER_ICON_SIZE,
    ICON_WIDTH, LINE_HEIGHT, PEAK_DOWN, PEAK_HEIGHT, PEAK_UP,
};
use super::Inner;
use crate::app::{LeftPaneMsg, Msg};

#[derive(Clone)]
pub(super) struct Renamer {
    pub(super) inner: Weak<Inner>,
    pub(super) index: usize,
    pub(super) entry: gtk::Entry,
}

#[derive(Clone)]
struct WeakRenamer {
    inner: Weak<Inner>,
    index: usize,
    entry: glib::WeakRef<gtk::Entry>,
}

impl WeakRenamer {
    fn upgrade(&self) -> Option<Renamer> {
        Some(Renamer {
            inner: self.inner.clone(),
            index: self.index,
            entry: self.entry.upgrade()?,
        })
    }
}

impl Renamer {
    fn downgrade(&self) -> WeakRenamer {
        WeakRenamer {
            inner: self.inner.clone(),
            index: self.index,
            entry: self.entry.downgrade(),
        }
    }

    fn key(&self, key: gdk::Key) -> glib::Propagation {
        if key != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        self.finish(false);
        glib::Propagation::Stop
    }

    fn finish(&self, save: bool) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let active = inner.renaming.get() == Some(self.index)
            && inner.rename_entry.borrow().as_ref() == Some(&self.entry);
        if !active {
            return;
        }
        inner.renaming.set(None);
        inner.rename_entry.take();
        let msg = Msg::LeftPane(LeftPaneMsg::RenameFavorite(
            self.index,
            self.entry.text().into(),
        ));
        if save {
            inner.shell.tx.emit(msg);
        } else {
            inner.render();
        }
    }

    pub(super) fn watch(&self) {
        let renamer = self.downgrade();
        self.entry.connect_activate(move |_| {
            if let Some(renamer) = renamer.upgrade() {
                renamer.finish(true);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let renamer = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            renamer
                .upgrade()
                .map_or(glib::Propagation::Proceed, |r| r.key(key))
        });
        self.entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let renamer = self.downgrade();
        focus.connect_leave(move |_| {
            if let Some(renamer) = renamer.upgrade() {
                renamer.finish(true);
            }
        });
        self.entry.add_controller(focus);
    }
}

fn fill_header_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    cr.rectangle(x, y, w, h);
    // DrawingArea の draw_func は () を返すため描画エラーは伝播できない。
    let _ = cr.fill();
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HeaderCornerColor {
    #[default]
    Cutout,
    White,
    Blue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeaderCorners {
    pub top: HeaderCornerColor,
    pub bottom: HeaderCornerColor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveDrag {
    pub handle: SplitHandle,
    pub dirs: DragDirections,
}

fn drag_for_area(area: PaneArea, drag: Option<ActiveDrag>) -> DragDirections {
    let Some(active) = drag else {
        return DragDirections::default();
    };
    let matches = matches!(
        (area, active.handle),
        (PaneArea::Favorites, SplitHandle::Middle)
            | (PaneArea::History, SplitHandle::Bottom)
    );
    match matches {
        true => active.dirs,
        false => DragDirections::default(),
    }
}

pub(crate) fn header_corners(
    area: PaneArea,
    focused: Option<PaneArea>,
    drag: Option<ActiveDrag>,
) -> HeaderCorners {
    let base = match focused == Some(area) {
        true => HeaderCornerColor::White,
        false => HeaderCornerColor::Cutout,
    };
    let dirs = drag_for_area(area, drag);
    HeaderCorners {
        top: if dirs.up {
            HeaderCornerColor::Blue
        } else {
            base
        },
        bottom: if dirs.down {
            HeaderCornerColor::Blue
        } else {
            base
        },
    }
}

fn corner_rgb(color: HeaderCornerColor) -> Option<(f64, f64, f64)> {
    match color {
        HeaderCornerColor::Cutout => None,
        HeaderCornerColor::White => Some(HEADER_FOCUS_WHITE),
        HeaderCornerColor::Blue => Some(HEADER_DRAG_BLUE),
    }
}

fn paint_corner_pair(
    cr: &gtk::cairo::Context,
    w: f64,
    c: f64,
    y: f64,
    color: HeaderCornerColor,
) {
    let Some((r, g, b)) = corner_rgb(color) else {
        return;
    };
    cr.set_source_rgba(r, g, b, 1.0);
    fill_header_rect(cr, 0.0, y, c, c);
    fill_header_rect(cr, w - c, y, c, c);
}

fn paint_header_band_with_alpha(
    cr: &gtk::cairo::Context,
    width: i32,
    height: i32,
    corners: HeaderCorners,
    alpha: f64,
) {
    if width <= 0 || height <= 0 {
        return;
    }
    let w = f64::from(width);
    let h = f64::from(height);
    let c = f64::from(HEADER_CORNER).min(w / 2.0).min(h / 2.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, alpha);
    fill_header_rect(cr, c, 0.0, w - 2.0 * c, h);
    fill_header_rect(cr, 0.0, c, c, h - 2.0 * c);
    fill_header_rect(cr, w - c, c, c, h - 2.0 * c);
    paint_corner_pair(cr, w, c, 0.0, corners.top);
    paint_corner_pair(cr, w, c, h - c, corners.bottom);
}

#[cfg(test)]
pub(crate) fn paint_header_band(
    cr: &gtk::cairo::Context,
    width: i32,
    height: i32,
    corners: HeaderCorners,
) {
    paint_header_band_with_alpha(cr, width, height, corners, HEADER_BAND_ALPHA);
}

fn header_bg(corner: Rc<Cell<HeaderCorners>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.add_css_class("left-pane-header-bg");
    area.set_can_target(false);
    area.set_hexpand(true);
    area.set_vexpand(true);
    let draw = move |_: &gtk::DrawingArea, cr: &gtk::cairo::Context, w, h| {
        let alpha = if crate::kit::style::is_dark_theme() {
            HEADER_BAND_ALPHA
        } else {
            0.06
        };
        paint_header_band_with_alpha(cr, w, h, corner.get(), alpha);
    };
    area.set_draw_func(draw);
    area
}

fn header_icon_widget(icon: &PinSetIcon) -> gtk::Widget {
    match icon {
        PinSetIcon::Theme(name) => {
            let image = gtk::Image::from_icon_name(name);
            image.set_pixel_size(HEADER_ICON_SIZE);
            image.upcast()
        }
        PinSetIcon::Symbol(symbol) => {
            let label = gtk::Label::new(Some(symbol));
            label.add_css_class("left-pane-header-symbol");
            label.upcast()
        }
    }
}

fn header_icon_slot() -> gtk::CenterBox {
    let slot = gtk::CenterBox::new();
    slot.set_size_request(ICON_WIDTH, HEADER_HEIGHT);
    slot
}

pub(super) fn set_header_icon(
    slot: &gtk::CenterBox,
    shown: &RefCell<Option<PinSetIcon>>,
    icon: &PinSetIcon,
) {
    if shown.borrow().as_ref() == Some(icon) {
        return;
    }
    shown.replace(Some(icon.clone()));
    let widget = header_icon_widget(icon);
    slot.set_center_widget(Some(&widget));
}

fn header_arrow(
    text: &str,
    name: &str,
    tip: &str,
    align: gtk::Align,
) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.set_widget_name(name);
    button.set_focus_on_click(false);
    button.add_css_class("flat");
    button.add_css_class("left-pane-header-arrow");
    button.set_size_request(ARROW_WIDTH, ARROW_HEIGHT);
    button.set_halign(align);
    button.set_valign(gtk::Align::Center);
    button.set_cursor_from_name(Some("pointer"));
    button.set_tooltip_text(Some(tip));
    button.set_visible(false);
    button
}

fn header_arrows(arrows: bool) -> (Option<gtk::Button>, Option<gtk::Button>) {
    if !arrows {
        return (None, None);
    }
    let prev = header_arrow(
        "‹",
        "left-pane-pin-set-prev",
        "前のセットへ",
        gtk::Align::Start,
    );
    let next = header_arrow(
        "›",
        "left-pane-pin-set-next",
        "次のセットへ",
        gtk::Align::End,
    );
    (Some(prev), Some(next))
}

#[derive(Clone)]
pub(super) struct AreaHeader {
    pub(super) root: gtk::Overlay,
    pub(super) button: gtk::Button,
    pub(super) icon_slot: gtk::CenterBox,
    pub(super) shown_icon: RefCell<Option<PinSetIcon>>,
    pub(super) label: gtk::Label,
    pub(super) badge: gtk::Label,
    pub(super) prev_arrow: Option<gtk::Button>,
    pub(super) next_arrow: Option<gtk::Button>,
    pub(super) bg: gtk::DrawingArea,
    pub(super) corner: Rc<Cell<HeaderCorners>>,
    pub(super) bottom_line: gtk::Separator,
}

impl AreaHeader {
    pub(super) fn new(
        name: &str,
        icon_name: &str,
        title: &str,
        arrows: bool,
    ) -> Self {
        let icon_slot = header_icon_slot();
        let shown_icon = RefCell::new(None);
        let init_icon = PinSetIcon::Theme(icon_name.to_string());
        set_header_icon(&icon_slot, &shown_icon, &init_icon);
        let label = gtk::Label::new(Some(title));
        label.add_css_class("left-pane-header-title");
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_visible(false);
        let badge = gtk::Label::new(Some("▴"));
        badge.add_css_class("left-pane-header-badge");
        badge.set_visible(false);
        let band = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        band.add_css_class("left-pane-header-band");
        band.set_hexpand(true);
        band.set_vexpand(true);
        band.append(&icon_slot);
        band.append(&label);
        band.append(&badge);
        let corner = Rc::new(Cell::new(HeaderCorners::default()));
        let bg = header_bg(corner.clone());
        let layer = gtk::Overlay::new();
        layer.set_child(Some(&bg));
        layer.add_overlay(&band);
        layer.set_measure_overlay(&band, true);
        let button = gtk::Button::new();
        button.set_widget_name(name);
        button.set_focus_on_click(false);
        button.add_css_class("flat");
        button.add_css_class("left-pane-header");
        button.set_size_request(-1, HEADER_HEIGHT);
        button.set_tooltip_text(Some(title));
        button.set_child(Some(&layer));
        let root = gtk::Overlay::new();
        root.set_child(Some(&button));
        let (prev_arrow, next_arrow) = header_arrows(arrows);
        if let Some(prev) = &prev_arrow {
            root.add_overlay(prev);
        }
        if let Some(next) = &next_arrow {
            root.add_overlay(next);
        }
        let bottom_line = gtk::Separator::new(gtk::Orientation::Horizontal);
        Self {
            root,
            button,
            icon_slot,
            shown_icon,
            label,
            badge,
            prev_arrow,
            next_arrow,
            bg,
            corner,
            bottom_line,
        }
    }
}

#[derive(Clone)]
pub(super) struct PinSetRenameRow {
    pub(super) root: gtk::Box,
    pub(super) icon_slot: gtk::CenterBox,
    pub(super) shown_icon: RefCell<Option<PinSetIcon>>,
    pub(super) entry: gtk::Entry,
}

impl PinSetRenameRow {
    pub(super) fn new() -> Self {
        let icon_slot = header_icon_slot();
        let entry = gtk::Entry::new();
        entry.set_widget_name("left-pane-pin-set-entry");
        entry.add_css_class("left-pane-header-entry");
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("left-pane-header-rename");
        root.set_size_request(-1, HEADER_HEIGHT);
        root.set_visible(false);
        root.append(&icon_slot);
        root.append(&entry);
        Self {
            root,
            icon_slot,
            shown_icon: RefCell::new(None),
            entry,
        }
    }
}

pub(super) struct BoundarySpec<'a> {
    pub(super) name: &'a str,
    pub(super) draggable: bool,
    pub(super) has_upper: bool,
    pub(super) has_lower: bool,
    pub(super) header: Option<&'a AreaHeader>,
    pub(super) rename_row: Option<&'a gtk::Box>,
}

#[derive(Clone)]
pub(super) struct Separator {
    pub(super) root: gtk::Overlay,
    pub(super) upper: Option<gtk::Button>,
    pub(super) lower: Option<gtk::Button>,
}

fn peak_button(text: &str, class: &str) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.set_focus_on_click(false);
    button.add_css_class("flat");
    button.add_css_class("left-pane-marker");
    button.add_css_class(class);
    button.set_cursor_from_name(Some("pointer"));
    button.set_visible(false);
    button
}

fn peak_spacer() -> gtk::Box {
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_size_request(-1, PEAK_HEIGHT);
    spacer
}

fn as_widget(button: Option<&gtk::Button>) -> Option<gtk::Widget> {
    button.map(|btn| btn.clone().upcast())
}

pub(super) fn peak_bounds(
    width: i32,
    height: i32,
    is_upper: bool,
) -> (i32, i32, i32, i32) {
    let w = width.max(0);
    let h = height.max(0);
    let peak_w = 40.min(w);
    let x = (w - peak_w) / 2;
    let band_h = PEAK_HEIGHT.min(h);
    let y = if is_upper { 0 } else { (h - band_h).max(0) };
    (x, y, peak_w, band_h)
}

fn place_peak(
    overlay: &gtk::Overlay,
    widget: &gtk::Widget,
    upper: Option<&gtk::Widget>,
    lower: Option<&gtk::Widget>,
) -> Option<gdk::Rectangle> {
    let is_upper = if upper == Some(widget) {
        true
    } else if lower == Some(widget) {
        false
    } else {
        return None;
    };
    let (x, y, w, h) = peak_bounds(overlay.width(), overlay.height(), is_upper);
    Some(gdk::Rectangle::new(x, y, w, h))
}

fn append_overlay(root: &gtk::Overlay, button: Option<&gtk::Button>) {
    if let Some(btn) = button {
        root.add_overlay(btn);
    }
}

fn bind_peak_positions(
    root: &gtk::Overlay,
    upper: Option<&gtk::Button>,
    lower: Option<&gtk::Button>,
) {
    let up_w = as_widget(upper);
    let lo_w = as_widget(lower);
    let pos = move |ov: &gtk::Overlay, widget: &gtk::Widget| {
        place_peak(ov, widget, up_w.as_ref(), lo_w.as_ref())
    };
    root.connect_get_child_position(pos);
}

fn build_holder(spec: &BoundarySpec<'_>) -> gtk::Box {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(false);
    if spec.draggable {
        holder.set_cursor_from_name(Some("ns-resize"));
    }
    if spec.has_upper {
        let spacer = peak_spacer();
        holder.append(&spacer);
    }
    let top_line = gtk::Separator::new(gtk::Orientation::Horizontal);
    holder.append(&top_line);
    if let Some(hdr) = spec.header {
        holder.append(&hdr.root);
        if let Some(row) = spec.rename_row {
            holder.append(row);
        }
        holder.append(&hdr.bottom_line);
    }
    if spec.has_lower {
        let spacer = peak_spacer();
        holder.append(&spacer);
    }
    holder
}

fn build_boundary(spec: BoundarySpec<'_>) -> Separator {
    let holder = build_holder(&spec);
    let root = gtk::Overlay::new();
    root.set_vexpand(false);
    root.set_widget_name(spec.name);
    root.set_child(Some(&holder));
    let upper = match spec.has_upper {
        true => Some(peak_button(PEAK_DOWN, "left-pane-marker-upper")),
        false => None,
    };
    let lower = match spec.has_lower {
        true => Some(peak_button(PEAK_UP, "left-pane-marker-lower")),
        false => None,
    };
    append_overlay(&root, upper.as_ref());
    append_overlay(&root, lower.as_ref());
    bind_peak_positions(&root, upper.as_ref(), lower.as_ref());
    Separator { root, upper, lower }
}

impl Separator {
    pub(super) fn new(spec: BoundarySpec<'_>) -> Self {
        build_boundary(spec)
    }
}

pub(super) fn fixed_chrome_height(show_headers: bool) -> i32 {
    let base = 6 * PEAK_HEIGHT + 4 * LINE_HEIGHT + DROP_STRIP;
    if !show_headers {
        return base;
    }
    base + 3 * (HEADER_HEIGHT + LINE_HEIGHT)
}
