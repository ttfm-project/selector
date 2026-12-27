use std::rc::Rc;
use std::time::Duration;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;

use super::super::Tx;
use super::cards::{factory, fill_name};
use super::menus::build_columns_panel;
use super::shared::{Shared, TrackKind};
use crate::app::Msg;
use crate::model::view_prefs::{
    column_default_width, column_title, compute_auto_column_width,
    format_column_cell, list_label_max_lines, normalize_list_column_width,
    resolve_list_column_width,
};

pub(in crate::ui::items) fn configure_list_label(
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

pub(in crate::ui::items) fn refresh_bound_column_cells(shared: &Shared) {
    let (pane_w, pane_h) = shared.pane_size.get();
    let max_lines =
        list_label_max_lines(shared.list_size.get(), pane_w, pane_h);
    let items: Vec<gtk::ListItem> = {
        let mut refs = shared.bound_column_cells.borrow_mut();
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
            configure_list_label(&label, max_lines, false);
        }
    }
}

pub(in crate::ui::items) fn sync_list_column_widths(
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
            for item in &items {
                layout.set_text(&format_column_cell(item, id));
                let (w, _) = layout.pixel_size();
                max_text_px = max_text_px.max(w);
            }
            compute_auto_column_width(
                id,
                header_px,
                max_text_px,
                size,
                pane_w,
                pane_h,
                trash_mode,
            )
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
        sh.ctx.tx.emit(Msg::SetListColumnWidth(col_id, Some(width)));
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
        let (panel, tx) = (sh.ctx.panel.downgrade(), sh.ctx.tx.clone());
        btn.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() {
                panel.close();
            }
            tx.emit(Msg::SetListColumnWidth(col_id.clone(), None));
        });
        menu.append(&btn);
        sh.ctx.panel.open(&col_view, x, y, &menu);
    });
    column.add_controller(click);
}

pub(in crate::ui::items) fn build_columns_header_button(
    shared: &Rc<Shared>,
) -> gtk::Button {
    let btn = gtk::Button::from_icon_name("view-list-symbolic");
    btn.set_widget_name("items-columns-btn");
    btn.add_css_class("flat");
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
        let panel_box = build_columns_panel(&cols, has_custom, &sh.ctx);
        sh.ctx.panel.toggle(button, &panel_box);
    });
    btn
}

fn build_column(id: &str, shared: &Rc<Shared>) -> gtk::ColumnViewColumn {
    let is_name = id == "name";
    let col_id = id.to_string();
    let cell_shared = shared.clone();
    let track = if is_name {
        TrackKind::NameRow
    } else {
        TrackKind::ColumnCell
    };
    let cells = factory(
        shared,
        "item-row",
        is_name,
        track,
        move |cell, item, pos, trash, sel| {
            if is_name {
                return fill_name(&cell_shared, cell, item, pos, trash, sel);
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

pub(in crate::ui::items) fn apply_columns(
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

pub(in crate::ui::items) fn init_columns(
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
