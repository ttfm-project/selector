use std::cell::RefCell;

use relm4::gtk;
use relm4::gtk::prelude::*;

use super::super::history_scale::{history_tick, HistoryTick};
use super::super::identicon::{
    fav_corner_badge, identicon_widget, IDENTICON_SIZE,
};
use super::super::set_class;
use crate::model::favorites::{FavoriteIcon, FavoritesStore, PinSetIcon};
use crate::model::pane_layout::PaneAllocation;
use crate::model::query::{HistoryEntry, QueryBar};

pub const ROW_HEIGHT: i32 = 32;
pub(super) const HEADER_HEIGHT: i32 = 24;
pub(super) const HEADER_ICON_SIZE: i32 = 14;
pub(super) const HEADER_CORNER: i32 = 4;
pub(super) const ARROW_WIDTH: i32 = 12;
pub(super) const ARROW_HEIGHT: i32 = 16;
pub(super) const HEADER_BAND_ALPHA: f64 = 0.21;
pub(super) const HEADER_FOCUS_WHITE: (f64, f64, f64) = (1.0, 1.0, 1.0);
pub(super) const HEADER_DRAG_BLUE: (f64, f64, f64) =
    (53.0 / 255.0, 132.0 / 255.0, 228.0 / 255.0);
pub(super) const DRAG_THRESHOLD: f64 = 6.0;
pub(super) const ICON_WIDTH: i32 = 32;
pub(super) const PEAK_HEIGHT: i32 = 10;
pub(super) const LINE_HEIGHT: i32 = 1;
pub(super) const DROP_STRIP: i32 = 16;
pub(super) const COLLAPSED_WIDTH: i32 = 48;
pub(super) const EXPANDED_WIDTH: i32 = 240;
pub(super) const FALLBACK_ROWS: usize = 24;
#[cfg(not(test))]
pub(super) const FLASH: std::time::Duration =
    std::time::Duration::from_millis(1000);
#[cfg(test)]
pub(crate) const FLASH: std::time::Duration =
    std::time::Duration::from_millis(150);
pub(super) const EDGE_REPEAT: std::time::Duration =
    std::time::Duration::from_millis(300);
pub(super) const HOME_ICON: &str = "user-home-symbolic";
pub(super) const FAV_HEADER_ICON: &str = "starred-symbolic";
pub(super) const HISTORY_HEADER_ICON: &str = "document-open-recent-symbolic";
pub(super) const PEAK_DOWN: &str = "﹀";
pub(super) const PEAK_UP: &str = "︿";
pub(super) const ACTIVE: &str = "left-pane-row-active";
pub(super) const FLASHING: &str = "left-pane-row-flash";
pub(super) const DROP_ACTIVE: &str = "left-pane-drop-active";
pub(super) const ENTRY_ERROR: &str = "left-pane-entry-error";
pub(super) const HEADER_FOCUSED: &str = "left-pane-header-focused";
pub(super) const HEADER_DRAG_UP: &str = "left-pane-header-drag-up";
pub(super) const HEADER_DRAG_DOWN: &str = "left-pane-header-drag-down";
pub(super) const HEADER_EMPTY: &str = "left-pane-header-empty";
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
pub(super) struct Snapshot {
    pub home: HomeRow,
    pub pin_sets: Vec<PinSetSummary>,
    pub active_pin_set: usize,
    pub pinned: Vec<FavoriteRow>,
    pub favorites: Vec<FavoriteRow>,
    pub history_base: usize,
    pub history_scroll: usize,
    pub history_total: usize,
    pub history_has_older: bool,
    pub history: Vec<HistoryRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AreaKey {
    pub rows: Vec<(usize, FavoriteRow)>,
    pub expanded: bool,
    pub renaming: Option<usize>,
}

pub(super) type HistoryKey = (Vec<HistoryRow>, bool);

pub(super) fn replaced<T: PartialEq>(
    shown: &RefCell<Option<T>>,
    next: T,
) -> bool {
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

pub(super) fn snapshot(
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

pub(super) fn history_rows(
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

pub(super) fn icon_widget(icon: &FavoriteIcon) -> gtk::Widget {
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

pub(super) fn history_icon_widget(row: &HistoryRow) -> gtk::Widget {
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
