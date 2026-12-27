use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::{Item, TagType};

use super::cards::{factory, fill_media, fill_name};
use super::menus::build_columns_panel;
use super::prefs::{
    column_default_width, column_title, compute_auto_column_width,
    compute_media_column_width, format_column_cell, list_label_max_lines,
    normalize_list_column_width, resolve_list_column_width, MEDIA_COLUMN_TITLE,
};
use super::state::{Shared, TrackKind};
use crate::app::Msg;
use crate::domain::identicon::{
    is_always_icon_label, is_always_icon_type, parse_always_icon_tag_text,
};
use crate::domain::tags::{format_tag_label, item_all_tags};
use crate::kit::identicon::{label_identicon_widget, LABEL_ICON_WIDTH};
use crate::kit::Tx;

fn column_tag_labels(item: &Item, col_id: &str) -> Vec<String> {
    let wanted = TagType::from(col_id);
    let mut vals = Vec::new();
    for tag in item_all_tags(item) {
        if tag.tag_type() != wanted {
            continue;
        }
        let text = format_tag_label(&tag);
        if !vals.contains(&text) {
            vals.push(text);
        }
    }
    vals
}

pub(in crate::browser) fn configure_list_label(
    label: &gtk::Label,
    max_lines: i32,
    is_name: bool,
) {
    if max_lines <= 1 {
        label.set_single_line_mode(true);
        label.set_wrap(false);
        label.set_lines(-1);
        label.set_ellipsize(if is_name {
            gtk::pango::EllipsizeMode::Middle
        } else {
            gtk::pango::EllipsizeMode::End
        });
    } else {
        label.set_single_line_mode(false);
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_lines(max_lines);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    }
}

fn refresh_label_cells(
    list: &std::cell::RefCell<Vec<glib::WeakRef<gtk::ListItem>>>,
    max_lines: i32,
    is_name: bool,
) {
    let items: Vec<gtk::ListItem> = {
        let mut refs = list.borrow_mut();
        refs.retain(|w| w.upgrade().is_some());
        refs.iter().filter_map(|w| w.upgrade()).collect()
    };
    for list_item in items {
        let label = list_item
            .child()
            .and_then(|c| c.first_child())
            .and_then(|c| c.first_child())
            .and_downcast::<gtk::Label>();
        if let Some(label) = label {
            configure_list_label(&label, max_lines, is_name);
        }
    }
}

pub(in crate::browser) fn refresh_bound_column_cells(shared: &Shared) {
    let (pane_w, pane_h) = shared.pane_size.get();
    let max_lines =
        list_label_max_lines(shared.list_size.get(), pane_w, pane_h);
    refresh_label_cells(&shared.bound_name_cells, max_lines, true);
    refresh_label_cells(&shared.bound_column_cells, max_lines, false);
}

pub(in crate::browser) fn sync_list_column_widths(
    column: &gtk::ColumnView,
    shared: &Shared,
) {
    let cols = column.columns();
    let n_items = cols.n_items();
    if n_items == 0 {
        return;
    }
    let saved = shared.list_column_widths.borrow();
    let size = shared.list_size.get();
    let (pane_w, pane_h) = shared.pane_size.get();
    let trash_mode = shared.trash_mode.get();
    let items: Vec<_> = shared.items().collect();
    let layout = column.create_pango_layout(None);
    let prev_sync = shared.syncing_columns.replace(true);
    for idx in 0..n_items {
        let Some(col) = cols.item(idx).and_downcast::<gtk::ColumnViewColumn>()
        else {
            continue;
        };
        let Some(id) = col.id() else {
            if idx == 0 {
                let target = compute_media_column_width(
                    size, pane_w, pane_h, trash_mode,
                );
                if col.fixed_width() != target {
                    col.set_fixed_width(target);
                }
            }
            continue;
        };
        let id = id.as_str();
        let target = if let Some(saved_w) =
            saved.get(id).copied().and_then(normalize_list_column_width)
        {
            saved_w
        } else if column_default_width(id) > 0 {
            column_default_width(id)
        } else {
            layout.set_text(&column_title(id));
            let (header_px, _) = layout.pixel_size();
            let mut max_text_px = 0;
            let icon_col = is_always_icon_type(id);
            for item in &items {
                let w = if icon_col {
                    let count = column_tag_labels(item, id).len() as i32;
                    if count == 0 {
                        0
                    } else {
                        count * LABEL_ICON_WIDTH + (count - 1) * 4
                    }
                } else {
                    let cell_text = format_column_cell(item, id);
                    if let Some((prefix, _)) =
                        parse_always_icon_tag_text(&cell_text)
                    {
                        layout.set_text(prefix);
                        let (pw, _) = layout.pixel_size();
                        pw + 3 + LABEL_ICON_WIDTH
                    } else {
                        layout.set_text(&cell_text);
                        layout.pixel_size().0
                    }
                };
                max_text_px = max_text_px.max(w);
            }
            compute_auto_column_width(id, header_px, max_text_px)
        };
        if col.fixed_width() != target {
            col.set_fixed_width(target);
        }
    }
    shared.syncing_columns.set(prev_sync);
}

fn schedule_width_save(shared: &Rc<Shared>, col_id: String, width: i32) {
    let next_gen = {
        let mut gens = shared.width_save_gen.borrow_mut();
        let entry = gens.entry(col_id.clone()).or_insert(0);
        *entry = entry.wrapping_add(1);
        *entry
    };
    let weak = Rc::downgrade(shared);
    glib::timeout_add_local_once(Duration::from_millis(200), move || {
        let Some(sh) = weak.upgrade() else {
            return;
        };
        let current = sh.width_save_gen.borrow().get(&col_id).copied();
        if current != Some(next_gen) {
            return;
        }
        sh.shell
            .tx
            .emit(Msg::SetListColumnWidth(col_id, Some(width)));
    });
}

fn build_trailing_spacer_column() -> gtk::ColumnViewColumn {
    let spacer = gtk::SignalListItemFactory::new();
    spacer.connect_setup(|_, object| {
        let Some(li) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        li.set_selectable(false);
        li.set_activatable(false);
        let empty = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        empty.set_size_request(36, -1);
        li.set_child(Some(&empty));
    });
    let col = gtk::ColumnViewColumn::new(None, Some(spacer));
    col.set_id(None);
    col.set_resizable(false);
    col.set_expand(true);
    col.set_sorter(None::<&gtk::Sorter>);
    col
}

fn column_header(column: &gtk::ColumnView) -> Option<gtk::Widget> {
    let mut child = column.first_child();
    while let Some(w) = child {
        if w.css_name() == "header" {
            return Some(w);
        }
        child = w.next_sibling();
    }
    None
}

fn header_column_id_at(
    column: &gtk::ColumnView,
    x: f64,
    y: f64,
) -> Option<String> {
    let header = column_header(column)?;
    let mut cur = column.pick(x, y, gtk::PickFlags::DEFAULT)?;
    loop {
        let parent = cur.parent()?;
        if parent == header {
            break;
        }
        cur = parent;
    }
    if cur.css_name() != "button" {
        return None;
    }
    let mut idx = 0u32;
    let mut sib = header.first_child();
    while let Some(w) = sib {
        if w == cur {
            let col = column
                .columns()
                .item(idx)
                .and_downcast::<gtk::ColumnViewColumn>()?;
            return col.id().map(|s| s.to_string());
        }
        if w.css_name() == "button" {
            idx += 1;
        }
        sib = w.next_sibling();
    }
    None
}

fn wire_column_header_menu(column: &gtk::ColumnView, shared: &Rc<Shared>) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (col_weak, sh_weak) = (column.downgrade(), Rc::downgrade(shared));
    click.connect_pressed(move |gesture, _, x, y| {
        let (Some(col_view), Some(sh)) =
            (col_weak.upgrade(), sh_weak.upgrade())
        else {
            return;
        };
        let Some(col_id) = header_column_id_at(&col_view, x, y) else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let btn = gtk::Button::with_label("列幅をリセット");
        btn.set_widget_name("col-reset-width-btn");
        btn.add_css_class("flat");
        let has_custom = sh.list_column_widths.borrow().contains_key(&col_id);
        btn.set_sensitive(has_custom);
        let (panel, tx) = (sh.shell.panel.downgrade(), sh.shell.tx.clone());
        btn.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() {
                panel.close();
            }
            tx.emit(Msg::SetListColumnWidth(col_id.clone(), None));
        });
        menu.append(&btn);
        sh.shell.panel.open(&col_view, x, y, &menu);
    });
    column.add_controller(click);
}

pub(crate) fn columns_button_rect(
    ov_w: i32,
    header_h: i32,
    btn_w: i32,
    btn_h: i32,
) -> (i32, i32, i32, i32) {
    let w = btn_w.max(1).min(ov_w.max(1));
    let h = btn_h.max(1);
    let inner_h = (header_h - 1).max(h);
    let x = (ov_w - w - 4).max(0);
    let y = ((inner_h - h) / 2).clamp(0, (inner_h - h).max(0));
    (x, y, w, h)
}

pub(in crate::browser) fn attach_columns_header_button(
    column_page: &gtk::Overlay,
    column: &gtk::ColumnView,
    btn: &gtk::Button,
) {
    column_page.add_overlay(btn);
    let btn_w: gtk::Widget = btn.clone().upcast();
    let col_weak = column.downgrade();
    column_page.connect_get_child_position(move |ov, widget| {
        if widget != &btn_w {
            return None;
        }
        let ov_w = ov.width();
        if ov_w <= 0 {
            return None;
        }
        let (min_w, nat_w, _, _) =
            widget.measure(gtk::Orientation::Horizontal, -1);
        let (min_h, nat_h, _, _) =
            widget.measure(gtk::Orientation::Vertical, -1);
        let header_h = col_weak
            .upgrade()
            .and_then(|col| column_header(&col))
            .map(|h| {
                let height = h.height();
                if height > 0 {
                    height
                } else {
                    h.measure(gtk::Orientation::Vertical, -1).1
                }
            })
            .unwrap_or(0);
        let (x, y, w, h) = columns_button_rect(
            ov_w,
            header_h,
            nat_w.max(min_w),
            nat_h.max(min_h),
        );
        Some(gdk::Rectangle::new(x, y, w, h))
    });
}

pub(in crate::browser) fn build_columns_header_button(
    shared: &Rc<Shared>,
) -> gtk::Button {
    let btn = gtk::Button::from_icon_name("view-list-symbolic");
    btn.set_widget_name("items-columns-btn");
    btn.add_css_class("list-columns-header-btn");
    btn.set_tooltip_text(Some("表示列を設定"));
    btn.set_focus_on_click(false);
    btn.set_halign(gtk::Align::End);
    btn.set_valign(gtk::Align::Start);
    let weak = Rc::downgrade(shared);
    btn.connect_clicked(move |button| {
        let Some(sh) = weak.upgrade() else {
            return;
        };
        let cols = sh.list_columns.borrow().clone();
        let has_custom = !sh.list_column_widths.borrow().is_empty();
        let panel_box = build_columns_panel(
            &cols,
            has_custom,
            &sh.shell,
            sh.catalog.as_ref(),
        );
        sh.shell.panel.toggle_align_end(button, &panel_box);
    });
    btn
}

fn build_media_column(shared: &Rc<Shared>) -> gtk::ColumnViewColumn {
    let cell_shared = shared.clone();
    let cells = factory(
        shared,
        "item-media-row",
        true,
        TrackKind::MediaCell,
        move |cell, item, pos, trash, sel| {
            fill_media(&cell_shared, cell, item, pos, trash, sel);
        },
    );
    let view =
        gtk::ColumnViewColumn::new(Some(MEDIA_COLUMN_TITLE), Some(cells));
    view.set_id(None);
    view.set_resizable(false);
    view.set_expand(false);
    view.set_sorter(None::<&gtk::Sorter>);
    let (pane_w, pane_h) = shared.pane_size.get();
    view.set_fixed_width(compute_media_column_width(
        shared.list_size.get(),
        pane_w,
        pane_h,
        shared.trash_mode.get(),
    ));
    view
}

fn build_column(id: &str, shared: &Rc<Shared>) -> gtk::ColumnViewColumn {
    let is_name = id == "name";
    let col_id = id.to_string();
    let cell_shared = shared.clone();
    let track = if is_name {
        TrackKind::NameCell
    } else {
        TrackKind::ColumnCell
    };
    let cells = factory(
        shared,
        "item-row",
        is_name,
        track,
        move |cell, item, _, _, _| {
            if is_name {
                return fill_name(&cell_shared, cell, item);
            }
            if is_always_icon_type(&col_id) {
                let vals = column_tag_labels(item, &col_id);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                row.set_valign(gtk::Align::Center);
                row.set_halign(gtk::Align::Start);
                row.set_hexpand(true);
                for val in &vals {
                    if is_always_icon_label(&col_id, val) {
                        row.append(&label_identicon_widget(val));
                    } else {
                        row.append(&gtk::Label::new(Some(val)));
                    }
                }
                if !vals.is_empty() {
                    row.set_tooltip_text(Some(&vals.join(", ")));
                }
                cell.append(&row);
                return;
            }
            let text = format_column_cell(item, &col_id);
            let label = gtk::Label::new(Some(&text));
            let (pane_w, pane_h) = cell_shared.pane_size.get();
            let max_lines = list_label_max_lines(
                cell_shared.list_size.get(),
                pane_w,
                pane_h,
            );
            configure_list_label(&label, max_lines, false);
            label.set_valign(gtk::Align::Center);
            label.set_xalign(0.0);
            label.set_hexpand(true);
            cell.append(&label);
        },
    );
    let view = gtk::ColumnViewColumn::new(Some(&column_title(id)), Some(cells));
    view.set_id(Some(id));
    view.set_resizable(true);
    view.set_expand(false);
    let initial_w =
        resolve_list_column_width(id, &shared.list_column_widths.borrow());
    view.set_fixed_width(initial_w);
    let unsorted = gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal);
    view.set_sorter(Some(&unsorted));
    let (weak, watched_id) = (Rc::downgrade(shared), id.to_string());
    view.connect_fixed_width_notify(move |col| {
        let Some(sh) = weak.upgrade() else {
            return;
        };
        if sh.syncing_columns.get() {
            return;
        }
        let Some(norm) = normalize_list_column_width(col.fixed_width()) else {
            return;
        };
        if sh.list_column_widths.borrow().get(&watched_id) == Some(&norm) {
            return;
        }
        sh.list_column_widths
            .borrow_mut()
            .insert(watched_id.clone(), norm);
        schedule_width_save(&sh, watched_id.clone(), norm);
    });
    view
}

pub(in crate::browser) fn apply_columns(
    column: &gtk::ColumnView,
    shared: &Rc<Shared>,
    cols: &[String],
) {
    let sorter = column.sorter().and_downcast::<gtk::ColumnViewSorter>();
    let prev_sort = sorter.as_ref().and_then(|s| {
        let id = s.primary_sort_column()?.id()?;
        Some((id.to_string(), s.primary_sort_order()))
    });

    shared.syncing_sort.set(true);
    shared.syncing_columns.set(true);
    while let Some(existing) = column
        .columns()
        .item(0)
        .and_downcast::<gtk::ColumnViewColumn>()
    {
        column.remove_column(&existing);
    }
    let mut restored = None;
    column.append_column(&build_media_column(shared));
    for id in cols {
        let col = build_column(id, shared);
        if let Some((sid, order)) = &prev_sort {
            if sid == id {
                restored = Some((col.clone(), *order));
            }
        }
        column.append_column(&col);
    }
    column.append_column(&build_trailing_spacer_column());
    sync_list_column_widths(column, shared);
    if let Some((col, order)) = restored {
        column.sort_by_column(Some(&col), order);
    }
    shared.syncing_columns.set(false);
    shared.syncing_sort.set(false);
}

pub(in crate::browser) fn init_columns(
    column: &gtk::ColumnView,
    shared: &Rc<Shared>,
    tx: &Tx,
) {
    let cols = shared.list_columns.borrow().clone();
    apply_columns(column, shared, &cols);
    wire_column_header_menu(column, shared);
    let rows = gtk::SignalListItemFactory::new();
    rows.connect_setup(|_, object| {
        if let Some(row) = object.downcast_ref::<gtk::ColumnViewRow>() {
            row.set_selectable(false);
            row.set_activatable(false);
        }
    });
    column.set_row_factory(Some(&rows));
    let Some(sorter) = column.sorter() else {
        return;
    };
    let (tx, syncing) = (tx.clone(), shared.clone());
    sorter.connect_changed(move |_, _| {
        if !syncing.syncing_sort.get() {
            tx.emit(Msg::Reload);
        }
    });
}
