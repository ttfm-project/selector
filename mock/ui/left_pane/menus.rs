use std::cell::Cell;
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::prelude::*;

use super::super::overlay::Panel;
use super::super::Ctx;
use super::model::{FavoriteRow, HistoryRow, HomeRow, PinSetSummary};
use crate::app::{LeftPaneMsg, Msg};
use crate::model::pane_layout::{PaneArea, PaneSplit};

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

pub(super) fn context_menu(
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

pub(super) fn menu_box() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, 4)
}

fn menu_item(menu: &gtk::Box, ctx: &Ctx, label: &str, msg: Msg, on: bool) {
    let button = ctx.panel.button(label, &ctx.tx, msg);
    button.set_sensitive(on);
    menu.append(&button);
}

fn pin_msg(row: &FavoriteRow) -> Msg {
    let lp = match row.pinned {
        true => LeftPaneMsg::UnpinFavorite(row.fav_index),
        false => LeftPaneMsg::PinFavorite(row.fav_index, None),
    };
    Msg::LeftPane(lp)
}

pub fn favorite_menu(ctx: &Ctx, row: &FavoriteRow, expanded: bool) -> gtk::Box {
    let menu = menu_box();
    let index = row.fav_index;
    let pin_label = match row.pinned {
        true => "ピン留めを外す",
        false => "ピン留めする",
    };
    menu_item(&menu, ctx, pin_label, pin_msg(row), true);
    let rename = Msg::LeftPane(LeftPaneMsg::StartRenameFavorite(index));
    if expanded {
        menu_item(&menu, ctx, "名前を編集", rename, true);
    }
    let icon = Msg::LeftPane(LeftPaneMsg::OpenIconPicker(index));
    menu_item(&menu, ctx, "アイコンを変更", icon, true);
    let home = Msg::LeftPane(LeftPaneMsg::SetHome(row.query.clone()));
    menu_item(&menu, ctx, "ホームに設定", home, true);
    let remove = Msg::LeftPane(LeftPaneMsg::RemoveFavorite(index));
    menu_item(&menu, ctx, "お気に入りから削除", remove, true);
    menu
}

pub fn history_menu(ctx: &Ctx, row: &HistoryRow) -> gtk::Box {
    let menu = menu_box();
    let register =
        Msg::LeftPane(LeftPaneMsg::RegisterFavorite(row.query.clone(), None));
    menu_item(&menu, ctx, "お気に入りに登録", register, !row.registered);
    let pin = Msg::LeftPane(LeftPaneMsg::RegisterFavorite(
        row.query.clone(),
        Some(usize::MAX),
    ));
    menu_item(&menu, ctx, "ピン留めする", pin, !row.pinned);
    let icon =
        Msg::LeftPane(LeftPaneMsg::OpenHistoryIconPicker(row.query.clone()));
    menu_item(&menu, ctx, "アイコンを変更", icon, true);
    let home = Msg::LeftPane(LeftPaneMsg::SetHome(row.query.clone()));
    menu_item(&menu, ctx, "ホームに設定", home, true);
    menu
}

pub fn home_menu(ctx: &Ctx, home: &HomeRow, expanded: bool) -> gtk::Box {
    let menu = menu_box();
    if expanded {
        let edit = Msg::LeftPane(LeftPaneMsg::StartEditHome);
        menu_item(&menu, ctx, "ホームを編集", edit, true);
    }
    let current = Msg::LeftPane(LeftPaneMsg::SetHome(home.current.clone()));
    menu_item(&menu, ctx, "現在のクエリを設定", current, !home.active);
    let empty = Msg::LeftPane(LeftPaneMsg::SetHome(String::new()));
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
    let toggle = Msg::LeftPane(LeftPaneMsg::TogglePaneFocus(area));
    menu_item(menu, ctx, label, toggle, can_toggle);
    let reset =
        Msg::LeftPane(LeftPaneMsg::SetLeftPaneSplit(PaneSplit::default()));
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
        let msg = Msg::LeftPane(LeftPaneMsg::SelectPinSet(set.index));
        menu_item(menu, ctx, &label, msg, !set.active);
    }
    if !sets.is_empty() {
        menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    menu_item(
        menu,
        ctx,
        "新しいセットを作成",
        Msg::LeftPane(LeftPaneMsg::CreatePinSet),
        true,
    );
    if expanded && show_headers {
        menu_item(
            menu,
            ctx,
            "セット名を変更",
            Msg::LeftPane(LeftPaneMsg::StartRenamePinSet),
            true,
        );
    }
    menu_item(
        menu,
        ctx,
        "アイコンを変更",
        Msg::LeftPane(LeftPaneMsg::OpenPinSetIconPicker),
        true,
    );
    let active = sets.iter().find(|s| s.active).map_or(0, |s| s.index);
    let can_delete = sets.len() > 1;
    let del = Msg::LeftPane(LeftPaneMsg::DeletePinSet(active));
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

pub(super) fn candidate_button(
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
