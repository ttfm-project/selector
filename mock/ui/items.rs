mod delete_banner;
mod focus_overlay;
#[cfg(test)]
mod tests;
mod trash_cursor;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use relm4::gtk;
use relm4::gtk::gdk;
use relm4::gtk::gio;
use relm4::gtk::glib;
use relm4::gtk::prelude::*;
use ttfm::types::{ItemId, Order, SType};
use ttfm::{Item, ItemKind, TagType, TypedTag};

pub use delete_banner::DeleteBannerIcon;
use delete_banner::{build_preview_bar, configure_confirm_label};
use focus_overlay::{focus_layer, FocusRenderState};
#[cfg(test)]
use trash_cursor::{
    build_shift_deselect_cursor, column_listview, paint_shift_deselect_cursor,
    SHIFT_CURSOR_HOTSPOT_X, SHIFT_CURSOR_HOTSPOT_Y, SHIFT_CURSOR_SIZE,
};
use trash_cursor::{shift_after_key, TrashShiftCursor};

use super::dnd::{self, Origin, Payload, Zone};
use super::identicon::CompactTagChip;
use super::{
    ancestor, build_tag_menu, build_type_menu, button, clear, context_menu,
    set_class, tag_menu, Ctx,
};
use crate::app::Msg;
use crate::model::preview::{
    FocusNav, FocusPreviewMode, TEXT_FONT_SIZE_DEFAULT,
};
use crate::model::tags::{
    display_name, format_tag_display, format_tag_label, icon_name, item_path,
    item_title, parentdir, parse_tag_title,
};

const HANDLE: &str = "item-drag-handle";

type ColumnSpec = (&'static str, &'static str, i32, fn(&Item) -> String);

const COLUMNS: [ColumnSpec; 4] = [
    ("name", "名前", -1, display_name),
    ("size", "サイズ", 90, size_text),
    ("mtime", "更新日時", 150, mtime_text),
    ("parentdir", "場所", 240, parentdir),
];

fn size_text(item: &Item) -> String {
    let size = item
        .intrinsic
        .size
        .map(|size| glib::format_size(size.0 as u64));
    size.unwrap_or_default().to_string()
}

// A time GLib cannot represent has nothing to show, so the cell stays blank.
fn mtime_text(item: &Item) -> String {
    item.intrinsic
        .mtime
        .and_then(|mtime| glib::DateTime::from_unix_local(mtime.0).ok())
        .and_then(|time| time.format("%Y-%m-%d %H:%M").ok())
        .unwrap_or_default()
        .to_string()
}

fn wire_tag_chip(
    chip: &impl IsA<gtk::Widget>,
    ctx: &Ctx,
    tag: &TypedTag,
    origin: Origin,
) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let (tx, staged) = (ctx.tx.clone(), tag.clone());
    click.connect_pressed(move |_, _, _, _| {
        tx.emit(Msg::StageTempTags(vec![staged.clone()]));
    });
    chip.add_controller(click);
    tag_menu(chip, ctx, tag.clone(), origin, false);
}

fn make_trash_checkbox(
    visible: bool,
    checked: bool,
    valign: gtk::Align,
    can_target: bool,
) -> gtk::Box {
    let cb = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    cb.set_widget_name("trash-checkbox");
    cb.add_css_class("trash-checkbox");
    cb.set_size_request(20, 20);
    cb.set_can_target(can_target);
    cb.set_halign(gtk::Align::Start);
    cb.set_valign(valign);
    cb.set_hexpand(false);
    cb.set_vexpand(false);
    cb.set_visible(visible);
    set_class(&cb, "trash-checkbox-checked", checked);

    let mark = gtk::Image::from_icon_name("object-select-symbolic");
    mark.set_pixel_size(14);
    mark.add_css_class("trash-checkbox-mark");
    mark.set_halign(gtk::Align::Center);
    mark.set_valign(gtk::Align::Center);
    mark.set_hexpand(true);
    mark.set_vexpand(true);
    cb.append(&mark);
    cb
}

fn fill_card(ctx: &Ctx, card: &gtk::Box, item: &Item) {
    let icon = gtk::Image::from_icon_name(icon_name(item));
    icon.set_pixel_size(40);
    card.append(&icon);
    let title = gtk::Label::new(Some(&display_name(item)));
    title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    title.set_max_width_chars(22);
    card.append(&title);
    let user_tags = item
        .tags
        .entries
        .iter()
        .filter(|entry| entry.origin == ttfm::Origin::User);
    for entry in user_tags.take(2) {
        let tag = &entry.typed_tag;
        let label_text = format_tag_label(tag);
        let text = format_tag_display(tag);
        let prefix = format!("{}:", tag.tag_type());
        let chip = CompactTagChip::new(
            Some(&prefix),
            &label_text,
            None,
            &text,
            &text,
            "tag-chip",
        );
        chip.root.set_halign(gtk::Align::Center);
        chip.apply_max_width(120);
        let payload = Payload::Tag(tag.clone(), Origin::Library);
        dnd::chip_source(&chip.root, payload, &text);
        wire_tag_chip(&chip.root, ctx, tag, Origin::Library);
        card.append(&chip.root);
    }
}

fn fill_name(row: &gtk::Box, item: &Item, trash_mode: bool, checked: bool) {
    row.append(&make_trash_checkbox(
        trash_mode,
        checked,
        gtk::Align::Center,
        false,
    ));
    row.append(&gtk::Image::from_icon_name(icon_name(item)));
    row.append(&gtk::Label::new(Some(&display_name(item))));
}

pub(in crate::ui::items) struct Shared {
    pub(in crate::ui::items) ctx: Ctx,
    store: gio::ListStore,
    selection: gtk::MultiSelection,
    pub(in crate::ui::items) trash_mode: Cell<bool>,
    rubberband_base: RefCell<Option<gtk::Bitset>>,
    rubberband_gen: Cell<u64>,
    merging_selection: Cell<bool>,
}

impl Shared {
    fn clear_rubberband_base(&self) {
        self.rubberband_gen
            .set(self.rubberband_gen.get().wrapping_add(1));
        *self.rubberband_base.borrow_mut() = None;
    }

    fn item_at(&self, position: u32) -> Option<glib::BoxedAnyObject> {
        self.store
            .item(position)
            .and_downcast::<glib::BoxedAnyObject>()
    }

    fn items(&self) -> impl Iterator<Item = Item> + '_ {
        let objects = (0..self.store.n_items())
            .filter_map(|position| self.item_at(position));
        objects.map(|boxed| boxed.borrow::<Item>().clone())
    }

    fn selected(&self) -> Vec<ItemId> {
        let chosen = self.selection.selection();
        if chosen.is_empty() {
            return Vec::new();
        }
        (0..self.store.n_items())
            .filter(|position| chosen.contains(*position))
            .filter_map(|position| {
                self.item_at(position)
                    .map(|boxed| boxed.borrow::<Item>().id)
            })
            .collect()
    }

    fn drag_targets(&self, item: ItemId) -> Vec<ItemId> {
        let selected = self.selected();
        if selected.contains(&item) {
            selected
        } else {
            vec![item]
        }
    }

    fn drag(&self, item: &Item) -> (String, gdk::ContentProvider) {
        let ids = self.drag_targets(item.id);
        let label = match ids.len() {
            1 => display_name(item),
            count => format!("{count} 件のアイテム"),
        };
        let dragged = self.items().filter(|item| ids.contains(&item.id));
        let paths: Vec<_> = dragged.filter_map(|i| item_path(&i)).collect();
        (label, dnd::provider(Payload::Items(ids), &paths))
    }
}

fn current(list_item: &gtk::ListItem) -> Option<Item> {
    let boxed = list_item.item().and_downcast::<glib::BoxedAnyObject>()?;
    let item = boxed.borrow::<Item>().clone();
    Some(item)
}

fn setup_cell(
    list_item: &gtk::ListItem,
    shared: &Rc<Shared>,
    class: &str,
    handle: bool,
) {
    list_item.set_selectable(false);
    list_item.set_activatable(false);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.add_css_class(class);
    let cell: gtk::Widget = if class == "item-card" {
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&content));
        let cb = make_trash_checkbox(false, false, gtk::Align::Start, true);
        overlay.add_overlay(&cb);
        overlay.upcast()
    } else {
        let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        box_.append(&content);
        box_.upcast()
    };
    list_item.set_child(Some(&cell));
    let (of, tx) = (list_item.clone(), &shared.ctx.tx);
    dnd::drop_target(&cell, tx, move || match current(&of) {
        Some(item) => Zone::Item(item.id),
        None => Zone::Center,
    });
    let (of, targets) = (list_item.clone(), shared.clone());
    context_menu(&cell, &shared.ctx, move |panel, tx| {
        if dnd::is_drag_blocked() {
            return None;
        }
        let item = current(&of)?;
        let ids = targets.drag_targets(item.id);
        if ids.len() == 1 && item.item_kind == ItemKind::Tag {
            if let Some(tag) = parse_tag_title(&item_title(&item)) {
                return Some(build_tag_menu(
                    panel,
                    tx,
                    tag,
                    Origin::Library,
                    false,
                ));
            }
        }
        if ids.len() == 1 && item.item_kind == ItemKind::Type {
            let tag_type = TagType::from(item_title(&item));
            return Some(build_type_menu(panel, tx, tag_type));
        }
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let delete = Msg::Dropped(Payload::Items(ids), Zone::Trash);
        menu.append(&panel.button("削除", tx, delete));
        Some(menu)
    });
    if !handle {
        return;
    }
    content.add_css_class(HANDLE);
    let (of, source) = (list_item.clone(), shared.clone());
    dnd::drag_source(&content, move |drag| {
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        if drag.current_event_state().contains(ctrl) || source.trash_mode.get()
        {
            return None;
        }
        Some(source.drag(&current(&of)?))
    });
}

fn sync_overlay_checkbox(
    cell: Option<&gtk::Widget>,
    trash_mode: bool,
    checked: bool,
) {
    let Some(overlay) = cell.and_then(|c| c.downcast_ref::<gtk::Overlay>())
    else {
        return;
    };
    let mut child = overlay.first_child();
    while let Some(w) = child {
        if w.widget_name() == "trash-checkbox" {
            w.set_visible(trash_mode);
            set_class(&w, "trash-checkbox-checked", checked);
        }
        child = w.next_sibling();
    }
}

fn factory(
    shared: &Rc<Shared>,
    class: &'static str,
    handle: bool,
    fill: impl Fn(&gtk::Box, &Item, bool, bool) + 'static,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let setup_shared = shared.clone();
    factory.connect_setup(move |_, object| {
        if let Some(list_item) = object.downcast_ref::<gtk::ListItem>() {
            setup_cell(list_item, &setup_shared, class, handle);
        }
    });
    let bind_shared = shared.clone();
    factory.connect_bind(move |_, object| {
        let list_item = object.downcast_ref::<gtk::ListItem>();
        let cell = list_item.and_then(|l| l.child());
        let content = cell.as_ref().and_then(|c| c.first_child());
        let content = content.and_downcast::<gtk::Box>();
        let item = list_item.and_then(current);
        let trash = bind_shared.trash_mode.get();
        let checked = list_item.is_some_and(|l| l.is_selected());
        sync_overlay_checkbox(cell.as_ref(), trash, checked);
        if let (Some(content), Some(item)) = (content, item) {
            content.set_widget_name(&item.id.to_string());
            clear(&content);
            fill(&content, &item, trash, checked);
        }
    });
    factory
}

fn add_columns(column: &gtk::ColumnView, shared: &Rc<Shared>, tx: &super::Tx) {
    for (id, title, width, text_of) in COLUMNS {
        let is_name = id == "name";
        let cells = factory(
            shared,
            "item-row",
            is_name,
            move |cell, item, trash, sel| {
                if is_name {
                    return fill_name(cell, item, trash, sel);
                }
                let label = gtk::Label::new(Some(&text_of(item)));
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                cell.append(&label);
            },
        );
        let view = gtk::ColumnViewColumn::new(Some(title), Some(cells));
        view.set_id(Some(id));
        view.set_resizable(true);
        view.set_expand(is_name);
        view.set_fixed_width(width);
        let unsorted = gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal);
        view.set_sorter(Some(&unsorted));
        column.append_column(&view);
    }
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
    let tx = tx.clone();
    sorter.connect_changed(move |_, _| tx.emit(Msg::Reload));
}

fn should_page_near_end(
    can_page: bool,
    value: f64,
    page: f64,
    upper: f64,
) -> bool {
    let remaining = upper - value - page;
    can_page && page > 0.0 && remaining <= page
}

fn page_near_end(
    scroller: &gtk::ScrolledWindow,
    tx: &super::Tx,
    can_page: &Rc<Cell<bool>>,
) {
    let (tx, can_page) = (tx.clone(), can_page.clone());
    let check = move |adjustment: &gtk::Adjustment| {
        let should_page = should_page_near_end(
            can_page.get(),
            adjustment.value(),
            adjustment.page_size(),
            adjustment.upper(),
        );
        if should_page {
            can_page.set(false);
            tx.emit(Msg::NextPage);
        }
    };
    scroller.vadjustment().connect_value_changed(check.clone());
    scroller.vadjustment().connect_changed(check);
}

fn list_page(
    view: &impl IsA<gtk::Widget>,
    tx: &super::Tx,
    can_page: &Rc<Cell<bool>>,
) -> gtk::Widget {
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_child(Some(view));
    page_near_end(&scroller, tx, can_page);
    scroller.upcast()
}

fn push_children(stack: &mut Vec<gtk::Widget>, parent: &gtk::Widget) {
    let mut child = parent.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        stack.push(c);
    }
}

fn handle_for_widget(widget: &gtk::Widget) -> Option<gtk::Widget> {
    if let Some(handle) = ancestor(widget, |w| w.has_css_class(HANDLE)) {
        return Some(handle);
    }
    let cb = ancestor(widget, |w| w.widget_name() == "trash-checkbox")?;
    let overlay = cb.parent().and_downcast::<gtk::Overlay>()?;
    overlay.child().filter(|w| w.has_css_class(HANDLE))
}

fn sync_checkbox_subtree(
    root: &gtk::Widget,
    trash_mode: bool,
    selected: &HashSet<String>,
) {
    let mut stack = vec![root.clone()];
    while let Some(widget) = stack.pop() {
        push_children(&mut stack, &widget);
        if widget.widget_name() != "trash-checkbox" {
            continue;
        }
        widget.set_visible(trash_mode);
        let handle = handle_for_widget(&widget);
        let checked =
            handle.is_some_and(|w| selected.contains(w.widget_name().as_str()));
        set_class(&widget, "trash-checkbox-checked", checked);
    }
}

pub struct Items {
    pub root: gtk::Box,
    pub(in crate::ui::items) shared: Rc<Shared>,
    grid: gtk::GridView,
    column: gtk::ColumnView,
    pub(in crate::ui::items) stack: gtk::Stack,
    shift_cursor: TrashShiftCursor,
    pub(in crate::ui::items) preview_bar: gtk::Box,
    preview_icon: gtk::Box,
    preview_confirm: gtk::Button,
    preview_detail: gtk::Label,
    selection_count_override: Cell<Option<usize>>,
    create: gtk::Button,
    missing: Rc<RefCell<Option<TypedTag>>>,
    pill: gtk::Box,
    pub(in crate::ui::items) dimmer: gtk::Overlay,
    pub(in crate::ui::items) card: gtk::Box,
    pub(in crate::ui::items) nav_prev: gtk::Button,
    pub(in crate::ui::items) nav_next: gtk::Button,
    pub(in crate::ui::items) preview_modes:
        RefCell<BTreeMap<String, FocusPreviewMode>>,
    pub(in crate::ui::items) preview_enabled: RefCell<BTreeMap<String, bool>>,
    pub(in crate::ui::items) text_font_size: Rc<Cell<u16>>,
    pub(in crate::ui::items) focus_nav: Rc<Cell<Option<FocusNav>>>,
    pub(in crate::ui::items) focused: RefCell<FocusRenderState>,
    can_page: Rc<Cell<bool>>,
}

fn item_at_handle(
    shared: &Shared,
    handle: Option<gtk::Widget>,
) -> Option<Item> {
    let name = handle?.widget_name();
    shared.items().find(|item| item.id.to_string() == *name)
}

fn should_merge_trash_rubberband(
    trash: bool,
    drags: bool,
    mods: gdk::ModifierType,
) -> bool {
    let has_mod = mods.intersects(
        gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK,
    );
    trash && !drags && !has_mod
}

// A press decides between dragging and rubberband selection by its position:
// on a drag handle without Ctrl the item is dragged, anywhere else the
// rubberband runs. GTK would otherwise start both from the same press.
fn route_presses(stack: &gtk::Stack, items: &Items) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let handle_at = |gesture: &gtk::GestureClick, x: f64, y: f64| {
        let picked = gesture.widget()?.pick(x, y, gtk::PickFlags::DEFAULT)?;
        let is_chrome = |widget: &gtk::Widget| {
            ["header", "scrollbar"].contains(&widget.css_name().as_str())
        };
        let is_tag = |widget: &gtk::Widget| {
            widget.has_css_class("tag-chip")
                || widget.has_css_class("tag-chip-forbidden")
        };
        if ancestor(&picked, is_chrome).is_some()
            || ancestor(&picked, is_tag).is_some()
        {
            return None;
        }
        Some(handle_for_widget(&picked))
    };
    let (grid, column) = (items.grid.clone(), items.column.clone());
    let pressed_at = Rc::new(Cell::new((0, 0)));
    let (pressed, shared_press) = (pressed_at.clone(), items.shared.clone());
    click.connect_pressed(move |gesture, _, x, y| {
        pressed.set((x as i32, y as i32));
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        let handle = handle_at(gesture, x, y);
        let on_handle = matches!(handle, Some(Some(_)));
        let trash = shared_press.trash_mode.get();
        let drags = !trash
            && on_handle
            && !gesture.current_event_state().contains(ctrl);
        grid.set_enable_rubberband(!drags);
        column.set_enable_rubberband(!drags);
        shared_press.clear_rubberband_base();
        let merge = should_merge_trash_rubberband(
            trash,
            drags,
            gesture.current_event_state(),
        );
        if merge {
            let base = shared_press.selection.selection().copy();
            *shared_press.rubberband_base.borrow_mut() = Some(base);
        }
        if !trash {
            if let Some(item) =
                handle.and_then(|found| item_at_handle(&shared_press, found))
            {
                let ids = shared_press.drag_targets(item.id);
                shared_press.ctx.tx.emit(Msg::StageTempItems(ids));
            }
        }
    });
    let shared = items.shared.clone();
    click.connect_released(move |gesture, _, x, y| {
        shared.clear_rubberband_base();
        let (from_x, from_y) = pressed_at.get();
        let stack = gesture.widget();
        let moved = stack.is_some_and(|stack| {
            stack.drag_check_threshold(from_x, from_y, x as i32, y as i32)
        });
        let Some(handle) = handle_at(gesture, x, y).filter(|_| !moved) else {
            return;
        };
        let clicked = item_at_handle(&shared, handle);
        gesture.set_state(gtk::EventSequenceState::Claimed);
        shared.ctx.tx.emit(match clicked {
            Some(item) => Msg::ClickItem(item.id),
            None => Msg::ClickBackground,
        });
    });
    stack.add_controller(click);
    let legacy = gtk::EventControllerLegacy::new();
    legacy.set_propagation_phase(gtk::PropagationPhase::Capture);
    let shared_end = items.shared.clone();
    legacy.connect_event(move |_, event| {
        let ended = matches!(
            event.event_type(),
            gdk::EventType::ButtonRelease | gdk::EventType::GrabBroken
        );
        if !ended || shared_end.rubberband_base.borrow().is_none() {
            return glib::Propagation::Proceed;
        }
        let gen = shared_end.rubberband_gen.get();
        let shared_idle = shared_end.clone();
        glib::idle_add_local_once(move || {
            if shared_idle.rubberband_gen.get() == gen {
                shared_idle.clear_rubberband_base();
            }
        });
        glib::Propagation::Proceed
    });
    stack.add_controller(legacy);
}

fn merge_rubberband_selection(sel: &gtk::MultiSelection, shared: &Shared) {
    let Some(base) = shared.rubberband_base.borrow().clone() else {
        return;
    };
    let current = sel.selection();
    let missing = base.copy();
    missing.subtract(&current);
    if missing.is_empty() {
        return;
    }
    let merged = current.copy();
    merged.union(&base);
    shared.merging_selection.set(true);
    sel.set_selection(&merged, &missing);
    shared.merging_selection.set(false);
}

impl Items {
    pub fn new(ctx: &Ctx) -> Self {
        let tx = &ctx.tx;
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::MultiSelection::new(Some(store.clone()));
        let shared = Rc::new(Shared {
            ctx: ctx.clone(),
            store,
            selection: selection.clone(),
            trash_mode: Cell::new(false),
            rubberband_base: RefCell::new(None),
            rubberband_gen: Cell::new(0),
            merging_selection: Cell::new(false),
        });
        let changed = tx.clone();
        let shared_sel = Rc::downgrade(&shared);
        selection.connect_selection_changed(move |sel, _, _| {
            let Some(shared_sel) = shared_sel.upgrade() else {
                return;
            };
            if shared_sel.merging_selection.get() {
                return;
            }
            merge_rubberband_selection(sel, &shared_sel);
            changed.emit(Msg::SelectionChanged);
        });
        let ctx_cards = ctx.clone();
        let cards =
            factory(&shared, "item-card", true, move |card, item, _, _| {
                card.set_orientation(gtk::Orientation::Vertical);
                card.set_hexpand(true);
                fill_card(&ctx_cards, card, item);
            });
        let grid = gtk::GridView::new(Some(selection.clone()), Some(cards));
        grid.set_widget_name("items-grid-view");
        grid.set_max_columns(12);
        let column = gtk::ColumnView::new(Some(selection));
        column.set_widget_name("items-column-view");
        add_columns(&column, &shared, tx);

        let can_page = Rc::new(Cell::new(false));
        let stack = gtk::Stack::new();
        stack.set_widget_name("items-view-stack");
        stack.add_child(&list_page(&grid, tx, &can_page));
        stack.add_child(&list_page(&column, tx, &can_page));
        dnd::drop_target(&stack, tx, || Zone::Center);
        dnd::file_target(&stack, tx);

        let overlay = gtk::Overlay::new();
        overlay.set_vexpand(true);
        overlay.set_child(Some(&stack));
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        pill.add_css_class("floating-action-pill");
        pill.set_halign(gtk::Align::Center);
        pill.set_valign(gtk::Align::End);
        pill.set_margin_bottom(16);
        overlay.add_overlay(&pill);
        let focus_nav = Rc::new(Cell::default());
        let (dimmer, card, nav_prev, nav_next) =
            focus_layer(&overlay, tx, &focus_nav);
        let shift_cursor =
            TrashShiftCursor::new(&stack, &grid, &column, &shared);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.set_hexpand(true);
        root.set_margin_top(6);
        let (preview_bar, preview_icon, preview_confirm, preview_detail) =
            build_preview_bar(tx);
        let create = gtk::Button::new();
        let missing = Rc::new(RefCell::new(None::<TypedTag>));
        let (creating, wanted) = (tx.clone(), missing.clone());
        create.connect_clicked(move |_| {
            if let Some(tag) = wanted.borrow().clone() {
                creating.emit(Msg::CreateTag(tag));
            }
        });
        root.append(&preview_bar);
        root.append(&create);
        root.append(&overlay);
        let items = Self {
            root,
            shared,
            grid,
            column,
            stack,
            shift_cursor,
            preview_bar,
            preview_icon,
            preview_confirm,
            preview_detail,
            selection_count_override: Cell::new(None),
            create,
            missing,
            pill,
            dimmer,
            card,
            nav_prev,
            nav_next,
            preview_modes: RefCell::default(),
            preview_enabled: RefCell::default(),
            text_font_size: Rc::new(Cell::new(TEXT_FONT_SIZE_DEFAULT)),
            focus_nav,
            focused: RefCell::default(),
            can_page,
        };
        route_presses(&items.stack, &items);
        items
    }
}

fn same_prefix_in_store(store: &gio::ListStore, items: &[Item]) -> usize {
    let limit = (store.n_items() as usize).min(items.len());
    (0..limit)
        .take_while(|&index| {
            store
                .item(index as u32)
                .and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|boxed| *boxed.borrow::<Item>() == items[index])
        })
        .count()
}

impl Items {
    pub fn set_items(&self, items: &[Item], has_more: bool) {
        self.can_page.set(false);
        let store = &self.shared.store;
        let shown_len = store.n_items() as usize;
        let same = same_prefix_in_store(store, items);
        let tail: Vec<glib::BoxedAnyObject> = items[same..]
            .iter()
            .cloned()
            .map(glib::BoxedAnyObject::new)
            .collect();
        store.splice(same as u32, (shown_len - same) as u32, &tail);
        self.can_page.set(has_more);
    }

    pub fn selected(&self) -> Vec<ItemId> {
        self.shared.selected()
    }

    pub fn toggle_selected(&self, position: u32) {
        self.shared.clear_rubberband_base();
        let selection = &self.shared.selection;
        if selection.is_selected(position) {
            selection.unselect_item(position);
        } else {
            selection.select_item(position, false);
        }
    }

    pub fn clear_selection(&self) {
        self.shared.clear_rubberband_base();
        self.shared.selection.unselect_all();
    }

    pub fn select_all(&self) {
        self.shared.selection.select_all();
    }

    pub fn select_all_except(&self, excluded: &HashSet<ItemId>) {
        self.shared.clear_rubberband_base();
        let n = self.shared.store.n_items();
        if n == 0 {
            return;
        }
        let selected = gtk::Bitset::new_empty();
        for (pos, item) in self.shared.items().enumerate() {
            if !excluded.contains(&item.id) {
                selected.add(pos as u32);
            }
        }
        let mask = gtk::Bitset::new_range(0, n);
        self.shared.selection.set_selection(&selected, &mask);
    }

    pub fn select_range(&self, start: u32, count: u32) {
        if count > 0 {
            self.shared.selection.select_range(start, count, false);
        }
    }

    pub fn bind_modifier_keys(&self, window: &impl IsA<gtk::Widget>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let c_mod = self.shift_cursor.clone();
        keys.connect_modifiers(move |_, mods| {
            c_mod.set_shift(mods.contains(gdk::ModifierType::SHIFT_MASK));
            glib::Propagation::Proceed
        });
        let c_press = self.shift_cursor.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            c_press.set_shift(shift_after_key(key, mods, true));
            glib::Propagation::Proceed
        });
        let c_rel = self.shift_cursor.clone();
        keys.connect_key_released(move |_, key, _, mods| {
            c_rel.set_shift(shift_after_key(key, mods, false));
        });
        window.add_controller(keys);
        if let Some(win) = window.dynamic_cast_ref::<gtk::Window>() {
            let c_act = self.shift_cursor.clone();
            win.connect_is_active_notify(move |w| {
                if !w.is_active() {
                    c_act.set_shift(false);
                }
            });
        }
    }

    fn sync_trash_checkboxes(&self, trash_mode: bool) {
        self.shared.trash_mode.set(trash_mode);
        if !trash_mode {
            self.shared.clear_rubberband_base();
        }
        self.shift_cursor.sync();
        set_class(&self.stack, "trash-mode", trash_mode);
        let selected: HashSet<String> = self
            .selected()
            .into_iter()
            .map(|id| id.to_string())
            .collect();
        sync_checkbox_subtree(self.grid.upcast_ref(), trash_mode, &selected);
        sync_checkbox_subtree(self.column.upcast_ref(), trash_mode, &selected);
    }

    pub fn order(&self) -> Vec<Order> {
        let sorter = self.column.sorter();
        let sorter = sorter.and_downcast::<gtk::ColumnViewSorter>();
        let sorted = sorter.as_ref().and_then(|s| s.primary_sort_column());
        let Some(id) = sorted.and_then(|column| column.id()) else {
            return vec![Order::desc(SType::Rank)];
        };
        let tag_type = TagType::from(id.as_str());
        let descending = sorter.is_some_and(|sorter| {
            sorter.primary_sort_order() == gtk::SortType::Descending
        });
        if descending {
            vec![Order::desc(tag_type)]
        } else {
            vec![Order::asc(tag_type)]
        }
    }

    pub fn set_selection_count_override(&self, count: Option<usize>) {
        self.selection_count_override.set(count);
    }

    fn show_pill(&self, delete_mode: bool, focused: bool) {
        let tx = &self.shared.ctx.tx;
        let count = self
            .selection_count_override
            .get()
            .unwrap_or_else(|| self.selected().len());
        let visible = !focused && !delete_mode && count > 0;
        clear(&self.pill);
        self.pill.set_visible(visible);
        if !visible {
            return;
        }
        let label = gtk::Label::new(Some(&format!("選択中: {count} 件")));
        self.pill.append(&label);
        self.pill.append(&button(
            "フォーカス表示 (Enter)",
            tx,
            Msg::FocusSelection,
        ));
        self.pill.append(&button("選択解除 (Esc)", tx, Msg::Escape));
    }

    pub fn show_delete_preview(
        &self,
        banner: Option<(DeleteBannerIcon, &str, &str, bool)>,
    ) {
        self.preview_bar.set_visible(banner.is_some());
        let Some((icon, confirm_label, detail, can_confirm)) = banner else {
            return;
        };
        let target = icon.widget_name();
        let mut child = self.preview_icon.first_child();
        while let Some(w) = child {
            w.set_visible(w.widget_name() == target);
            child = w.next_sibling();
        }
        self.preview_confirm.set_label(confirm_label);
        configure_confirm_label(&self.preview_confirm);
        self.preview_confirm.set_sensitive(can_confirm);
        self.preview_detail.set_text(detail);
    }

    pub fn show(
        &self,
        list_view: bool,
        trash_mode: bool,
        focused: &[Item],
        stage_pin: Option<bool>,
        missing: Option<TypedTag>,
    ) {
        let page = if list_view {
            self.column.parent()
        } else {
            self.grid.parent()
        };
        if let Some(page) = page {
            self.stack.set_visible_child(&page);
        }
        self.sync_trash_checkboxes(trash_mode);
        self.show_pill(trash_mode, !focused.is_empty());
        self.show_focus(focused, stage_pin);
        self.create.set_visible(missing.is_some());
        if let Some(tag) = &missing {
            self.create
                .set_label(&format!("＋ タグ '{tag}' を作成する"));
        }
        self.missing.replace(missing);
    }
}
