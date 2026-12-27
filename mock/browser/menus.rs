mod columns;

use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::Item;

pub(in crate::browser) use self::columns::build_columns_panel;
#[cfg(test)]
pub(in crate::browser) use self::columns::{
    add_column, move_column, remove_column,
};
use super::prefs::{
    item_icon_mode_choices, resolve_default_item_symbol, select_icon_tag,
    thumb_display_mode_in, DefaultItemKind, ItemIconMode, ThumbDisplayMode,
    ThumbItemKind,
};
use super::state::Shared;
use crate::app::Msg;
use crate::domain::tags::{format_tag_display, tag_text};
use crate::kit::icon_picker::{open_icon_picker_for, IconTarget};
use crate::kit::overlay::Panel;
use crate::kit::{clear, Tx};

struct SearchablePanel {
    root: gtk::Box,
    search: gtk::SearchEntry,
    list_box: gtk::Box,
}

fn build_searchable_panel(
    panel_name: Option<&str>,
    css_class: &str,
    heading_text: &str,
    search_name: Option<&str>,
    placeholder: &str,
    max_height: i32,
) -> SearchablePanel {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    if let Some(name) = panel_name {
        root.set_widget_name(name);
    }
    root.add_css_class(css_class);
    root.set_size_request(240, -1);

    let heading = gtk::Label::new(Some(heading_text));
    heading.add_css_class("dim-label");
    heading.set_halign(gtk::Align::Start);
    root.append(&heading);

    let search = gtk::SearchEntry::new();
    if let Some(name) = search_name {
        search.set_widget_name(name);
    }
    search.set_placeholder_text(Some(placeholder));
    root.append(&search);

    let list_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_min_content_height(140);
    scroller.set_max_content_height(max_height);
    scroller.set_child(Some(&list_box));
    root.append(&scroller);

    SearchablePanel {
        root,
        search,
        list_box,
    }
}

struct SelectMenuRowSpec<'a> {
    label: &'a str,
    widget_name: String,
    indicator_name: &'a str,
    active_class: &'a str,
    active_indicator_class: &'a str,
    active: bool,
    msg: Msg,
}

fn build_select_menu_row(
    spec: SelectMenuRowSpec<'_>,
    panel: &Panel,
    tx: &Tx,
) -> gtk::Button {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let mark = gtk::Image::from_icon_name("object-select-symbolic");
    mark.set_widget_name(spec.indicator_name);
    mark.set_pixel_size(14);
    mark.set_size_request(14, 14);
    mark.set_valign(gtk::Align::Center);
    mark.set_opacity(if spec.active { 1.0 } else { 0.0 });
    if spec.active {
        mark.add_css_class(spec.active_indicator_class);
    }
    let lbl = gtk::Label::new(Some(spec.label));
    lbl.set_halign(gtk::Align::Start);
    lbl.set_hexpand(true);
    lbl.set_xalign(0.0);
    row.append(&mark);
    row.append(&lbl);

    let btn = gtk::Button::new();
    btn.set_child(Some(&row));
    btn.add_css_class("flat");
    btn.set_halign(gtk::Align::Fill);
    btn.set_widget_name(&spec.widget_name);
    if spec.active {
        btn.add_css_class(spec.active_class);
    }
    let (panel, tx, msg) = (panel.clone(), tx.clone(), spec.msg);
    btn.connect_clicked(move |_| {
        panel.close();
        tx.emit(msg.clone());
    });
    btn
}

fn build_icon_mode_row(
    mode: &ItemIconMode,
    active: bool,
    panel: &Panel,
    tx: &Tx,
) -> gtk::Button {
    build_select_menu_row(
        SelectMenuRowSpec {
            label: &mode.menu_label(),
            widget_name: format!("item-icon-mode-{}", mode.as_key()),
            indicator_name: "item-icon-mode-indicator",
            active_class: "item-icon-mode-active",
            active_indicator_class: "item-icon-mode-active-indicator",
            active,
            msg: Msg::SetItemIconMode(mode.clone()),
        },
        panel,
        tx,
    )
}

fn build_thumb_display_panel(
    panel: &Panel,
    kind: ThumbItemKind,
    current: ThumbDisplayMode,
    tx: &Tx,
) -> gtk::Box {
    let panel_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    panel_box.set_widget_name("item-thumb-display-panel");
    panel_box.add_css_class("item-icon-mode-panel");
    panel_box.set_size_request(200, -1);

    let title = format!("「{}」の表示タイプ", kind.label());
    let heading = gtk::Label::new(Some(&title));
    heading.add_css_class("dim-label");
    heading.set_halign(gtk::Align::Start);
    panel_box.append(&heading);

    for mode in ThumbDisplayMode::ALL {
        let row = build_select_menu_row(
            SelectMenuRowSpec {
                label: mode.label(),
                widget_name: format!("item-thumb-display-{}", mode.key()),
                indicator_name: "item-thumb-display-indicator",
                active_class: "item-thumb-display-active",
                active_indicator_class: "item-thumb-display-active-indicator",
                active: mode == current,
                msg: Msg::SetThumbDisplayMode(kind, mode),
            },
            panel,
            tx,
        );
        panel_box.append(&row);
    }
    panel_box
}

fn populate_icon_mode_rows(
    list_box: &gtk::Box,
    choices: &[ItemIconMode],
    current: &ItemIconMode,
    panel: &Panel,
    tx: &Tx,
    filter: &str,
) {
    clear(list_box);
    let needle = filter.trim().to_ascii_lowercase();
    for mode in choices {
        let label = mode.menu_label();
        let hay = format!("{label} {}", mode.as_key()).to_ascii_lowercase();
        if !needle.is_empty() && !hay.contains(&needle) {
            continue;
        }
        let active = mode == current;
        list_box.append(&build_icon_mode_row(mode, active, panel, tx));
    }
}

fn build_icon_mode_panel(panel: &Panel, shared: &Rc<Shared>) -> gtk::Box {
    let sp = build_searchable_panel(
        Some("item-icon-mode-panel"),
        "item-icon-mode-panel",
        "アイコン種類",
        Some("item-icon-mode-search"),
        "Type 名で絞り込み",
        260,
    );
    let choices = item_icon_mode_choices(&shared.catalog.all_type_names());
    let current = shared.icon_mode.borrow().clone();
    populate_icon_mode_rows(
        &sp.list_box,
        &choices,
        &current,
        panel,
        &shared.shell.tx,
        "",
    );
    let (lb_weak, p_ref, tx_ref) = (
        sp.list_box.downgrade(),
        panel.clone(),
        shared.shell.tx.clone(),
    );
    sp.search.connect_changed(move |entry| {
        if let Some(lb) = lb_weak.upgrade() {
            populate_icon_mode_rows(
                &lb,
                &choices,
                &current,
                &p_ref,
                &tx_ref,
                &entry.text(),
            );
        }
    });
    sp.root
}

fn displayed_icon_edit_target(
    shared: &Shared,
    item: &Item,
) -> (String, IconTarget, Option<String>) {
    let mode = shared.icon_mode.borrow().clone();
    if let Some(tag) =
        select_icon_tag(item, &mode, |t| shared.catalog.tag_rank(t))
    {
        let query = tag_text(&tag);
        let cur_sym = shared
            .favorites
            .borrow()
            .query_symbol(&query)
            .map(str::to_string);
        let label = format!("「{}」のアイコンを変更", format_tag_display(&tag));
        return (label, IconTarget::Query(query), cur_sym);
    }
    let kind = DefaultItemKind::for_item(item);
    let cur_sym =
        resolve_default_item_symbol(&shared.default_item_icons.borrow(), kind)
            .map(str::to_string);
    let label = format!("「{}」のアイコンを変更", kind.label());
    (label, IconTarget::DefaultItem(kind), cur_sym)
}

pub(in crate::browser) fn append_icon_actions(
    menu: &gtk::Box,
    item: &Item,
    anchor_weak: &glib::WeakRef<gtk::Widget>,
    panel: &Panel,
    shared: &Rc<Shared>,
) {
    if menu.first_child().is_some() {
        menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    }
    let (edit_label, target, cur_sym) =
        displayed_icon_edit_target(shared, item);
    let edit_btn = gtk::Button::with_label(&edit_label);
    edit_btn.set_widget_name("item-icon-edit-menu-btn");
    let (anchor_ref, sh_ref) = (anchor_weak.clone(), shared.clone());
    edit_btn.connect_clicked(move |_| {
        let Some(anchor) = anchor_ref.upgrade() else {
            return;
        };
        open_icon_picker_for(
            &sh_ref.shell,
            &anchor,
            &target,
            cur_sym.as_deref(),
        );
    });
    menu.append(&edit_btn);

    let current = shared.icon_mode.borrow().menu_label();
    let mode_btn =
        gtk::Button::with_label(&format!("アイコン種類: {current} ▸"));
    mode_btn.set_widget_name("item-icon-mode-menu-btn");
    let (anchor_ref, panel_ref, sh_ref) =
        (anchor_weak.clone(), panel.clone(), shared.clone());
    mode_btn.connect_clicked(move |_| {
        let Some(anchor) = anchor_ref.upgrade() else {
            return;
        };
        let sub_panel = build_icon_mode_panel(&panel_ref, &sh_ref);
        let y = f64::from(anchor.height().clamp(24, 36));
        panel_ref.open(&anchor, 0.0, y, &sub_panel);
    });
    menu.append(&mode_btn);

    let in_thumb = if shared.list_view.get() {
        shared.list_size.get().clamp_for_list().is_thumbnail()
    } else {
        shared.grid_size.get().is_thumbnail()
    };
    if in_thumb {
        if let Some(thumb_kind) = ThumbItemKind::for_item(item) {
            let cur_mode = thumb_display_mode_in(
                &shared.thumb_display_modes.borrow(),
                thumb_kind,
            );
            let label = format!(
                "「{}」の表示タイプ: {} ▸",
                thumb_kind.label(),
                cur_mode.label()
            );
            let disp_btn = gtk::Button::with_label(&label);
            disp_btn.set_widget_name("item-thumb-display-menu-btn");
            let (anchor_ref, panel_ref, tx_ref) =
                (anchor_weak.clone(), panel.clone(), shared.shell.tx.clone());
            disp_btn.connect_clicked(move |_| {
                let Some(anchor) = anchor_ref.upgrade() else {
                    return;
                };
                let sub = build_thumb_display_panel(
                    &panel_ref, thumb_kind, cur_mode, &tx_ref,
                );
                let y = f64::from(anchor.height().clamp(24, 36));
                panel_ref.open(&anchor, 0.0, y, &sub);
            });
            menu.append(&disp_btn);
        }
    }
}
