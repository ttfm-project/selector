use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::dnd::{self, Payload, Zone};
use super::history_scale::{history_scale_widget, history_tick, HistoryTick};
use super::icon_picker::{open_icon_picker, open_icon_picker_for, IconTarget};
use super::identicon::{fav_corner_badge, identicon_widget, IDENTICON_SIZE};
use super::overlay::Panel;
use super::{
    ancestor, clear, focused_within, on_click, scrolled, set_class, Ctx,
};
use crate::app::Msg;
use crate::model::favorites::{
    FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
    DEFAULT_PIN_SET_NAME,
};
use crate::model::pane_layout::{
    allocate_for_focus, clamp_scroll, drag_directions, drag_split,
    reveal_offset, separator_peaks, DragDirections, PaneAllocation, PaneArea,
    PaneDemand, PaneSplit, PeakInput, SplitHandle,
};
use crate::model::query::{normalized, validate, HistoryEntry, QueryBar};

pub const ROW_HEIGHT: i32 = 32;
const HEADER_HEIGHT: i32 = 24;
const HEADER_ICON_SIZE: i32 = 14;
const HEADER_CORNER: i32 = 4;
const ARROW_WIDTH: i32 = 12;
const ARROW_HEIGHT: i32 = 16;
const HEADER_BAND_ALPHA: f64 = 0.21;
const HEADER_FOCUS_WHITE: (f64, f64, f64) = (1.0, 1.0, 1.0);
const HEADER_DRAG_BLUE: (f64, f64, f64) =
    (53.0 / 255.0, 132.0 / 255.0, 228.0 / 255.0);
const DRAG_THRESHOLD: f64 = 6.0;
const ICON_WIDTH: i32 = 32;
const PEAK_HEIGHT: i32 = 10;
const LINE_HEIGHT: i32 = 1;
const DROP_STRIP: i32 = 16;
const COLLAPSED_WIDTH: i32 = 48;
const EXPANDED_WIDTH: i32 = 240;
const FALLBACK_ROWS: usize = 24;
#[cfg(not(test))]
const FLASH: Duration = Duration::from_millis(1000);
#[cfg(test)]
pub(crate) const FLASH: Duration = Duration::from_millis(150);
const EDGE_REPEAT: Duration = Duration::from_millis(300);
const HOME_ICON: &str = "user-home-symbolic";
const FAV_HEADER_ICON: &str = "starred-symbolic";
const HISTORY_HEADER_ICON: &str = "document-open-recent-symbolic";
const PEAK_DOWN: &str = "﹀";
const PEAK_UP: &str = "︿";
const ACTIVE: &str = "left-pane-row-active";
const FLASHING: &str = "left-pane-row-flash";
const DROP_ACTIVE: &str = "left-pane-drop-active";
const ENTRY_ERROR: &str = "left-pane-entry-error";
const HEADER_FOCUSED: &str = "left-pane-header-focused";
const HEADER_DRAG_UP: &str = "left-pane-header-drag-up";
const HEADER_DRAG_DOWN: &str = "left-pane-header-drag-down";
const HEADER_EMPTY: &str = "left-pane-header-empty";
const HISTORY_FRAME: &str = "left-pane-history-frame";
const HISTORY_CURRENT: &str = "left-pane-history-current";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FavoriteRow {
    pub fav_index: usize,
    pub icon: FavoriteIcon,
    pub label: String,
    pub query: String,
    pub symbol: Option<String>,
    pub pinned: bool,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRow {
    pub age: usize,
    pub icon: FavoriteIcon,
    pub text: String,
    pub query: String,
    pub symbol: Option<String>,
    pub tick: Option<HistoryTick>,
    pub registered: bool,
    pub pinned: bool,
    pub current: bool,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeRow {
    pub query: String,
    pub current: String,
    pub active: bool,
    pub empty: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinSetSummary {
    pub index: usize,
    pub name: String,
    pub icon: PinSetIcon,
    pub symbol: Option<String>,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    home: HomeRow,
    pin_sets: Vec<PinSetSummary>,
    active_pin_set: usize,
    pinned: Vec<FavoriteRow>,
    favorites: Vec<FavoriteRow>,
    history_base: usize,
    history_scroll: usize,
    history_total: usize,
    history_has_older: bool,
    history: Vec<HistoryRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AreaKey {
    rows: Vec<(usize, FavoriteRow)>,
    expanded: bool,
    renaming: Option<usize>,
}

type HistoryKey = (Vec<HistoryRow>, bool);

fn replaced<T: PartialEq>(shown: &RefCell<Option<T>>, next: T) -> bool {
    let changed = shown.borrow().as_ref() != Some(&next);
    if changed {
        shown.replace(Some(next));
    }
    changed
}

fn favorite_row(
    store: &FavoritesStore,
    index: usize,
    committed: &str,
    has_icon: &dyn Fn(&str) -> bool,
) -> FavoriteRow {
    let entry = &store.entries[index];
    let label = entry.name.clone().unwrap_or_else(|| entry.query.clone());
    FavoriteRow {
        fav_index: index,
        icon: store.resolve_icon(index, has_icon),
        label,
        query: entry.query.clone(),
        symbol: store.query_symbol(&entry.query).map(str::to_string),
        pinned: store.is_pinned(&entry.query),
        active: entry.query == committed,
    }
}

fn history_row(
    store: &FavoritesStore,
    entry: &HistoryEntry,
    has_icon: &dyn Fn(&str) -> bool,
) -> HistoryRow {
    let query = entry.query.as_str();
    HistoryRow {
        age: entry.age,
        icon: store.resolve_query_icon(query, has_icon),
        text: entry.text.clone(),
        query: entry.query.clone(),
        symbol: store.query_symbol(query).map(str::to_string),
        tick: history_tick(entry.age, true),
        registered: store.is_registered(query),
        pinned: store.is_pinned(query),
        current: entry.current,
        enabled: true,
    }
}

fn empty_history_row() -> HistoryRow {
    HistoryRow {
        age: usize::MAX,
        icon: FavoriteIcon::Symbol("-".to_string()),
        text: String::new(),
        query: String::new(),
        symbol: None,
        tick: None,
        registered: false,
        pinned: false,
        current: false,
        enabled: false,
    }
}

fn pin_set_summaries(
    store: &FavoritesStore,
    has_icon: &dyn Fn(&str) -> bool,
) -> Vec<PinSetSummary> {
    let active = store.active_pin_set();
    store
        .pin_sets()
        .iter()
        .enumerate()
        .map(|(index, set)| PinSetSummary {
            index,
            name: set.name.clone(),
            icon: store.resolve_pin_set_icon(index, has_icon),
            symbol: store.pin_set_symbol(index).map(str::to_string),
            active: index == active,
        })
        .collect()
}

fn snapshot(
    store: &FavoritesStore,
    query: &QueryBar,
    has_icon: &dyn Fn(&str) -> bool,
) -> Snapshot {
    let committed = query.committed.as_str();
    let row = |index: usize| favorite_row(store, index, committed, has_icon);
    let slice = query.history_slice();
    let history = slice
        .entries
        .iter()
        .map(|entry| history_row(store, entry, has_icon))
        .collect();
    let home = HomeRow {
        query: store.home_query().to_string(),
        current: committed.to_string(),
        active: store.matches_home(committed),
        empty: store.is_home_empty(),
    };
    Snapshot {
        home,
        pin_sets: pin_set_summaries(store, has_icon),
        active_pin_set: store.active_pin_set(),
        pinned: store.pinned_indices().into_iter().map(row).collect(),
        favorites: store.unpinned_indices().into_iter().map(row).collect(),
        history_base: slice.base_age,
        history_scroll: slice.scroll_age,
        history_total: slice.total_loaded,
        history_has_older: slice.has_older,
        history,
    }
}

fn history_rows(
    snapshot: &Snapshot,
    alloc: &PaneAllocation,
) -> Vec<HistoryRow> {
    let visible = alloc.history_rows;
    let max_scroll = snapshot.history_total.saturating_sub(visible);
    let scroll = snapshot.history_scroll.min(max_scroll);
    let offset = scroll.saturating_sub(snapshot.history_base);
    let available = snapshot.history.len().saturating_sub(offset);
    let count = visible.min(available);
    let mut rows = snapshot.history[offset..offset + count].to_vec();
    rows.resize_with(visible, empty_history_row);
    rows
}

fn text_icon(text: &str) -> gtk::Widget {
    gtk::Label::new(Some(text)).upcast()
}

fn theme_icon(name: &str) -> gtk::Widget {
    let image = gtk::Image::from_icon_name(name);
    image.set_pixel_size(IDENTICON_SIZE);
    image.upcast()
}

fn icon_widget(icon: &FavoriteIcon) -> gtk::Widget {
    match icon {
        FavoriteIcon::Theme(name) => theme_icon(name),
        FavoriteIcon::Symbol(symbol) => text_icon(symbol),
        FavoriteIcon::Auto(identicon) => {
            let slot = gtk::CenterBox::new();
            let widget = identicon_widget(*identicon, IDENTICON_SIZE);
            slot.set_center_widget(Some(&widget));
            slot.upcast()
        }
    }
}

fn sized_history_base(icon: &FavoriteIcon) -> gtk::Widget {
    let base = icon_widget(icon);
    base.set_size_request(IDENTICON_SIZE, IDENTICON_SIZE);
    if let Some(label) = base.downcast_ref::<gtk::Label>() {
        label.set_halign(gtk::Align::Center);
        label.set_valign(gtk::Align::Center);
    }
    base
}

fn history_icon_widget(row: &HistoryRow) -> gtk::Widget {
    if !row.enabled {
        return text_icon("-");
    }
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&sized_history_base(&row.icon)));
    if row.registered {
        overlay.add_overlay(&fav_corner_badge(IDENTICON_SIZE));
    }
    let frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    frame.add_css_class(HISTORY_FRAME);
    set_class(&frame, HISTORY_CURRENT, row.current);
    frame.append(&overlay);
    let slot = gtk::CenterBox::new();
    slot.set_center_widget(Some(&frame));
    slot.upcast()
}

fn row_button(
    icon: &gtk::Widget,
    text: &str,
    tooltip: &str,
    expanded: bool,
) -> gtk::Button {
    icon.set_size_request(ICON_WIDTH, -1);
    let label = gtk::Label::new(Some(text));
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_visible(expanded);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(icon);
    content.append(&label);
    let button = gtk::Button::new();
    button.set_focus_on_click(false);
    button.add_css_class("flat");
    button.add_css_class("left-pane-row");
    button.set_child(Some(&content));
    button.set_size_request(-1, ROW_HEIGHT);
    button.set_tooltip_text(Some(tooltip));
    button
}

fn open_menu(
    panel: &Panel,
    gesture: &gtk::GestureClick,
    x: f64,
    y: f64,
    build: &dyn Fn(&gtk::Widget) -> gtk::Box,
) {
    gesture.set_state(gtk::EventSequenceState::Claimed);
    let Some(anchor) = gesture.widget() else {
        return;
    };
    panel.open(&anchor, x, y, &build(&anchor));
}

fn context_menu(
    widget: &impl IsA<gtk::Widget>,
    ctx: &Ctx,
    build: impl Fn(&gtk::Widget) -> gtk::Box + 'static,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    let panel = ctx.panel.clone();
    let pressed = move |gesture: &gtk::GestureClick, _, x, y| {
        open_menu(&panel, gesture, x, y, &build)
    };
    click.connect_pressed(pressed);
    widget.add_controller(click);
}

fn menu_box() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 4)
}

fn menu_item(menu: &gtk::Box, ctx: &Ctx, label: &str, msg: Msg, on: bool) {
    let button = ctx.panel.button(label, &ctx.tx, msg);
    button.set_sensitive(on);
    menu.append(&button);
}

fn pin_msg(row: &FavoriteRow) -> Msg {
    match row.pinned {
        true => Msg::UnpinFavorite(row.fav_index),
        false => Msg::PinFavorite(row.fav_index, None),
    }
}

pub fn favorite_menu(ctx: &Ctx, row: &FavoriteRow, expanded: bool) -> gtk::Box {
    let menu = menu_box();
    let index = row.fav_index;
    let pin_label = match row.pinned {
        true => "ピン留めを外す",
        false => "ピン留めする",
    };
    menu_item(&menu, ctx, pin_label, pin_msg(row), true);
    let rename = Msg::StartRenameFavorite(index);
    if expanded {
        menu_item(&menu, ctx, "名前を編集", rename, true);
    }
    let icon = Msg::OpenIconPicker(index);
    menu_item(&menu, ctx, "アイコンを変更", icon, true);
    let home = Msg::SetHome(row.query.clone());
    menu_item(&menu, ctx, "ホームに設定", home, true);
    let remove = Msg::RemoveFavorite(index);
    menu_item(&menu, ctx, "お気に入りから削除", remove, true);
    menu
}

pub fn history_menu(ctx: &Ctx, row: &HistoryRow) -> gtk::Box {
    let menu = menu_box();
    let register = Msg::RegisterFavorite(row.query.clone(), None);
    menu_item(&menu, ctx, "お気に入りに登録", register, !row.registered);
    let pin = Msg::RegisterFavorite(row.query.clone(), Some(usize::MAX));
    menu_item(&menu, ctx, "ピン留めする", pin, !row.pinned);
    let icon = Msg::OpenHistoryIconPicker(row.query.clone());
    menu_item(&menu, ctx, "アイコンを変更", icon, true);
    let home = Msg::SetHome(row.query.clone());
    menu_item(&menu, ctx, "ホームに設定", home, true);
    menu
}

pub fn home_menu(ctx: &Ctx, home: &HomeRow) -> gtk::Box {
    let menu = menu_box();
    let current = Msg::SetHome(home.current.clone());
    menu_item(&menu, ctx, "現在のクエリを設定", current, !home.active);
    let empty = Msg::SetHome(String::new());
    menu_item(&menu, ctx, "ホームを空に戻す", empty, !home.empty);
    menu
}

fn area_expand_label(
    area: PaneArea,
    focused: Option<PaneArea>,
) -> &'static str {
    if focused == Some(area) {
        return "元の高さに戻す";
    }
    match area {
        PaneArea::Pinned => "ピン留めを広げる",
        PaneArea::Favorites => "お気に入りを広げる",
        PaneArea::History => "履歴を広げる",
    }
}

pub fn append_area_menu(
    menu: &gtk::Box,
    ctx: &Ctx,
    area: PaneArea,
    focused: Option<PaneArea>,
    can_expand: bool,
    custom_split: bool,
) {
    if menu.first_child().is_some() {
        menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    let label = area_expand_label(area, focused);
    let can_toggle = can_expand || focused == Some(area);
    let toggle = Msg::TogglePaneFocus(area);
    menu_item(menu, ctx, label, toggle, can_toggle);
    let reset = Msg::SetLeftPaneSplit(PaneSplit::default());
    menu_item(menu, ctx, "配分をリセット", reset, custom_split);
}

pub fn append_pin_set_menu(
    menu: &gtk::Box,
    ctx: &Ctx,
    sets: &[PinSetSummary],
    expanded: bool,
    show_headers: bool,
) {
    if !sets.is_empty() && menu.first_child().is_some() {
        menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    for set in sets {
        let label = match set.active {
            true => format!("✓ {}", set.name),
            false => set.name.clone(),
        };
        let msg = Msg::SelectPinSet(set.index);
        menu_item(menu, ctx, &label, msg, !set.active);
    }
    if !sets.is_empty() {
        menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    menu_item(menu, ctx, "新しいセットを作成", Msg::CreatePinSet, true);
    if expanded && show_headers {
        menu_item(menu, ctx, "セット名を変更", Msg::StartRenamePinSet, true);
    }
    menu_item(menu, ctx, "アイコンを変更", Msg::OpenPinSetIconPicker, true);
    let active = sets.iter().find(|s| s.active).map_or(0, |s| s.index);
    let can_delete = sets.len() > 1;
    let del = Msg::DeletePinSet(active);
    menu_item(menu, ctx, "このセットを削除", del, can_delete);
}

pub fn pin_set_menu(
    ctx: &Ctx,
    sets: &[PinSetSummary],
    expanded: bool,
    show_headers: bool,
) -> gtk::Box {
    let menu = menu_box();
    append_pin_set_menu(&menu, ctx, sets, expanded, show_headers);
    menu
}

pub fn area_menu(
    ctx: &Ctx,
    area: PaneArea,
    focused: Option<PaneArea>,
    can_expand: bool,
    custom_split: bool,
) -> gtk::Box {
    let menu = menu_box();
    append_area_menu(&menu, ctx, area, focused, can_expand, custom_split);
    menu
}

fn choose_candidate(
    panel: &Panel,
    entry: &gtk::Entry,
    syncing: &Cell<bool>,
    text: &str,
) {
    panel.close();
    syncing.set(true);
    entry.set_text(text);
    syncing.set(false);
    entry.grab_focus_without_selecting();
    entry.set_position(-1);
}

fn candidate_button(
    ctx: &Ctx,
    entry: &gtk::Entry,
    syncing: &Rc<Cell<bool>>,
    candidate: &str,
) -> gtk::Button {
    let button = gtk::Button::with_label(candidate);
    button.set_focus_on_click(false);
    button.add_css_class("flat");
    let (panel, target, guard) =
        (ctx.panel.clone(), entry.clone(), syncing.clone());
    let text = candidate.to_string();
    button.connect_clicked(move |_| {
        choose_candidate(&panel, &target, &guard, &text)
    });
    button
}

#[derive(Clone)]
struct Renamer {
    inner: Weak<Inner>,
    index: usize,
    entry: gtk::Entry,
}

impl Renamer {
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
        let msg = Msg::RenameFavorite(self.index, self.entry.text().into());
        if save {
            inner.ctx.tx.emit(msg);
        } else {
            inner.render();
        }
    }

    fn watch(&self) {
        let renamer = self.clone();
        self.entry.connect_activate(move |_| renamer.finish(true));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let renamer = self.clone();
        keys.connect_key_pressed(move |_, key, _, _| renamer.key(key));
        self.entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let renamer = self.clone();
        focus.connect_leave(move |_| renamer.finish(true));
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

pub(crate) fn paint_header_band(
    cr: &gtk::cairo::Context,
    width: i32,
    height: i32,
    corners: HeaderCorners,
) {
    if width <= 0 || height <= 0 {
        return;
    }
    let w = f64::from(width);
    let h = f64::from(height);
    let c = f64::from(HEADER_CORNER).min(w / 2.0).min(h / 2.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, HEADER_BAND_ALPHA);
    fill_header_rect(cr, c, 0.0, w - 2.0 * c, h);
    fill_header_rect(cr, 0.0, c, c, h - 2.0 * c);
    fill_header_rect(cr, w - c, c, c, h - 2.0 * c);
    paint_corner_pair(cr, w, c, 0.0, corners.top);
    paint_corner_pair(cr, w, c, h - c, corners.bottom);
}

fn header_bg(corner: Rc<Cell<HeaderCorners>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.add_css_class("left-pane-header-bg");
    area.set_can_target(false);
    area.set_hexpand(true);
    area.set_vexpand(true);
    let draw = move |_: &gtk::DrawingArea, cr: &gtk::cairo::Context, w, h| {
        paint_header_band(cr, w, h, corner.get());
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

fn set_header_icon(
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
struct AreaHeader {
    root: gtk::Overlay,
    button: gtk::Button,
    icon_slot: gtk::CenterBox,
    shown_icon: RefCell<Option<PinSetIcon>>,
    label: gtk::Label,
    badge: gtk::Label,
    prev_arrow: Option<gtk::Button>,
    next_arrow: Option<gtk::Button>,
    bg: gtk::DrawingArea,
    corner: Rc<Cell<HeaderCorners>>,
    bottom_line: gtk::Separator,
}

impl AreaHeader {
    fn new(name: &str, icon_name: &str, title: &str, arrows: bool) -> Self {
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
struct PinSetRenameRow {
    root: gtk::Box,
    icon_slot: gtk::CenterBox,
    shown_icon: RefCell<Option<PinSetIcon>>,
    entry: gtk::Entry,
}

impl PinSetRenameRow {
    fn new() -> Self {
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

struct BoundarySpec<'a> {
    name: &'a str,
    draggable: bool,
    has_upper: bool,
    has_lower: bool,
    header: Option<&'a AreaHeader>,
    rename_row: Option<&'a gtk::Box>,
}

#[derive(Clone)]
struct Separator {
    root: gtk::Overlay,
    upper: Option<gtk::Button>,
    lower: Option<gtk::Button>,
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

fn peak_bounds(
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
    fn new(spec: BoundarySpec<'_>) -> Self {
        build_boundary(spec)
    }
}

fn fixed_chrome_height(show_headers: bool) -> i32 {
    let base = 6 * PEAK_HEIGHT + 4 * LINE_HEIGHT + DROP_STRIP;
    if !show_headers {
        return base;
    }
    base + 3 * (HEADER_HEIGHT + LINE_HEIGHT)
}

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

fn set_peak(button: Option<&gtk::Button>, visible: bool) {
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

fn highlight(motion: &gtk::DropControllerMotion, on: bool) {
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

fn end_flash(weak: &Weak<Inner>, fav_index: usize) {
    let Some(inner) = weak.upgrade() else {
        return;
    };
    if inner.flash.get() == Some(fav_index) {
        inner.flash.set(None);
        inner.render();
    }
}

fn child_index_at(container: &gtk::Box, x: f64, y: f64) -> Option<usize> {
    let picked = container.pick(x, y, gtk::PickFlags::DEFAULT)?;
    if picked.is::<gtk::Text>() {
        return None;
    }
    let root = container.upcast_ref::<gtk::Widget>();
    let row = ancestor(&picked, |w| w.parent().as_ref() == Some(root))?;
    let mut index = 0usize;
    let mut child = container.first_child();
    while let Some(node) = child {
        if node == row {
            return Some(index);
        }
        index += 1;
        child = node.next_sibling();
    }
    None
}

fn nth_child(container: &gtk::Box, index: usize) -> Option<gtk::Widget> {
    let mut current = container.first_child();
    for _ in 0..index {
        current = current?.next_sibling();
    }
    current
}

fn settle_on_idle(weak: Weak<Inner>) {
    glib::idle_add_local_once(move || {
        if let Some(inner) = weak.upgrade().filter(|i| i.home_editing.get()) {
            inner.settle_home_edit();
        }
    });
}

fn sync_flash(
    area: &gtk::Box,
    rows: &[(usize, FavoriteRow)],
    flash: Option<usize>,
) {
    let mut child = area.first_child();
    for (_, row) in rows {
        let Some(widget) = child else {
            break;
        };
        set_class(&widget, FLASHING, flash == Some(row.fav_index));
        child = widget.next_sibling();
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
    ctx: Ctx,
    root: gtk::Box,
    home: gtk::Box,
    home_icon: gtk::Button,
    home_label: gtk::Label,
    home_entry: gtk::Entry,
    home_editing: Cell<bool>,
    home_syncing: Rc<Cell<bool>>,
    home_query: RefCell<String>,
    home_row: RefCell<HomeRow>,
    scroller: gtk::ScrolledWindow,
    pinned_header: AreaHeader,
    pin_set_rename: PinSetRenameRow,
    fav_header: AreaHeader,
    history_header: AreaHeader,
    pinned: gtk::Box,
    favorites: gtk::Box,
    history: gtk::Box,
    history_scale: gtk::DrawingArea,
    history_ticks: Rc<RefCell<Vec<Option<HistoryTick>>>>,
    top: Separator,
    middle: Separator,
    bottom: Separator,
    foot: Separator,
    focused: Cell<Option<PaneArea>>,
    split: Cell<PaneSplit>,
    show_headers: Cell<bool>,
    drag: Cell<Option<DragState>>,
    requested_history: Cell<Option<(usize, usize)>>,
    expanded: Cell<bool>,
    pinned_offset: Cell<usize>,
    fav_offset: Cell<usize>,
    reveal: Cell<Option<usize>>,
    flash: Cell<Option<usize>>,
    renaming: Cell<Option<usize>>,
    rename_entry: RefCell<Option<gtk::Entry>>,
    pin_set_renaming: Cell<Option<usize>>,
    shown_pin_set: Cell<usize>,
    height: Cell<i32>,
    edge_scrolled: Cell<Option<Instant>>,
    edge_target: Cell<Option<(bool, isize)>>,
    edge_timer: Cell<bool>,
    snapshot: RefCell<Option<Snapshot>>,
    shown_home: RefCell<Option<(HomeRow, bool)>>,
    shown_pinned: RefCell<Option<AreaKey>>,
    shown_favorites: RefCell<Option<AreaKey>>,
    shown_history: RefCell<Option<HistoryKey>>,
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
        inner.ctx.tx.emit(Msg::StepPinSet(delta));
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

    fn connect_home(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.home_icon.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                let query = inner.home_query.borrow().clone();
                inner.ctx.tx.emit(Msg::SetQuery(query));
            }
        });
        let weak = Rc::downgrade(self);
        let click = gtk::GestureClick::new();
        click.connect_released(move |_, _, _, _| {
            if let Some(inner) = weak.upgrade() {
                inner.begin_home_edit();
            }
        });
        self.home_label.add_controller(click);
        self.connect_home_entry();
        let weak = Rc::downgrade(self);
        context_menu(&self.home, &self.ctx, move |_| {
            let Some(inner) = weak.upgrade() else {
                return menu_box();
            };
            let menu = home_menu(&inner.ctx, &inner.home_row.borrow());
            menu
        });
        dnd::drop_target(&self.home, &self.ctx.tx, || Zone::Home);
        let motion = gtk::DropControllerMotion::new();
        motion.connect_enter(|m, _, _| highlight(m, true));
        motion.connect_leave(|m| highlight(m, false));
        self.home.add_controller(motion);
    }

    fn connect_home_entry(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.home_entry.connect_changed(move |_| {
            if let Some(inner) = weak.upgrade() {
                if !inner.home_syncing.get() {
                    inner.show_home_candidates();
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.home_entry.connect_activate(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.finish_home_edit(true);
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| match weak.upgrade() {
            Some(inner) => inner.home_key(key),
            None => glib::Propagation::Proceed,
        });
        self.home_entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| settle_on_idle(weak.clone()));
        self.home_entry.add_controller(focus);
        let weak = Rc::downgrade(self);
        self.ctx
            .panel
            .on_close(move || settle_on_idle(weak.clone()));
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

    fn begin_home_edit(self: &Rc<Self>) {
        if self.home_editing.get() || !self.expanded.get() {
            return;
        }
        self.home_syncing.set(true);
        self.home_entry.set_text(&self.home_label.text());
        self.home_syncing.set(false);
        set_class(&self.home_entry, ENTRY_ERROR, false);
        self.home_label.set_visible(false);
        self.home_entry.set_visible(true);
        self.home_editing.set(true);
        self.home_entry.grab_focus_without_selecting();
        self.home_entry.set_position(-1);
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(inner) = weak.upgrade() {
                inner.show_home_candidates();
            }
        });
    }

    fn show_home_candidates(&self) {
        if !self.home_editing.get() {
            return;
        }
        let candidates = self.ctx.db.panel_candidates(&self.home_entry.text());
        if candidates.is_empty() {
            self.ctx.panel.close();
            return;
        }
        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for candidate in &candidates {
            let button = candidate_button(
                &self.ctx,
                &self.home_entry,
                &self.home_syncing,
                candidate,
            );
            list.append(&button);
        }
        let scroller = scrolled(&list, false);
        scroller.set_propagate_natural_height(true);
        scroller.set_max_content_height(200);
        scroller.set_size_request(240, -1);
        let x = f64::from(ICON_WIDTH + 10);
        let y = f64::from(self.home.height().max(ROW_HEIGHT));
        self.ctx.panel.open_passive(&self.home, x, y, &scroller);
    }

    fn home_key(self: &Rc<Self>, key: gdk::Key) -> glib::Propagation {
        if key != gdk::Key::Escape || !self.home_editing.get() {
            return glib::Propagation::Proceed;
        }
        self.finish_home_edit(false);
        glib::Propagation::Stop
    }

    fn settle_home_edit(self: &Rc<Self>) {
        if focused_within(&self.home_entry) || self.ctx.panel.is_open() {
            return;
        }
        self.finish_home_edit(true);
    }

    fn cancel_home_edit(&self) {
        if !self.home_editing.get() {
            return;
        }
        self.home_editing.set(false);
        self.home_entry.set_visible(false);
        set_class(&self.home_entry, ENTRY_ERROR, false);
        self.home_label.set_visible(self.expanded.get());
        self.ctx.panel.close();
    }

    fn finish_home_edit(self: &Rc<Self>, save: bool) {
        if !self.home_editing.get() {
            return;
        }
        let text = self.home_entry.text().to_string();
        let invalid = save && validate(normalized(&text)).is_err();
        set_class(&self.home_entry, ENTRY_ERROR, invalid);
        if invalid {
            return;
        }
        self.cancel_home_edit();
        if save {
            self.ctx.tx.emit(Msg::SetHome(text));
        } else {
            self.shown_home.take();
            self.render();
        }
    }

    fn finish_pending_rename(&self) {
        let Some(index) = self.renaming.take() else {
            return;
        };
        let entry = self.rename_entry.borrow_mut().take();
        if let Some(entry) = entry {
            let msg = Msg::RenameFavorite(index, entry.text().into());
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
            self.ctx.tx.emit(Msg::StepPinSet(delta));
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
            self.ctx.tx.emit(Msg::RenamePinSet(index, text));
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
            self.ctx.tx.emit(Msg::SetLeftPaneSplit(split));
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
        self.ctx.tx.emit(Msg::ScrollHistory(delta, rows));
    }

    fn wheel_history(&self, dy: f64) -> glib::Propagation {
        if dy == 0.0 {
            return glib::Propagation::Proceed;
        }
        let delta = if dy > 0.0 { 1 } else { -1 };
        self.step_history(delta);
        glib::Propagation::Stop
    }

    fn symbol_of(&self, fav_index: usize) -> Option<String> {
        let snapshot = self.snapshot.borrow();
        let all = snapshot
            .iter()
            .flat_map(|s| s.pinned.iter().chain(&s.favorites));
        let mut rows = all.filter(|row| row.fav_index == fav_index);
        rows.find_map(|row| row.symbol.clone())
    }

    fn query_of(&self, fav_index: usize) -> String {
        let snapshot = self.snapshot.borrow();
        let all = snapshot
            .iter()
            .flat_map(|s| s.pinned.iter().chain(&s.favorites));
        let mut rows = all.filter(|row| row.fav_index == fav_index);
        rows.find_map(|row| Some(row.query.clone()))
            .unwrap_or_default()
    }

    fn row_widget(&self, fav_index: usize) -> Option<gtk::Widget> {
        let find = |area: &gtk::Box, shown: &RefCell<Option<AreaKey>>| {
            let borrowed = shown.borrow();
            let pos = borrowed
                .as_ref()?
                .rows
                .iter()
                .position(|(_, row)| row.fav_index == fav_index)?;
            nth_child(area, pos)
        };
        find(&self.pinned, &self.shown_pinned)
            .or_else(|| find(&self.favorites, &self.shown_favorites))
    }

    fn history_symbol_of(&self, query: &str) -> Option<String> {
        let snapshot = self.snapshot.borrow();
        let mut rows = snapshot
            .iter()
            .flat_map(|s| &s.history)
            .filter(|row| row.query == query);
        rows.find_map(|row| row.symbol.clone())
    }

    fn history_row_widget(&self, query: &str) -> Option<gtk::Widget> {
        let shown = self.shown_history.borrow();
        let pos = shown
            .as_ref()?
            .0
            .iter()
            .position(|row| row.enabled && row.query == query)?;
        nth_child(&self.history, pos)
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

    fn render_home(&self, home: &HomeRow) {
        let expanded = self.expanded.get();
        let key = (home.clone(), expanded);
        if self.home_editing.get() || !replaced(&self.shown_home, key) {
            return;
        }
        self.home_row.replace(home.clone());
        self.home_query.replace(home.query.clone());
        set_class(&self.home, ACTIVE, home.active);
        self.home.set_tooltip_text(Some(&home.query));
        self.home_label.set_text(&home.query);
        self.home_label.set_visible(expanded);
        self.home_entry.set_visible(false);
    }

    fn render_area(
        self: &Rc<Self>,
        pinned: bool,
        rows: Vec<(usize, FavoriteRow)>,
    ) {
        let key = AreaKey {
            rows,
            expanded: self.expanded.get(),
            renaming: self.renaming.get(),
        };
        let shown = match pinned {
            true => &self.shown_pinned,
            false => &self.shown_favorites,
        };
        let area = self.area(pinned);
        if replaced(shown, key.clone()) {
            clear(area);
            for (slot, row) in &key.rows {
                let slot = pinned.then_some(*slot);
                let widget = self.favorite_widget(row, slot);
                area.append(&widget);
            }
        }
        sync_flash(area, &key.rows, self.flash.get());
    }

    fn favorite_widget(
        self: &Rc<Self>,
        row: &FavoriteRow,
        slot: Option<usize>,
    ) -> gtk::Widget {
        let expanded = self.expanded.get();
        if expanded && self.renaming.get() == Some(row.fav_index) {
            return self.rename_widget(row);
        }
        let icon = icon_widget(&row.icon);
        let button = row_button(&icon, &row.label, &row.query, expanded);
        set_class(&button, ACTIVE, row.active);
        let flashing = self.flash.get() == Some(row.fav_index);
        set_class(&button, FLASHING, flashing);
        on_click(&button, &self.ctx.tx, Msg::SetQuery(row.query.clone()));
        if slot.is_some() {
            let zone = Zone::Pinned(slot);
            dnd::drop_target(&button, &self.ctx.tx, move || zone.clone());
        }
        let area = match slot.is_some() {
            true => PaneArea::Pinned,
            false => PaneArea::Favorites,
        };
        let (ctx, data, weak) =
            (self.ctx.clone(), row.clone(), Rc::downgrade(self));
        let menu = move |_: &gtk::Widget| {
            let box_ = favorite_menu(&ctx, &data, expanded);
            if area == PaneArea::Pinned {
                append_pin_set_menu_from_if_hidden(&weak, &box_);
            }
            append_area_menu_from(&weak, &box_, area);
            box_
        };
        context_menu(&button, &self.ctx, menu);
        button.upcast()
    }

    fn rename_widget(self: &Rc<Self>, row: &FavoriteRow) -> gtk::Widget {
        let entry = gtk::Entry::new();
        entry.set_text(&row.label);
        entry.set_width_chars(1);
        entry.set_hexpand(true);
        let icon = icon_widget(&row.icon);
        icon.set_size_request(ICON_WIDTH, -1);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.set_size_request(-1, ROW_HEIGHT);
        content.append(&icon);
        content.append(&entry);
        let renamer = Renamer {
            inner: Rc::downgrade(self),
            index: row.fav_index,
            entry: entry.clone(),
        };
        renamer.watch();
        self.rename_entry.replace(Some(entry));
        content.upcast()
    }

    fn ensure_history_loaded(
        &self,
        snapshot: &Snapshot,
        alloc: &PaneAllocation,
    ) {
        let need = snapshot.history_scroll + alloc.history_rows;
        if need <= snapshot.history_total || !snapshot.history_has_older {
            self.requested_history.set(None);
            return;
        }
        let req = (snapshot.history_total, alloc.history_rows);
        if self.requested_history.get() != Some(req) {
            self.requested_history.set(Some(req));
            self.ctx.tx.emit(Msg::ScrollHistory(0, alloc.history_rows));
        }
    }

    fn render_history(
        self: &Rc<Self>,
        snapshot: &Snapshot,
        alloc: &PaneAllocation,
    ) {
        self.ensure_history_loaded(snapshot, alloc);
        let rows = history_rows(snapshot, alloc);
        let key = (rows, self.expanded.get());
        if !replaced(&self.shown_history, key.clone()) {
            return;
        }
        let ticks: Vec<_> = key.0.iter().map(|row| row.tick).collect();
        self.history_ticks.replace(ticks);
        self.history_scale.queue_draw();
        clear(&self.history);
        for row in &key.0 {
            let widget = self.history_widget(row, key.1);
            self.history.append(&widget);
        }
    }

    fn connect_history_actions(
        &self,
        button: &gtk::Button,
        age: usize,
        query: &str,
    ) {
        let suppressed = Rc::new(Cell::new(false));
        let long_press = gtk::GestureLongPress::new();
        long_press.set_button(gdk::BUTTON_PRIMARY);
        let (tx, fav_query, flag) =
            (self.ctx.tx.clone(), query.to_string(), suppressed.clone());
        long_press.connect_pressed(move |gesture, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            flag.set(true);
            tx.emit(Msg::ToggleFavorite(fav_query.clone()));
        });
        button.add_controller(long_press);
        let tx = self.ctx.tx.clone();
        button.connect_clicked(move |_| {
            if suppressed.replace(false) {
                return;
            }
            tx.emit(Msg::SelectHistory(age));
        });
    }

    fn history_widget(
        self: &Rc<Self>,
        row: &HistoryRow,
        expanded: bool,
    ) -> gtk::Button {
        let icon = history_icon_widget(row);
        let tip = match row.enabled {
            true => row.text.as_str(),
            false => "履歴はありません",
        };
        let button = row_button(&icon, &row.text, tip, expanded);
        button.set_sensitive(row.enabled);
        if let Some(tick) = row.tick {
            button.add_css_class(tick.css_class());
        }
        if row.current {
            button.set_widget_name("left-pane-current");
            set_class(&button, ACTIVE, true);
        }
        if !row.enabled {
            return button;
        }
        self.connect_history_actions(&button, row.age, &row.query);
        let (ctx, data, weak) =
            (self.ctx.clone(), row.clone(), Rc::downgrade(self));
        let menu = move |_: &gtk::Widget| {
            let box_ = history_menu(&ctx, &data);
            append_area_menu_from(&weak, &box_, PaneArea::History);
            box_
        };
        context_menu(&button, &self.ctx, menu);
        button
    }

    fn render_peaks(&self, snapshot: &Snapshot, alloc: &PaneAllocation) {
        let max_scroll =
            snapshot.history_total.saturating_sub(alloc.history_rows);
        let history_scroll = snapshot.history_scroll.min(max_scroll);
        let peaks = separator_peaks(PeakInput {
            pinned_offset: self.pinned_offset.get(),
            pinned_shown: alloc.pinned_rows,
            pinned_total: snapshot.pinned.len(),
            fav_offset: self.fav_offset.get(),
            fav_shown: alloc.fav_rows,
            fav_total: snapshot.favorites.len(),
            history_scroll,
            history_shown: alloc.history_rows,
            history_total: snapshot.history_total,
            history_has_older: snapshot.history_has_older,
        });
        set_peak(self.top.lower.as_ref(), peaks.pinned_above);
        set_peak(self.middle.upper.as_ref(), peaks.pinned_below);
        set_peak(self.middle.lower.as_ref(), peaks.fav_above);
        set_peak(self.bottom.upper.as_ref(), peaks.fav_below);
        set_peak(self.bottom.lower.as_ref(), peaks.history_above);
        set_peak(self.foot.upper.as_ref(), peaks.history_below);
    }
}

fn history_with_scale(
    history: &gtk::Box,
    scale: &gtk::DrawingArea,
) -> gtk::Overlay {
    let wrap = gtk::Overlay::new();
    wrap.set_child(Some(history));
    wrap.add_overlay(scale);
    wrap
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
        let home = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        home.set_widget_name("left-pane-home");
        home.add_css_class("left-pane-row");
        home.set_size_request(-1, ROW_HEIGHT);
        let home_icon = gtk::Button::from_icon_name(HOME_ICON);
        home_icon.set_focus_on_click(false);
        home_icon.add_css_class("flat");
        home_icon.add_css_class("left-pane-icon-btn");
        home_icon.set_size_request(ICON_WIDTH, ROW_HEIGHT);
        let home_label = gtk::Label::new(None);
        home_label.set_widget_name("left-pane-home-label");
        home_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        home_label.set_xalign(0.0);
        home_label.set_hexpand(true);
        home_label.set_visible(false);
        let home_entry = gtk::Entry::new();
        home_entry.set_widget_name("left-pane-home-entry");
        home_entry.set_width_chars(1);
        home_entry.set_hexpand(true);
        home_entry.set_visible(false);
        home.append(&home_icon);
        home.append(&home_label);
        home.append(&home_entry);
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
        root.append(&home);
        root.append(&scroller);
        let default_home = HomeRow {
            query: String::new(),
            current: String::new(),
            active: false,
            empty: true,
        };
        let inner = Inner {
            ctx: ctx.clone(),
            root: root.clone(),
            home,
            home_icon,
            home_label,
            home_entry,
            home_editing: Cell::new(false),
            home_syncing: Rc::new(Cell::new(false)),
            home_query: RefCell::new(String::new()),
            home_row: RefCell::new(default_home),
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use relm4::gtk;
    use relm4::gtk::prelude::{ButtonExt, Cast, WidgetExt};

    use super::{
        area_menu, drag_delta_rows, fixed_chrome_height, header_corners,
        history_rows, paint_header_band, peak_bounds, pin_set_menu,
        pin_set_wheel_delta, snapshot, visible, ActiveDrag, HeaderCornerColor,
        HeaderCorners, HistoryRow, PinSetSummary,
    };
    use crate::app::Msg;
    use crate::model::db::Db;
    use crate::model::favorites::{
        FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
        DEFAULT_PIN_SET_NAME,
    };
    use crate::model::history::HistoryStore;
    use crate::model::identicon::Identicon;
    use crate::model::pane_layout::{
        DragDirections, PaneAllocation, PaneArea, SplitHandle,
    };
    use crate::model::query::{QueryBar, STAR_QUERY};
    use crate::ui::history_scale::HistoryTick;
    use crate::ui::overlay::Panel;
    use crate::ui::Ctx;

    #[test]
    fn snapshot_splits_pinned_favorites_and_history() {
        let mut store = FavoritesStore::detached();
        store.add("project:selector", None).unwrap();
        store.add("status:todo", Some(0)).unwrap();
        store.add("extension:rs", None).unwrap();
        store.set_query_symbol("extension:rs", "♪").unwrap();
        store.set_query_symbol("status:done", "★").unwrap();
        store.set_name(0, "Selector").unwrap();
        let history = HistoryStore::in_memory("status:done");
        let mut query = QueryBar::with_history(history, "").unwrap();
        assert!(query.submit("status:todo").unwrap());
        let has_icon = |_: &str| false;
        let shot = snapshot(&store, &query, &has_icon);

        assert!(shot.home.empty && !shot.home.active);
        assert_eq!(shot.home.query, STAR_QUERY);
        let pinned: Vec<usize> =
            shot.pinned.iter().map(|r| r.fav_index).collect();
        assert_eq!(pinned, [1]);
        assert!(shot.pinned[0].active && shot.pinned[0].pinned);
        assert_eq!(shot.favorites[0].label, "Selector");
        assert_eq!(
            shot.favorites[0].icon,
            FavoriteIcon::Auto(Identicon::for_query("project:selector"))
        );
        let symbol = FavoriteIcon::Symbol("♪".to_string());
        assert_eq!(shot.favorites[1].icon, symbol);
        assert_eq!(shot.favorites[1].symbol.as_deref(), Some("♪"));

        assert_eq!(shot.history.len(), 3);
        let cur = &shot.history[0];
        assert!(cur.current && cur.registered && cur.pinned);
        assert_eq!(cur.query, "status:todo");
        assert_eq!(shot.history[1].query, STAR_QUERY);
        assert_eq!(shot.history[2].query, "status:done");
        assert!(!shot.history[2].registered);
        assert_eq!(shot.history[2].icon, FavoriteIcon::Symbol("★".into()));
        assert_eq!(shot.history[2].symbol.as_deref(), Some("★"));
        assert!(!shot.history_has_older);
        let ticks: Vec<_> = shot.history.iter().map(|row| row.tick).collect();
        assert_eq!(
            ticks,
            [Some(HistoryTick::Medium), None, Some(HistoryTick::Minor)]
        );
    }

    #[test]
    fn visible_clamps_the_offset_and_keeps_area_slots() {
        let mut store = FavoritesStore::detached();
        for query in ["a:1", "b:2", "c:3", "d:4"] {
            store.add(query, None).unwrap();
        }
        let query = QueryBar::new(STAR_QUERY);
        let has_icon = |_: &str| false;
        let rows = snapshot(&store, &query, &has_icon).favorites;
        let offset = Cell::new(9);
        let shown = visible(&offset, 3, &rows);
        assert_eq!(offset.get(), 1);
        let slots: Vec<usize> = shown.iter().map(|(slot, _)| *slot).collect();
        assert_eq!(slots, [1, 2, 3]);
        assert_eq!(shown[0].1.query, "b:2");
        assert!(visible(&Cell::new(0), 0, &rows).is_empty());
    }

    fn rows_shape(rows: &[HistoryRow]) -> (Vec<&str>, Vec<bool>, Vec<bool>) {
        let queries = rows.iter().map(|r| r.query.as_str()).collect();
        let current = rows.iter().map(|r| r.current).collect();
        let enabled = rows.iter().map(|r| r.enabled).collect();
        (queries, current, enabled)
    }

    fn rows_ticks(rows: &[HistoryRow]) -> Vec<Option<HistoryTick>> {
        rows.iter().map(|row| row.tick).collect()
    }

    #[test]
    fn history_rows_lists_newest_first_with_scroll_and_pads_bottom() {
        let mut store = FavoritesStore::detached();
        store.add("a:1", None).unwrap();
        store.set_query_symbol("a:1", "♪").unwrap();
        let has_icon = |_: &str| false;
        let alloc = PaneAllocation {
            pinned_rows: 0,
            fav_rows: 1,
            history_rows: 7,
        };

        let mut query = QueryBar::new(STAR_QUERY);
        let single = history_rows(&snapshot(&store, &query, &has_icon), &alloc);
        assert_eq!(
            rows_ticks(&single),
            [
                Some(HistoryTick::Medium),
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );

        assert!(query.submit("a:1").unwrap());
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &alloc);
        assert_eq!(rows.len(), 7);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["a:1", STAR_QUERY, "", "", "", "", ""],
                vec![true, false, false, false, false, false, false],
                vec![true, true, false, false, false, false, false],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Medium),
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
        assert_eq!(rows[0].icon, FavoriteIcon::Symbol("♪".to_string()));
        assert!(rows[0].registered);

        let mut query = QueryBar::new("q:0");
        for i in 1..=10 {
            assert!(query.submit(&format!("q:{i}")).unwrap());
        }
        assert!(query.select_history(3).unwrap());
        let narrow = PaneAllocation {
            pinned_rows: 0,
            fav_rows: 1,
            history_rows: 5,
        };
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["q:10", "q:9", "q:8", "q:7", "q:6"],
                vec![false, false, false, true, false],
                vec![true; 5],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
            ]
        );

        query.scroll_history(2, 5).unwrap();
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["q:8", "q:7", "q:6", "q:5", "q:4"],
                vec![false, true, false, false, false],
                vec![true; 5],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
            ]
        );

        query.scroll_history(4, 5).unwrap();
        let rows = history_rows(&snapshot(&store, &query, &has_icon), &narrow);
        assert_eq!(
            rows_shape(&rows),
            (
                vec!["q:4", "q:3", "q:2", "q:1", "q:0"],
                vec![false; 5],
                vec![true; 5],
            )
        );
        assert_eq!(
            rows_ticks(&rows),
            [
                Some(HistoryTick::Minor),
                None,
                Some(HistoryTick::Medium),
                None,
                Some(HistoryTick::Minor),
            ]
        );
    }

    #[test]
    fn drag_delta_rows_snaps_to_row_height() {
        assert_eq!(drag_delta_rows(0.0), 0);
        assert_eq!(drag_delta_rows(15.0), 0);
        assert_eq!(drag_delta_rows(16.0), 1);
        assert_eq!(drag_delta_rows(32.0), 1);
        assert_eq!(drag_delta_rows(-15.0), 0);
        assert_eq!(drag_delta_rows(-16.0), -1);
        assert_eq!(drag_delta_rows(-32.0), -1);
        assert_eq!(drag_delta_rows(48.0), 2);
        assert_eq!(drag_delta_rows(-48.0), -2);
        assert_eq!(drag_delta_rows(f64::NAN), 0);
    }

    fn menu_labels(menu: &gtk::Box) -> Vec<(String, bool)> {
        let mut items = Vec::new();
        let mut child = menu.first_child();
        while let Some(node) = child {
            if let Some(btn) = node.downcast_ref::<gtk::Button>() {
                let text = btn.label().unwrap_or_default().to_string();
                items.push((text, btn.is_sensitive()));
            }
            child = node.next_sibling();
        }
        items
    }

    fn run_area_menu_cases() {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };

        let pin = area_menu(&ctx, PaneArea::Pinned, None, true, false);
        let exp = vec![
            ("ピン留めを広げる".to_string(), true),
            ("配分をリセット".to_string(), false),
        ];
        assert_eq!(menu_labels(&pin), exp);

        let pin_empty = area_menu(&ctx, PaneArea::Pinned, None, false, false);
        assert!(!menu_labels(&pin_empty)[0].1);

        let fav = area_menu(&ctx, PaneArea::Favorites, None, true, false);
        assert_eq!(menu_labels(&fav)[0].0, "お気に入りを広げる");

        let hist = area_menu(&ctx, PaneArea::History, None, true, false);
        assert_eq!(menu_labels(&hist)[0].0, "履歴を広げる");

        let back = Some(PaneArea::History);
        let focused = area_menu(&ctx, PaneArea::History, back, true, true);
        let exp = vec![
            ("元の高さに戻す".to_string(), true),
            ("配分をリセット".to_string(), true),
        ];
        assert_eq!(menu_labels(&focused), exp);
    }

    #[test]
    fn area_menu_reflects_focus_empty_and_custom_split() {
        crate::on_gtk_thread(run_area_menu_cases);
    }

    #[test]
    fn fixed_chrome_height_tracks_unified_boundaries_and_headers() {
        assert_eq!(fixed_chrome_height(false), 80);
        assert_eq!(fixed_chrome_height(true), 155);
    }

    #[test]
    fn peak_bounds_anchors_upper_and_lower_to_fixed_bands() {
        assert_eq!(peak_bounds(48, 46, true), (4, 0, 40, 10));
        assert_eq!(peak_bounds(48, 46, false), (4, 36, 40, 10));
        assert_eq!(peak_bounds(48, 21, true), (4, 0, 40, 10));
        assert_eq!(peak_bounds(48, 21, false), (4, 11, 40, 10));
        assert_eq!(peak_bounds(240, 36, false), (100, 26, 40, 10));
        assert_eq!(peak_bounds(24, 11, true), (0, 0, 24, 10));
    }

    fn render_band(w: i32, h: i32, corners: HeaderCorners) -> Vec<u8> {
        let fmt = gtk::cairo::Format::ARgb32;
        let mut surface = gtk::cairo::ImageSurface::create(fmt, w, h).unwrap();
        let cr = gtk::cairo::Context::new(&surface).unwrap();
        paint_header_band(&cr, w, h, corners);
        drop(cr);
        surface.flush();
        let bytes = surface.data().unwrap().to_vec();
        bytes
    }

    fn pixel_argb(
        data: &[u8],
        w: usize,
        x: usize,
        y: usize,
    ) -> (u8, u8, u8, u8) {
        let off = (y * w + x) * 4;
        let bytes = [data[off], data[off + 1], data[off + 2], data[off + 3]];
        let val = u32::from_ne_bytes(bytes);
        let a = (val >> 24) as u8;
        let r = (val >> 16) as u8;
        let g = (val >> 8) as u8;
        (a, r, g, val as u8)
    }

    fn is_dark_band(px: (u8, u8, u8, u8)) -> bool {
        (50..=58).contains(&px.0) && px.1 == 0 && px.2 == 0 && px.3 == 0
    }

    fn corners(
        top: HeaderCornerColor,
        bottom: HeaderCornerColor,
    ) -> HeaderCorners {
        HeaderCorners { top, bottom }
    }

    fn expected_px(color: HeaderCornerColor) -> (u8, u8, u8, u8) {
        match color {
            HeaderCornerColor::Cutout => (0, 0, 0, 0),
            HeaderCornerColor::White => (255, 255, 255, 255),
            HeaderCornerColor::Blue => (255, 53, 132, 228),
        }
    }

    fn assert_band_corners(
        data: &[u8],
        top: HeaderCornerColor,
        bottom: HeaderCornerColor,
    ) {
        let top_px = expected_px(top);
        let bot_px = expected_px(bottom);
        for (x, y) in [(1, 1), (46, 1)] {
            let px = pixel_argb(data, 48, x, y);
            assert_eq!(px, top_px);
        }
        for (x, y) in [(1, 22), (46, 22)] {
            let px = pixel_argb(data, 48, x, y);
            assert_eq!(px, bot_px);
        }
        for (x, y) in [(1, 12), (46, 12), (24, 12), (24, 1)] {
            let px = pixel_argb(data, 48, x, y);
            assert!(is_dark_band(px), "at ({x},{y}) got {px:?}");
        }
    }

    #[test]
    fn paint_header_band_paints_top_and_bottom_corner_pairs() {
        let cases = [
            (HeaderCornerColor::Cutout, HeaderCornerColor::Cutout),
            (HeaderCornerColor::White, HeaderCornerColor::White),
            (HeaderCornerColor::Blue, HeaderCornerColor::Blue),
            (HeaderCornerColor::Blue, HeaderCornerColor::Cutout),
            (HeaderCornerColor::Cutout, HeaderCornerColor::Blue),
            (HeaderCornerColor::White, HeaderCornerColor::Blue),
            (HeaderCornerColor::Blue, HeaderCornerColor::White),
        ];
        for (top, bottom) in cases {
            let data = render_band(48, 24, corners(top, bottom));
            assert_band_corners(&data, top, bottom);
        }
    }

    fn drag(handle: SplitHandle, up: bool, down: bool) -> Option<ActiveDrag> {
        let dirs = DragDirections { up, down };
        Some(ActiveDrag { handle, dirs })
    }

    fn assert_corners(
        area: PaneArea,
        focused: Option<PaneArea>,
        active: Option<ActiveDrag>,
        top: HeaderCornerColor,
        bottom: HeaderCornerColor,
    ) {
        let got = header_corners(area, focused, active);
        let want = corners(top, bottom);
        assert_eq!(got, want);
    }

    #[test]
    fn header_corners_overlays_blue_only_on_movable_directions() {
        let pin = PaneArea::Pinned;
        let fav = PaneArea::Favorites;
        let hist = PaneArea::History;
        let cut = HeaderCornerColor::Cutout;
        let white = HeaderCornerColor::White;
        let blue = HeaderCornerColor::Blue;

        assert_corners(pin, None, None, cut, cut);
        let mid_both = drag(SplitHandle::Middle, true, true);
        assert_corners(pin, None, mid_both, cut, cut);
        assert_corners(pin, Some(pin), mid_both, white, white);

        let mid_up = drag(SplitHandle::Middle, true, false);
        let mid_down = drag(SplitHandle::Middle, false, true);
        let mid_none = drag(SplitHandle::Middle, false, false);
        assert_corners(fav, None, mid_up, blue, cut);
        assert_corners(fav, None, mid_down, cut, blue);
        assert_corners(fav, None, mid_both, blue, blue);
        assert_corners(fav, None, mid_none, cut, cut);

        let bot_down = drag(SplitHandle::Bottom, false, true);
        let bot_up = drag(SplitHandle::Bottom, true, false);
        let bot_both = drag(SplitHandle::Bottom, true, true);
        let bot_none = drag(SplitHandle::Bottom, false, false);
        assert_corners(hist, Some(hist), bot_down, white, blue);
        assert_corners(hist, Some(hist), bot_up, blue, white);
        assert_corners(hist, Some(hist), bot_none, white, white);
        assert_corners(hist, Some(hist), bot_both, blue, blue);
        assert_corners(fav, Some(fav), bot_both, white, white);
    }

    #[test]
    fn pin_set_wheel_delta_stops_at_both_ends() {
        assert_eq!(pin_set_wheel_delta(0.0, true, true), None);
        assert_eq!(pin_set_wheel_delta(1.0, false, false), None);
        assert_eq!(pin_set_wheel_delta(-1.0, false, true), None);
        assert_eq!(pin_set_wheel_delta(1.0, false, true), Some(1));
        assert_eq!(pin_set_wheel_delta(-1.0, true, false), Some(-1));
        assert_eq!(pin_set_wheel_delta(1.0, true, false), None);
    }

    #[test]
    fn snapshot_tracks_pin_sets_active_index_and_icons() {
        let mut store = FavoritesStore::detached();
        store.add("a:1", Some(0)).unwrap();
        store.add("b:2", None).unwrap();
        assert_eq!(store.create_pin_set().unwrap(), 1);
        store.pin_at(1, None).unwrap();
        store.set_pin_set_theme_icon(0, "folder-symbolic").unwrap();
        store.set_pin_set_symbol(1, "🔥").unwrap();

        let query = QueryBar::new(STAR_QUERY);
        let has_icon = |name: &str| name == "folder-symbolic";
        let shot = snapshot(&store, &query, &has_icon);
        assert_eq!(shot.active_pin_set, 1);
        assert_eq!(shot.pin_sets.len(), 2);
        assert_eq!(shot.pin_sets[0].name, DEFAULT_PIN_SET_NAME);
        assert_eq!(
            shot.pin_sets[0].icon,
            PinSetIcon::Theme("folder-symbolic".to_string())
        );
        assert!(!shot.pin_sets[0].active);
        assert_eq!(shot.pin_sets[1].icon, PinSetIcon::Symbol("🔥".into()));
        assert!(shot.pin_sets[1].active);
        assert_eq!(shot.pinned.len(), 1);
        assert_eq!(shot.pinned[0].query, "b:2");
        assert_eq!(shot.favorites.len(), 1);
        assert_eq!(shot.favorites[0].query, "a:1");
    }

    fn summary(index: usize, name: &str, active: bool) -> PinSetSummary {
        PinSetSummary {
            index,
            name: name.to_string(),
            icon: PinSetIcon::Theme(DEFAULT_PIN_SET_ICON.to_string()),
            symbol: None,
            active,
        }
    }

    fn run_pin_set_menu_cases() {
        let db = Db::shared_samples();
        let (tx, _rx) = relm4::channel::<Msg>();
        let overlay = gtk::Overlay::new();
        let ctx = Ctx {
            tx,
            db,
            panel: Panel::new(&overlay),
        };
        let single = vec![summary(0, "ピン留め", true)];
        let collapsed = pin_set_menu(&ctx, &single, false, true);
        assert_eq!(
            menu_labels(&collapsed),
            vec![
                ("✓ ピン留め".to_string(), false),
                ("新しいセットを作成".to_string(), true),
                ("アイコンを変更".to_string(), true),
                ("このセットを削除".to_string(), false),
            ]
        );

        let multi =
            vec![summary(0, "仕事", true), summary(1, "ピン留め2", false)];
        let expanded = pin_set_menu(&ctx, &multi, true, true);
        assert_eq!(
            menu_labels(&expanded),
            vec![
                ("✓ 仕事".to_string(), false),
                ("ピン留め2".to_string(), true),
                ("新しいセットを作成".to_string(), true),
                ("セット名を変更".to_string(), true),
                ("アイコンを変更".to_string(), true),
                ("このセットを削除".to_string(), true),
            ]
        );

        let hidden = pin_set_menu(&ctx, &multi, true, false);
        let hidden_labels = menu_labels(&hidden);
        let has_rename =
            hidden_labels.iter().any(|item| item.0 == "セット名を変更");
        let has_set2 = hidden_labels
            == vec![
                ("✓ 仕事".to_string(), false),
                ("ピン留め2".to_string(), true),
                ("新しいセットを作成".to_string(), true),
                ("アイコンを変更".to_string(), true),
                ("このセットを削除".to_string(), true),
            ];
        assert!(!has_rename && has_set2, "{hidden_labels:?}");
    }

    #[test]
    fn pin_set_menu_lists_sets_respects_rename_condition_and_delete_guard() {
        crate::on_gtk_thread(run_pin_set_menu_cases);
    }
}
