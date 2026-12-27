mod basics;
mod history;
mod layout_sets;

pub(super) use std::cell::RefCell;
pub(super) use std::fs;
pub(super) use std::time::Duration;

pub(super) use relm4::gtk;
pub(super) use relm4::gtk::gdk;
pub(super) use relm4::gtk::glib;
pub(super) use relm4::gtk::glib::translate::IntoGlib;
pub(super) use relm4::gtk::prelude::*;

pub(super) use super::helpers::{
    descendants, drain, has_named, listen, named, pump_layout, pump_once,
    ScopedCss,
};
pub(super) use crate::app::{LeftPaneMsg, Msg};
pub(super) use crate::domain::db::Db;
pub(super) use crate::domain::identicon::Identicon;
pub(super) use crate::domain::prefs::UiPrefsStore;
pub(super) use crate::kit::history_scale::HistoryTick;
pub(super) use crate::kit::icon_picker::{
    collect_symbolic_icons, picker_parts, picker_parts_for, IconTarget,
};
pub(super) use crate::kit::overlay::Panel;
pub(super) use crate::navigation::favorites::{
    FavoriteIcon, FavoritesStore, PinSetIcon, DEFAULT_PIN_SET_ICON,
    FAVORITES_FILE,
};
pub(super) use crate::navigation::history::{HistoryStore, HISTORY_FILE};
pub(super) use crate::navigation::layout::{PaneArea, PaneSplit};
pub(super) use crate::navigation::{
    area_menu, favorite_menu, history_menu, home_menu, FavoriteRow, HistoryRow,
    HomeRow, LeftPane,
};
pub(super) use crate::query_bar::Bar;
pub(super) use crate::query_bar::{QueryBar, STAR_QUERY};
pub(super) use crate::test_support::TempHome;
#[derive(Clone)]
pub(super) struct Ctx {
    pub tx: crate::kit::Tx,
    pub db: std::rc::Rc<Db>,
    pub panel: Panel,
}
impl Ctx {
    pub fn shell(&self) -> crate::kit::UiShell {
        crate::kit::UiShell {
            tx: self.tx.clone(),
            panel: self.panel.clone(),
        }
    }
}

pub(super) const SAMPLE: &str = r#"home = "status:todo"

[[favorite]]
query = "project:selector"
name = "Selector"
icon = "folder-symbolic"
pin = 2

[[favorite]]
query = "extension:rs"
symbol = "♪"
pin = 1

[[favorite]]
query = "status:done"
"#;

pub(super) fn temp_home(tag: &str) -> TempHome {
    TempHome::new(tag)
}

pub(super) fn ctx_with_overlay() -> (Ctx, gtk::Overlay, relm4::Receiver<Msg>) {
    let db = Db::shared_samples();
    let (tx, rx) = relm4::channel::<Msg>();
    let overlay = gtk::Overlay::new();
    let ctx = Ctx {
        tx,
        db,
        panel: Panel::new(&overlay),
    };
    (ctx, overlay, rx)
}

pub(super) fn ctx_with_rx() -> (Ctx, relm4::Receiver<Msg>) {
    let (ctx, _overlay, rx) = ctx_with_overlay();
    (ctx, rx)
}

pub(super) fn children(parent: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = parent.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        found.push(widget);
    }
    found
}

pub(super) fn row_icon(row: &gtk::Widget) -> gtk::Widget {
    let content = row.first_child().expect("a row has content");
    content.first_child().expect("a row has an icon")
}

pub(super) fn unwrap_icon(mut widget: gtk::Widget) -> gtk::Widget {
    loop {
        if let Some(center) = widget.downcast_ref::<gtk::CenterBox>() {
            widget = center.center_widget().expect("center icon widget");
            continue;
        }
        if let Some(frame) = widget.downcast_ref::<gtk::Box>() {
            widget = frame.first_child().expect("frame child icon");
            continue;
        }
        if let Some(overlay) = widget.downcast_ref::<gtk::Overlay>() {
            widget = overlay.child().expect("overlay base icon");
            continue;
        }
        return widget;
    }
}

pub(super) fn icon_text(row: &gtk::Widget) -> String {
    let icon = unwrap_icon(row_icon(row));
    if let Some(image) = icon.downcast_ref::<gtk::Image>() {
        return image.icon_name().unwrap_or_default().to_string();
    }
    if icon.is::<gtk::DrawingArea>() {
        assert!(icon.has_css_class("identicon"));
        return "auto".to_string();
    }
    let label = icon.downcast::<gtk::Label>().expect("a text icon");
    label.label().to_string()
}

pub(super) fn has_fav_badge(row: &gtk::Widget) -> bool {
    descendants(row)
        .into_iter()
        .any(|w| w.has_css_class("left-pane-fav-corner"))
}

pub(super) fn has_current_frame(row: &gtk::Widget) -> bool {
    descendants(row)
        .into_iter()
        .any(|w| w.has_css_class("left-pane-history-current"))
}

pub(super) fn trigger_long_press(widget: &gtk::Widget) {
    let controllers = widget.observe_controllers();
    let press = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .find_map(|item| item.downcast::<gtk::GestureLongPress>().ok())
        .expect("the row must watch long press");
    press.emit_by_name::<()>("pressed", &[&5.0f64, &5.0f64]);
}

pub(super) fn history_icons(total: usize, active_count: usize) -> Vec<String> {
    let active = active_count.min(total);
    let mut icons = vec!["auto".to_string(); active];
    icons.resize(total, "-".to_string());
    icons
}

pub(super) fn row_icons(area: &gtk::Widget) -> Vec<String> {
    children(area).iter().map(icon_text).collect()
}

pub(super) fn tick_symbol(row: &gtk::Widget) -> &'static str {
    let map = [("history-tick-medium", "━"), ("history-tick-minor", "-")];
    map.iter()
        .find(|(class, _)| row.has_css_class(class))
        .map_or("", |(_, sym)| *sym)
}

pub(super) fn row_ticks(history: &gtk::Widget) -> Vec<&'static str> {
    children(history).iter().map(tick_symbol).collect()
}

pub(super) fn menu_state(menu: &gtk::Box) -> Vec<(String, bool)> {
    let buttons = children(menu.upcast_ref());
    let state = buttons.iter().filter_map(|widget| {
        let button = widget.downcast_ref::<gtk::Button>()?;
        Some((button.label()?.to_string(), button.is_sensitive()))
    });
    state.collect()
}

pub(super) fn leave_focus(entry: &gtk::Entry) {
    let controllers = entry.observe_controllers();
    let focus = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .find_map(|item| item.downcast::<gtk::EventControllerFocus>().ok())
        .expect("the entry must watch its focus");
    focus.emit_by_name::<()>("leave", &[]);
}

pub(super) fn wait_for_height(widget: &gtk::Widget) {
    let ok = crate::pump_until(Duration::from_secs(2), || widget.height() > 0);
    assert!(ok, "scroller did not allocate height");
    pump_layout();
}

pub(super) fn wait_for_width(widget: &gtk::Widget, min: i32) {
    let ok =
        crate::pump_until(Duration::from_secs(2), || widget.width() >= min);
    assert!(ok, "width={} < {min}", widget.width());
    pump_layout();
}

pub(super) fn history_row(
    query: &str,
    registered: bool,
    pinned: bool,
) -> HistoryRow {
    HistoryRow {
        age: 0,
        icon: FavoriteIcon::Auto(Identicon::for_query(query)),
        text: query.to_string(),
        query: query.to_string(),
        symbol: None,
        tick: Some(HistoryTick::Medium),
        registered,
        pinned,
        current: true,
        enabled: true,
    }
}

pub(super) fn state(entries: &[(&str, bool)]) -> Vec<(String, bool)> {
    entries
        .iter()
        .map(|(label, on)| (label.to_string(), *on))
        .collect()
}

pub(super) fn emit_scroll(widget: &gtk::Widget, dy: f64) -> bool {
    let controllers = widget.observe_controllers();
    let scroller = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .find_map(|item| item.downcast::<gtk::EventControllerScroll>().ok())
        .expect("the area must listen to scroll");
    scroller.emit_by_name::<bool>("scroll", &[&0.0f64, &dy])
}

pub(super) fn press_key(entry: &gtk::Entry, key: gdk::Key) {
    let controllers = entry.observe_controllers();
    let keys = (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .find_map(|item| item.downcast::<gtk::EventControllerKey>().ok())
        .expect("the entry must watch keys");
    let code = 0u32;
    let state = gdk::ModifierType::empty();
    keys.emit_by_name::<bool>(
        "key-pressed",
        &[&key.into_glib(), &code, &state],
    );
}

pub(super) fn assert_history_state(
    pane: &LeftPane,
    visible_rows: usize,
    top_query: &str,
    current_slot: usize,
    current_query: &str,
    expected_ticks: &[&str],
) {
    let history = named(&pane.root, "left-pane-history");
    assert_eq!(row_icons(&history), vec!["auto"; visible_rows]);
    let rows = children(&history);
    assert!(rows.iter().all(|row| row.is_sensitive()));
    assert_eq!(rows[0].tooltip_text().as_deref(), Some(top_query));
    let current = named(&pane.root, "left-pane-current");
    assert_eq!(rows[current_slot], current);
    assert_eq!(current.tooltip_text().as_deref(), Some(current_query));
    assert!(has_current_frame(&current));
    let non_cur = rows
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != current_slot)
        .all(|(_, row)| !has_current_frame(row));
    assert!(non_cur);
    assert!(!has_named(&pane.root, "left-pane-history-pointer"));
    let scale = named(&pane.root, "left-pane-history-scale");
    assert!(!scale.can_target());
    let ticks = row_ticks(&history);
    assert_eq!(&ticks[..expected_ticks.len()], expected_ticks);
}

pub(super) fn marker_btn(
    sep: &gtk::Widget,
    class: &str,
) -> Option<gtk::Button> {
    descendants(sep)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|btn| btn.has_css_class(class))
}

pub(super) fn click_menu_item(menu: &gtk::Box, label: &str) {
    let button = children(menu.upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|btn| btn.label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("menu item {label} missing"));
    button.emit_clicked();
}

pub(super) fn has_controller<T: IsA<glib::Object>>(w: &gtk::Widget) -> bool {
    let ctrls = w.observe_controllers();
    for index in 0..ctrls.n_items() {
        let item = ctrls.item(index);
        if item.and_downcast::<T>().is_some() {
            return true;
        }
    }
    false
}

pub(super) fn has_motion_controller(widget: &gtk::Widget) -> bool {
    has_controller::<gtk::EventControllerMotion>(widget)
}
